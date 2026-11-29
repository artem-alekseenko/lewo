//! T165 onboarding-event idempotency through `POST /api/v1/onboarding/events`.
//!
//! Fixture family `event/idempotency-natural-keys` (FR-EXP-011, AC-US3-004/007,
//! quickstart §8): exact event-ID retries return one stored result; changed
//! canonical payload is `event_identifier_reused` and preserves the first
//! result; start/exit/fallback/sync natural keys count once; validation
//! attempts remain distinct. Outcome-window completion vs abandonment remains
//! T182. Event-digest crypto rotation/wrong-key cases remain T168.

use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, ensure};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use api_runtime::composition::resolve_onboarding_screen::ResolveOnboardingScreen;
use api_runtime::config::database::SchemaScopedPoolSet;
use api_runtime::config::settings::RuntimeSettings;
use api_runtime::http::routes::onboarding_events::{
    IssuedDocumentTimingLookup, IssuedDocumentTimingLookupError,
};
use api_runtime::http::routes::{
    LanguageProfileRouteState, OnboardingEventRouteState, OnboardingScreenRouteState,
    language_profile_routes, register_onboarding_event_routes, register_onboarding_screen_routes,
};
use api_runtime::http::{CorrelationIdProvider, RequestCorrelationId};
use async_trait::async_trait;
use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use http_body_util::BodyExt;
use identity_access::application::ports::{
    AdultEligibilityDecision, AdultPolicyEvidence, ExternalIdentity, PolicyLifecycle,
    ProductAccessDecision, ProvisionPolicyPrincipalCommand, RequiredConsentDecision,
};
use identity_access::interface::identity_runtime::IdentityRuntime;
use identity_access::phase10_test_support::synthetic_verified_principal;
use language_profile::application::ReadCatalogue;
use language_profile::domain::catalogue::{
    CatalogueInput, LanguageOptionInput, ValidatedCatalogue,
};
use language_profile::interface::catalogue_runtime::CatalogueRuntime;
use language_profile::interface::profile_runtime::ProfileRuntime;
use lewo_tests::identity_phase11::production_policy_provisioner;
use onboarding::application::IssuedDocumentTimingContext;
use onboarding::application::ports::{
    LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID, LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION,
};
use onboarding::domain::screen_document::ScreenDocumentId;
use onboarding::interface::event_ingestion::ingest_onboarding_event_from_secret;
use onboarding::interface::onboarding_runtime::OnboardingRuntime;
use onboarding::interface::timing_anchor::{
    timing_anchor_issuer_from_secret, timing_anchor_verifier_from_secret,
};
use serde::Deserialize;
use serde_json::{Value, json};
use shared_kernel::{AccountBindingId, ProductUserId, ServerClock, ServerInstant};
use sqlx::PgPool;
use test_support::{
    FixedClock, FixtureLoader, IsolatedDatabase, PostgresTestEnv, contract_fixtures_root,
    lewo_test_fixtures_root, runtime_settings_fixture,
};
use tower::ServiceExt;
use url::Url;

const NOW_MICROS: i64 = 1_800_000_000_000_000;
const HORIZON: Duration = Duration::from_secs(180 * 24 * 60 * 60);
const ISSUER: &str = "https://securetoken.google.com/lewo-event-idempotency";
const FAMILY_DIR: &str = "profile/role-invariants";
const BASELINE_CAPABILITIES: &str = "v1/capabilities/baseline-v1.json";
const EXACT_RETRY_COUNT: usize = 100;
const TIMING_SECRET: [u8; 32] = [0x71; 32];
const EVENT_DIGEST_SECRET: [u8; 32] = [0x5a; 32];
const OCCURRED_AT: &str = "2026-07-20T12:05:00Z";

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FamilyManifest {
    catalogue: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CatalogueFixture {
    schema_version: u32,
    catalogue_version: u64,
    options: Vec<LanguageOptionFixture>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LanguageOptionFixture {
    language_option_id: String,
    language_subtag: String,
    script_subtag: Option<String>,
    region_subtag: Option<String>,
    bcp47_tag: String,
    direction: String,
    native_supported: bool,
    learning_supported: bool,
    target_supported: bool,
    requires_script_selection: bool,
    localized_name_key: String,
    autonym_nfc: String,
}

#[derive(Debug)]
struct WallClock;

impl ServerClock for WallClock {
    fn now(&self) -> ServerInstant {
        let micros = i64::try_from(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("wall clock after epoch")
                .as_micros(),
        )
        .expect("epoch micros fit i64");
        ServerInstant::from_unix_micros(micros)
    }
}

#[derive(Debug)]
struct SequentialRequestCorrelation {
    next: AtomicU64,
}

impl SequentialRequestCorrelation {
    fn new() -> Self {
        Self {
            next: AtomicU64::new(1),
        }
    }
}

impl CorrelationIdProvider for SequentialRequestCorrelation {
    fn next_correlation_id(&self) -> RequestCorrelationId {
        let n = self.next.fetch_add(1, Ordering::Relaxed);
        RequestCorrelationId::new(format!("16516516-5165-4165-b165-{n:012x}"))
            .expect("sequential request correlation")
    }
}

struct IssuedDocumentMap {
    inner: Mutex<HashMap<[u8; 16], IssuedDocumentTimingContext>>,
}

impl IssuedDocumentMap {
    fn new() -> Self {
        Self {
            inner: Mutex::new(HashMap::new()),
        }
    }

    fn remember(&self, document_id: ScreenDocumentId, context: IssuedDocumentTimingContext) {
        self.inner
            .lock()
            .expect("issued-document map")
            .insert(document_id.as_bytes(), context);
    }
}

#[async_trait]
impl IssuedDocumentTimingLookup for IssuedDocumentMap {
    async fn lookup(
        &self,
        _owner: ProductUserId,
        document_id: ScreenDocumentId,
    ) -> Result<Option<IssuedDocumentTimingContext>, IssuedDocumentTimingLookupError> {
        Ok(self
            .inner
            .lock()
            .expect("issued-document map")
            .get(&document_id.as_bytes())
            .copied())
    }
}

struct ResolvedDocument {
    operation_id: String,
    session_id: String,
    document_id: String,
    correlation_id: String,
    assignment_id: String,
    variant: String,
    anchor_id: String,
    token: String,
}

struct EventIdempotencyHarness {
    _environment: PostgresTestEnv,
    database: IsolatedDatabase,
    admin: PgPool,
    identity_pool: PgPool,
    profile_pool: PgPool,
    onboarding_pool: PgPool,
    identity_clock: Arc<FixedClock>,
    documents: Arc<IssuedDocumentMap>,
    router: Router,
}

impl EventIdempotencyHarness {
    async fn start(prefix: &str) -> Result<Self> {
        let environment = PostgresTestEnv::start().await?;
        let database = environment.create_isolated_database(prefix).await?;
        run_reviewed_migrations(&MigrationConnection::new(database.database_url()))
            .await
            .context("run reviewed migrations")?;
        let admin = database.connect_pool().await?;
        let logins = create_schema_logins(&admin, database.name()).await?;
        CatalogueRuntime::new(admin.clone())
            .repository()
            .publish(&load_catalogue()?)
            .await
            .context("publish role-invariants catalogue")?;

        let mut identity_url = Url::parse(&database.database_url())?;
        let _ = identity_url.set_username(&logins.identity_login);
        let _ = identity_url.set_password(Some(&logins.identity_pw));
        let mut profile_url = Url::parse(&database.database_url())?;
        let _ = profile_url.set_username(&logins.profile_login);
        let _ = profile_url.set_password(Some(&logins.profile_pw));
        let mut onboarding_url = Url::parse(&database.database_url())?;
        let _ = onboarding_url.set_username(&logins.onboarding_login);
        let _ = onboarding_url.set_password(Some(&logins.onboarding_pw));
        let mut settings_source = runtime_settings_fixture();
        settings_source.insert(
            "LEWO_DATABASE_IDENTITY_ACCESS_URL",
            identity_url.to_string(),
        );
        settings_source.insert(
            "LEWO_DATABASE_LANGUAGE_PROFILE_URL",
            profile_url.to_string(),
        );
        settings_source.insert("LEWO_DATABASE_ONBOARDING_URL", onboarding_url.to_string());
        settings_source.insert("LEWO_DATABASE_MAX_CONNECTIONS", "16");
        settings_source.insert("LEWO_DATABASE_ACQUIRE_TIMEOUT_SECS", "30");
        let settings = RuntimeSettings::load(&settings_source).context("load runtime settings")?;
        let pools = SchemaScopedPoolSet::from_settings(&settings).context("schema-scoped pools")?;
        let identity_pool = pools.identity_access.pool().clone();
        let profile_pool = pools.language_profile.pool().clone();
        let onboarding_pool = pools.onboarding.pool().clone();
        let identity_clock = Arc::new(FixedClock::from_unix_micros(NOW_MICROS));
        let wall: Arc<dyn ServerClock + Send + Sync> = Arc::new(WallClock);
        let identity = IdentityRuntime::new(
            identity_pool.clone(),
            vec![0x33; 32],
            Arc::clone(&identity_clock) as Arc<_>,
            HORIZON,
        )
        .context("construct identity runtime")?;
        identity
            .validate_tombstone_coverage()
            .await
            .context("validate tombstone coverage")?;
        let profile = ProfileRuntime::new(profile_pool.clone(), vec![0x5a; 32], Arc::clone(&wall))
            .context("construct profile runtime")?;
        let onboarding = OnboardingRuntime::new(onboarding_pool.clone())
            .context("construct onboarding runtime")?;
        let timing_anchors =
            timing_anchor_issuer_from_secret(TIMING_SECRET.to_vec(), Arc::clone(&wall))
                .context("construct timing-anchor issuer")?;
        let timing_verifier =
            timing_anchor_verifier_from_secret(TIMING_SECRET.to_vec(), Arc::clone(&wall))
                .context("construct timing-anchor verifier")?;
        let ingest = ingest_onboarding_event_from_secret(
            onboarding_pool.clone(),
            EVENT_DIGEST_SECRET.to_vec(),
            timing_verifier,
            Arc::clone(&wall),
        )
        .context("construct event ingestion")?;
        let catalogue = CatalogueRuntime::new(profile_pool.clone());
        let resolve_onboarding_screen = ResolveOnboardingScreen::new(
            onboarding.feature_configuration(),
            onboarding.experiment_configuration(),
            onboarding.create_or_resume_screen_resolution(),
            onboarding.finalize_screen_resolution(),
            onboarding.record_compatibility_failure(),
            onboarding.assign_experiment(),
            timing_anchors,
            onboarding.audit_policy(),
            profile.read_language_profile(),
            ReadCatalogue::new(catalogue.repository()),
            profile.authorize_profile_operation(),
        );
        let correlation_ids = Arc::new(SequentialRequestCorrelation::new());
        let documents = Arc::new(IssuedDocumentMap::new());
        let router = register_onboarding_event_routes(
            register_onboarding_screen_routes(
                language_profile_routes(LanguageProfileRouteState::new(
                    identity.resolve_product_user(),
                    profile.read_language_profile(),
                    profile.mutate_language_profile(),
                    Arc::clone(&correlation_ids) as Arc<_>,
                )),
                OnboardingScreenRouteState::new(
                    identity.resolve_product_user(),
                    resolve_onboarding_screen,
                    Arc::clone(&correlation_ids) as Arc<_>,
                ),
            ),
            OnboardingEventRouteState::new(
                identity.resolve_product_user(),
                ingest,
                Arc::clone(&documents) as Arc<_>,
                correlation_ids,
            ),
        );
        assert_search_path(&identity_pool, "identity_access").await?;
        assert_search_path(&profile_pool, "language_profile").await?;
        assert_search_path(&onboarding_pool, "onboarding").await?;
        Ok(Self {
            _environment: environment,
            database,
            admin,
            identity_pool,
            profile_pool,
            onboarding_pool,
            identity_clock,
            documents,
            router,
        })
    }

    async fn provision(&self, subject: &str) -> Result<ExternalIdentity> {
        let identity = ExternalIdentity::synthetic_for_tests(ISSUER.to_owned(), subject.to_owned())
            .context("synthetic external identity")?;
        let provisioner = production_policy_provisioner(
            self.identity_pool.clone(),
            Arc::clone(&self.identity_clock) as Arc<_>,
        )?;
        provisioner
            .provision(ProvisionPolicyPrincipalCommand {
                external_identity: identity.clone(),
                source_version: "synthetic-source-v1".to_owned(),
                lifecycle: PolicyLifecycle::Active,
                product_access: ProductAccessDecision::Allowed,
                required_consent: RequiredConsentDecision::Satisfied,
                adult_eligibility: AdultEligibilityDecision::Confirmed,
                adult_evidence: Some(AdultPolicyEvidence {
                    kind: "synthetic-attestation".to_owned(),
                    version: "synthetic-adult-v1".to_owned(),
                }),
                policy_version: format!("synthetic-policy-{subject}"),
                decided_at: ServerInstant::from_unix_micros(NOW_MICROS - 1_000_000),
                valid_until: ServerInstant::from_unix_micros(NOW_MICROS + 1_000_000_000),
            })
            .await?;
        Ok(identity)
    }

    async fn activate_experiment(&self) -> Result<()> {
        sqlx::query(
            "UPDATE onboarding.experiment_configurations
                SET status = 'active',
                    started_at = now(),
                    stopped_at = NULL,
                    stop_reason = NULL,
                    updated_at = now()
              WHERE experiment_id = $1
                AND experiment_version = $2",
        )
        .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID)
        .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION)
        .execute(&self.admin)
        .await
        .context("activate layout experiment")?;
        Ok(())
    }

    async fn resolve_assigned(
        &self,
        identity: &ExternalIdentity,
        index: u32,
    ) -> Result<ResolvedDocument> {
        let capabilities = dual_variant_capabilities()?;
        let (status, body) = post_json(
            self,
            identity,
            "/api/v1/onboarding/screen-documents:resolve",
            json!({
                "operationId": uuid_at(0x11, index),
                "capabilities": capabilities,
            }),
        )
        .await?;
        ensure!(
            status == StatusCode::OK,
            "assigned resolve must succeed: {body}"
        );
        ensure!(body["experimentDelivery"]["kind"] == "assigned");
        let document_id = body["screenDocumentId"]
            .as_str()
            .context("screenDocumentId")?
            .to_owned();
        let assignment_id = body["experimentDelivery"]["assignmentId"]
            .as_str()
            .context("assignmentId")?
            .to_owned();
        let variant = body["experimentDelivery"]["variant"]
            .as_str()
            .context("variant")?
            .to_owned();
        let anchor = body
            .get("timingAnchor")
            .context("assigned documents must include a timing anchor")?;
        let token = anchor["token"]
            .as_str()
            .context("timingAnchor.token")?
            .to_owned();
        let payload = decode_jwt_payload(&token)?;
        let context = IssuedDocumentTimingContext::new(
            AccountBindingId::try_from_canonical_uuid_text(
                payload["uid"].as_str().context("timing uid")?,
            )
            .map_err(|_| anyhow::anyhow!("account binding from timing token"))?,
            ServerInstant::from_unix_micros(payload["dexp"].as_i64().context("timing dexp")?),
            u32::try_from(payload["alv"].as_u64().context("timing alv")?)
                .context("allowlist version")?,
        );
        let screen_document_id = ScreenDocumentId::from_bytes(
            parse_uuid_bytes(&document_id).context("parse document id")?,
        );
        self.documents.remember(screen_document_id, context);
        Ok(ResolvedDocument {
            operation_id: body["operationId"]
                .as_str()
                .context("operationId")?
                .to_owned(),
            session_id: body["onboardingSessionId"]
                .as_str()
                .context("onboardingSessionId")?
                .to_owned(),
            document_id,
            correlation_id: body["correlationId"]
                .as_str()
                .context("correlationId")?
                .to_owned(),
            assignment_id,
            variant,
            anchor_id: anchor["anchorId"]
                .as_str()
                .context("timingAnchor.anchorId")?
                .to_owned(),
            token,
        })
    }

    async fn ingest(
        &self,
        identity: &ExternalIdentity,
        body: Value,
    ) -> Result<(StatusCode, Value)> {
        post_json(self, identity, "/api/v1/onboarding/events", body).await
    }

    async fn event_count(&self, event_type: &str) -> Result<i64> {
        sqlx::query_scalar(
            "SELECT COUNT(*) FROM onboarding.onboarding_event_ingestions
              WHERE event_type = $1",
        )
        .bind(event_type)
        .fetch_one(&self.onboarding_pool)
        .await
        .with_context(|| format!("count {event_type} ingestions"))
    }

    async fn fact_count(&self, fact_type: &str) -> Result<i64> {
        sqlx::query_scalar(
            "SELECT COUNT(*) FROM onboarding.onboarding_product_facts
              WHERE fact_type = $1",
        )
        .bind(fact_type)
        .fetch_one(&self.onboarding_pool)
        .await
        .with_context(|| format!("count {fact_type} product facts"))
    }

    async fn counted_exposure_count(&self) -> Result<i64> {
        sqlx::query_scalar("SELECT COUNT(*) FROM onboarding.counted_exposures")
            .fetch_one(&self.onboarding_pool)
            .await
            .context("count counted exposures")
    }

    async fn cleanup(self) -> Result<()> {
        self.identity_pool.close().await;
        self.profile_pool.close().await;
        self.onboarding_pool.close().await;
        self.admin.close().await;
        self.database.cleanup().await
    }
}

struct SchemaLogins {
    identity_login: String,
    identity_pw: String,
    profile_login: String,
    profile_pw: String,
    onboarding_login: String,
    onboarding_pw: String,
}

async fn create_schema_logins(admin: &PgPool, db_name: &str) -> Result<SchemaLogins> {
    let identity_login = "t165_identity_access".to_owned();
    let profile_login = "t165_language_profile".to_owned();
    let onboarding_login = "t165_onboarding".to_owned();
    let password = "synthetic_t165_password";
    let sql = format!(
        "CREATE ROLE {identity_login} LOGIN PASSWORD '{password}' IN ROLE lewo_identity_access;
         GRANT CONNECT ON DATABASE \"{db_name}\" TO {identity_login};
         CREATE ROLE {profile_login} LOGIN PASSWORD '{password}' IN ROLE lewo_language_profile;
         GRANT CONNECT ON DATABASE \"{db_name}\" TO {profile_login};
         CREATE ROLE {onboarding_login} LOGIN PASSWORD '{password}' IN ROLE lewo_onboarding;
         GRANT CONNECT ON DATABASE \"{db_name}\" TO {onboarding_login}"
    );
    sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
        .execute(admin)
        .await
        .context("create schema-scoped login roles")?;
    Ok(SchemaLogins {
        identity_login,
        identity_pw: password.to_owned(),
        profile_login,
        profile_pw: password.to_owned(),
        onboarding_login,
        onboarding_pw: password.to_owned(),
    })
}

async fn assert_search_path(pool: &PgPool, expected_schema: &str) -> Result<()> {
    let schema: String = sqlx::query_scalar("SELECT current_schema()")
        .fetch_one(pool)
        .await
        .with_context(|| format!("probe search_path for {expected_schema}"))?;
    ensure!(
        schema == expected_schema,
        "expected search_path schema {expected_schema}, got {schema}"
    );
    Ok(())
}

fn load_catalogue() -> Result<ValidatedCatalogue> {
    let loader = FixtureLoader::from_repo_root()?;
    let root = lewo_test_fixtures_root();
    let manifest: FamilyManifest = loader
        .read_json(root, &format!("{FAMILY_DIR}/manifest.json"))
        .context("read role-invariants manifest")?;
    let catalogue_fixture: CatalogueFixture = loader
        .read_json(root, &format!("{FAMILY_DIR}/{}", manifest.catalogue))
        .context("read role-invariants catalogue")?;
    let input = CatalogueInput {
        schema_version: catalogue_fixture.schema_version,
        catalogue_version: catalogue_fixture.catalogue_version,
        content_digest: String::new(),
        options: catalogue_fixture
            .options
            .into_iter()
            .map(|option| LanguageOptionInput {
                language_option_id: option.language_option_id,
                language_subtag: option.language_subtag,
                script_subtag: option.script_subtag,
                region_subtag: option.region_subtag,
                bcp47_tag: option.bcp47_tag,
                direction: option.direction,
                native_supported: option.native_supported,
                learning_supported: option.learning_supported,
                target_supported: option.target_supported,
                requires_script_selection: option.requires_script_selection,
                localized_name_key: option.localized_name_key,
                autonym_nfc: option.autonym_nfc,
            })
            .collect(),
    }
    .with_recomputed_digest()
    .context("catalogue digest")?;
    ValidatedCatalogue::try_from_input(input).context("validate catalogue")
}

fn load_contract_json(relative: &str) -> Result<Value> {
    FixtureLoader::from_repo_root()?
        .read_json(contract_fixtures_root(), relative)
        .with_context(|| format!("read contract fixture {relative}"))
}

fn dual_variant_capabilities() -> Result<Value> {
    let mut capabilities = load_contract_json(BASELINE_CAPABILITIES)?;
    let mut components: BTreeSet<String> = capabilities["supportedComponents"]
        .as_array()
        .context("baseline supportedComponents")?
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    components.insert("compact_language_profile_selector".to_owned());
    capabilities["supportedComponents"] = json!(components.into_iter().collect::<Vec<_>>());
    let mut variants: BTreeSet<String> = capabilities["supportedVariants"]
        .as_array()
        .context("baseline supportedVariants")?
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    variants.insert("compact".to_owned());
    capabilities["supportedVariants"] = json!(variants.into_iter().collect::<Vec<_>>());
    Ok(capabilities)
}

fn uuid_at(group: u8, index: u32) -> String {
    format!("{group:02x}516516-5165-4516-8516-{index:012x}")
}

fn parse_uuid_bytes(value: &str) -> Result<[u8; 16]> {
    let compact: String = value
        .chars()
        .filter(|character| *character != '-')
        .collect();
    ensure!(compact.len() == 32, "uuid must be 32 hex digits");
    let mut bytes = [0_u8; 16];
    for (index, chunk) in compact.as_bytes().as_chunks::<2>().0.iter().enumerate() {
        bytes[index] = u8::from_str_radix(std::str::from_utf8(chunk)?, 16)?;
    }
    Ok(bytes)
}

fn decode_jwt_payload(token: &str) -> Result<Value> {
    let payload = token
        .split('.')
        .nth(1)
        .context("timing-anchor token must be compact JWS")?;
    let decoded = URL_SAFE_NO_PAD
        .decode(payload)
        .context("decode timing-anchor payload")?;
    serde_json::from_slice(&decoded).context("parse timing-anchor payload")
}

fn envelope(document: &ResolvedDocument, event_id: &str) -> Value {
    json!({
        "eventId": event_id,
        "schemaVersion": "1",
        "occurredAt": OCCURRED_AT,
        "onboardingSessionId": document.session_id,
        "platform": "web",
        "applicationVersion": "0.1.0-fixture",
        "screenDocumentId": document.document_id,
        "correlationId": document.correlation_id,
        "operationId": document.operation_id,
    })
}

fn with_fields(mut base: Value, extra: Value) -> Value {
    let object = base.as_object_mut().expect("event object");
    if let Some(map) = extra.as_object() {
        for (key, value) in map {
            object.insert(key.clone(), value.clone());
        }
    }
    base
}

fn started_body(document: &ResolvedDocument, event_id: &str) -> Value {
    with_fields(
        envelope(document, event_id),
        json!({
            "eventType": "onboarding_started",
            "meaning": "first_interactive_content_operable",
        }),
    )
}

fn rendered_body(document: &ResolvedDocument, event_id: &str) -> Value {
    with_fields(
        envelope(document, event_id),
        json!({
            "eventType": "experiment_variant_rendered",
            "experiment": {
                "experimentKey": LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID,
                "experimentVersion": LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION.to_string(),
                "assignmentId": document.assignment_id,
                "variant": document.variant,
            },
            "renderEvidence": {
                "visible": true,
                "inAccessibilityTree": true,
                "operable": true,
                "timing": {
                    "anchorId": document.anchor_id,
                    "token": document.token,
                    "elapsedMilliseconds": 0,
                },
            },
        }),
    )
}

fn validation_body(document: &ResolvedDocument, event_id: &str) -> Value {
    with_fields(
        envelope(document, event_id),
        json!({
            "eventType": "validation_error",
            "preventedAction": "advance",
            "issues": [{
                "code": "native_language_required",
                "field": "nativeLanguage",
                "messageId": "validation.native_language_required",
            }],
        }),
    )
}

fn completed_body(document: &ResolvedDocument, event_id: &str) -> Value {
    with_fields(
        envelope(document, event_id),
        json!({
            "eventType": "onboarding_completed",
            "languageSetId": uuid_at(0x23, 1),
            "languageSetVersion": 1,
            "meaning": "accepted_first_language_set",
        }),
    )
}

fn exited_body(document: &ResolvedDocument, event_id: &str) -> Value {
    with_fields(
        envelope(document, event_id),
        json!({
            "eventType": "onboarding_exited",
            "reason": "user_selected_exit",
        }),
    )
}

fn fallback_body(document: &ResolvedDocument, event_id: &str) -> Value {
    with_fields(
        envelope(document, event_id),
        json!({
            "eventType": "safe_fallback_rendered",
            "reason": "unsupported_required_component",
            "meaning": "local_fallback_operable",
            "failedSectionId": "learning_language_selection",
        }),
    )
}

fn sync_failed_body(document: &ResolvedDocument, event_id: &str, result_code: &str) -> Value {
    with_fields(
        envelope(document, event_id),
        json!({
            "eventType": "synchronization_failed",
            "resultCode": result_code,
            "retryable": false,
            "attemptNumber": 1,
        }),
    )
}

fn authenticated_request(
    method: &str,
    uri: &str,
    body: Body,
    identity: &ExternalIdentity,
) -> Result<Request<Body>> {
    let mut request = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json")
        .body(body)
        .context("build http request")?;
    request
        .extensions_mut()
        .insert(synthetic_verified_principal(
            identity.clone(),
            ServerInstant::from_unix_micros(NOW_MICROS),
        ));
    Ok(request)
}

async fn json_response(router: Router, request: Request<Body>) -> Result<(StatusCode, Value)> {
    let response = router.oneshot(request).await.context("router oneshot")?;
    let status = response.status();
    let bytes = response.into_body().collect().await?.to_bytes();
    let body: Value = serde_json::from_slice(&bytes).context("parse json body")?;
    Ok((status, body))
}

fn retryable_infrastructure_unavailable(status: StatusCode, body: &Value) -> bool {
    status == StatusCode::SERVICE_UNAVAILABLE && body["code"] == "identity_unavailable"
}

async fn post_json(
    harness: &EventIdempotencyHarness,
    identity: &ExternalIdentity,
    uri: &str,
    body: Value,
) -> Result<(StatusCode, Value)> {
    let mut last = None;
    for attempt in 1_u8..=4 {
        let request = authenticated_request("POST", uri, Body::from(body.to_string()), identity)?;
        let (status, response_body) = json_response(harness.router.clone(), request).await?;
        if !retryable_infrastructure_unavailable(status, &response_body) {
            return Ok((status, response_body));
        }
        last = Some((status, response_body));
        if attempt < 4 {
            tokio::time::sleep(Duration::from_millis(200 * u64::from(attempt))).await;
        }
    }
    Ok(last.expect("at least one HTTP attempt"))
}

fn assert_no_owner_fields(body: &Value) -> Result<()> {
    let serialized = body.to_string();
    ensure!(body.get("productUserId").is_none());
    ensure!(!serialized.contains("productUserId"));
    Ok(())
}

async fn assert_recorded(status: StatusCode, body: &Value, event_id: &str) -> Result<String> {
    ensure!(
        status == StatusCode::OK,
        "recorded ingest must succeed: {body}"
    );
    ensure!(body["kind"] == "recorded");
    ensure!(body["eventId"] == event_id);
    assert_no_owner_fields(body)?;
    Ok(body["receivedAt"]
        .as_str()
        .context("receivedAt")?
        .to_owned())
}

async fn assert_counted(
    status: StatusCode,
    body: &Value,
    event_id: &str,
) -> Result<(String, String)> {
    ensure!(
        status == StatusCode::OK,
        "counted ingest must succeed: {body}"
    );
    ensure!(body["kind"] == "counted", "expected counted, got {body}");
    ensure!(body["eventId"] == event_id);
    assert_no_owner_fields(body)?;
    Ok((
        body["receivedAt"]
            .as_str()
            .context("receivedAt")?
            .to_owned(),
        body["canonicalExposureAt"]
            .as_str()
            .context("canonicalExposureAt")?
            .to_owned(),
    ))
}

#[tokio::test]
async fn onboarding_event_idempotency_exact_retry_100_records_one_counted_exposure() -> Result<()> {
    let harness = EventIdempotencyHarness::start("t165_exposure").await?;
    harness.activate_experiment().await?;
    let identity = harness.provision("event-idempotency-exposure").await?;
    let document = harness.resolve_assigned(&identity, 1).await?;
    let event_id = uuid_at(0x21, 1);
    let body = rendered_body(&document, &event_id);

    let (first_status, first) = harness.ingest(&identity, body.clone()).await?;
    let (received_at, canonical) = assert_counted(first_status, &first, &event_id).await?;

    for _ in 1..EXACT_RETRY_COUNT {
        let (status, retry) = harness.ingest(&identity, body.clone()).await?;
        let (retry_received, retry_canonical) = assert_counted(status, &retry, &event_id).await?;
        ensure!(retry_received == received_at);
        ensure!(retry_canonical == canonical);
    }

    ensure!(harness.event_count("experiment_variant_rendered").await? == 1);
    ensure!(harness.counted_exposure_count().await? == 1);
    harness.cleanup().await
}

#[tokio::test]
async fn onboarding_event_idempotency_changed_canonical_payload_is_event_identifier_reused()
-> Result<()> {
    let harness = EventIdempotencyHarness::start("t165_reused").await?;
    harness.activate_experiment().await?;
    let identity = harness.provision("event-idempotency-reused").await?;
    let document = harness.resolve_assigned(&identity, 1).await?;
    let event_id = uuid_at(0x21, 2);

    let (first_status, first) = harness
        .ingest(&identity, started_body(&document, &event_id))
        .await?;
    let received_at = assert_recorded(first_status, &first, &event_id).await?;
    ensure!(harness.fact_count("start").await? == 1);

    let (status, reused) = harness
        .ingest(&identity, exited_body(&document, &event_id))
        .await?;
    ensure!(
        status == StatusCode::CONFLICT,
        "changed payload must conflict: {reused}"
    );
    ensure!(reused["code"] == "event_identifier_reused");
    ensure!(reused["messageId"] == "error.event_identifier_reused");
    ensure!(reused["context"]["eventId"] == event_id);
    ensure!(reused["context"]["retryable"] == false);
    assert_no_owner_fields(&reused)?;

    let (retry_status, retry) = harness
        .ingest(&identity, started_body(&document, &event_id))
        .await?;
    let retry_received = assert_recorded(retry_status, &retry, &event_id).await?;
    ensure!(retry_received == received_at);
    ensure!(harness.event_count("onboarding_started").await? == 1);
    ensure!(harness.event_count("onboarding_exited").await? == 0);
    ensure!(harness.fact_count("start").await? == 1);
    ensure!(harness.fact_count("exit").await? == 0);
    harness.cleanup().await
}

#[tokio::test]
async fn onboarding_event_idempotency_exact_exit_retry_100_records_one_exit() -> Result<()> {
    let harness = EventIdempotencyHarness::start("t165_exit").await?;
    harness.activate_experiment().await?;
    let identity = harness.provision("event-idempotency-exit").await?;
    let document = harness.resolve_assigned(&identity, 1).await?;
    let event_id = uuid_at(0x24, 1);
    let body = exited_body(&document, &event_id);

    let (first_status, first) = harness.ingest(&identity, body.clone()).await?;
    let received_at = assert_recorded(first_status, &first, &event_id).await?;

    for _ in 1..EXACT_RETRY_COUNT {
        let (status, retry) = harness.ingest(&identity, body.clone()).await?;
        let retry_received = assert_recorded(status, &retry, &event_id).await?;
        ensure!(retry_received == received_at);
    }

    ensure!(harness.event_count("onboarding_exited").await? == 1);
    ensure!(harness.fact_count("exit").await? == 1);
    harness.cleanup().await
}

#[tokio::test]
async fn onboarding_event_idempotency_natural_keys_count_once_and_validation_attempts_remain_distinct()
-> Result<()> {
    let harness = EventIdempotencyHarness::start("t165_facts").await?;
    harness.activate_experiment().await?;
    let identity = harness.provision("event-idempotency-facts").await?;
    let document = harness.resolve_assigned(&identity, 1).await?;

    let (start_status, _) = harness
        .ingest(&identity, started_body(&document, &uuid_at(0x20, 1)))
        .await?;
    ensure!(start_status == StatusCode::OK);
    let (start_again_status, start_again) = harness
        .ingest(&identity, started_body(&document, &uuid_at(0x20, 2)))
        .await?;
    ensure!(start_again_status == StatusCode::OK, "{start_again}");
    ensure!(harness.event_count("onboarding_started").await? == 2);
    ensure!(harness.fact_count("start").await? == 1);

    let (exit_status, _) = harness
        .ingest(&identity, exited_body(&document, &uuid_at(0x24, 1)))
        .await?;
    ensure!(exit_status == StatusCode::OK);
    let (exit_again_status, _) = harness
        .ingest(&identity, exited_body(&document, &uuid_at(0x24, 2)))
        .await?;
    ensure!(exit_again_status == StatusCode::OK);
    ensure!(harness.event_count("onboarding_exited").await? == 2);
    ensure!(harness.fact_count("exit").await? == 1);

    let (fallback_status, _) = harness
        .ingest(&identity, fallback_body(&document, &uuid_at(0x25, 1)))
        .await?;
    ensure!(fallback_status == StatusCode::OK);
    let (fallback_again_status, _) = harness
        .ingest(&identity, fallback_body(&document, &uuid_at(0x25, 2)))
        .await?;
    ensure!(fallback_again_status == StatusCode::OK);
    ensure!(harness.event_count("safe_fallback_rendered").await? == 2);
    ensure!(harness.fact_count("fallback").await? == 1);

    let (sync_status, _) = harness
        .ingest(
            &identity,
            sync_failed_body(&document, &uuid_at(0x26, 1), "account_access_unavailable"),
        )
        .await?;
    ensure!(sync_status == StatusCode::OK);
    let (sync_again_status, _) = harness
        .ingest(
            &identity,
            sync_failed_body(&document, &uuid_at(0x26, 2), "account_access_unavailable"),
        )
        .await?;
    ensure!(sync_again_status == StatusCode::OK);
    let (sync_other_status, _) = harness
        .ingest(
            &identity,
            sync_failed_body(&document, &uuid_at(0x26, 3), "token_expired"),
        )
        .await?;
    ensure!(sync_other_status == StatusCode::OK);
    ensure!(harness.event_count("synchronization_failed").await? == 3);
    ensure!(harness.fact_count("sync_failure").await? == 2);

    let (validation_status, _) = harness
        .ingest(&identity, validation_body(&document, &uuid_at(0x22, 1)))
        .await?;
    ensure!(validation_status == StatusCode::OK);
    let (validation_again_status, _) = harness
        .ingest(&identity, validation_body(&document, &uuid_at(0x22, 2)))
        .await?;
    ensure!(validation_again_status == StatusCode::OK);
    ensure!(harness.event_count("validation_error").await? == 2);
    ensure!(harness.fact_count("validation").await? == 2);

    harness.cleanup().await
}

#[tokio::test]
async fn onboarding_event_idempotency_closed_seven_variants_are_recorded() -> Result<()> {
    let harness = EventIdempotencyHarness::start("t165_variants").await?;
    harness.activate_experiment().await?;
    let identity = harness.provision("event-idempotency-variants").await?;
    let document = harness.resolve_assigned(&identity, 1).await?;

    let variants = [
        (
            "onboarding_started",
            started_body(&document, &uuid_at(0x20, 1)),
        ),
        (
            "experiment_variant_rendered",
            rendered_body(&document, &uuid_at(0x21, 1)),
        ),
        (
            "validation_error",
            validation_body(&document, &uuid_at(0x22, 1)),
        ),
        (
            "onboarding_completed",
            completed_body(&document, &uuid_at(0x23, 1)),
        ),
        (
            "onboarding_exited",
            exited_body(&document, &uuid_at(0x24, 1)),
        ),
        (
            "safe_fallback_rendered",
            fallback_body(&document, &uuid_at(0x25, 1)),
        ),
        (
            "synchronization_failed",
            sync_failed_body(&document, &uuid_at(0x26, 1), "account_access_unavailable"),
        ),
    ];

    for (event_type, body) in variants {
        let (status, response) = harness.ingest(&identity, body).await?;
        ensure!(
            status == StatusCode::OK,
            "{event_type} must ingest: {response}"
        );
        ensure!(response["eventId"].is_string());
        assert_no_owner_fields(&response)?;
        ensure!(harness.event_count(event_type).await? == 1);
    }

    let mut unknown = started_body(&document, &uuid_at(0x20, 9));
    unknown["eventType"] = json!("not_a_closed_event_type");
    let (unknown_status, unknown_body) = harness.ingest(&identity, unknown).await?;
    ensure!(unknown_status == StatusCode::UNPROCESSABLE_ENTITY);
    ensure!(unknown_body["code"] == "event_payload_invalid");

    ensure!(harness.counted_exposure_count().await? == 1);
    harness.cleanup().await
}
