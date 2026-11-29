//! T185 analytics-delivery faults (`analytics_delivery_fault_*`).
//!
//! Proves a valid profile mutation reaches its normal terminal result when the
//! outbox worker is not running and when exposure ingestion is unavailable
//! (AC-US4-005, FR-OFF-010, FM-OFF-006, RISK-017, quickstart §8). The exposure
//! remains uningested under the approved 10-attempt bound; an unassociated
//! completion is excluded from experiment calculations. Client reconnect
//! orchestration remains T226/T235.

use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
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
use api_runtime::workers::{
    NoopOutboxWorkerSignals, OutboxWorker, OutboxWorkerStop, OutboxWorkerTick,
};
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
use language_profile::application::{
    DEFAULT_MAX_DELIVERY_ATTEMPTS, FIRST_LANGUAGE_SET_ACCEPTED_V1,
    FirstLanguageSetAcceptedV1Envelope, ReadCatalogue,
};
use language_profile::domain::catalogue::{
    CatalogueInput, LanguageOptionInput, ValidatedCatalogue,
};
use language_profile::interface::catalogue_runtime::CatalogueRuntime;
use language_profile::interface::profile_runtime::ProfileRuntime;
use lewo_tests::identity_phase11::production_policy_provisioner;
use onboarding::application::IssuedDocumentTimingContext;
use onboarding::application::ports::{
    LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID, LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION,
    OUTCOME_WINDOW,
};
use onboarding::application::{
    CompletionProjectionFacts, CountedExposureFacts, CountedExposureOutcomeKind,
    FirstLanguageSetAcceptedV1, LanguageSetId as OnboardingLanguageSetId, OUTCOME_RULE_VERSION,
    ProfileCompletionSourceEventId, derive_experiment_outcomes,
};
use onboarding::domain::screen_document::{
    CorrelationId, OnboardingSessionId, OperationId, ScreenDocumentId,
};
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
const ISSUER: &str = "https://securetoken.google.com/lewo-analytics-delivery-fault";
const FAMILY_DIR: &str = "profile/role-invariants";
const BASELINE_CAPABILITIES: &str = "v1/capabilities/baseline-v1.json";
const TIMING_SECRET: [u8; 32] = [0x71; 32];
const EVENT_DIGEST_SECRET: [u8; 32] = [0x5a; 32];
const OCCURRED_AT: &str = "2026-07-20T12:05:00Z";
const MUTATION_NATIVE: &str = "1d58cb8a-8e79-4a42-9e51-8ce19019b980";
const MUTATION_LEARNING: &str = "5e3a8df3-4fc2-46b8-ae5d-2d4c91a66e70";
const MUTATION_TARGET: &str = "0b9e6ad5-6d4a-4f31-8c27-0e8c71a93d11";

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
        RequestCorrelationId::new(format!("a185a185-a185-4185-b185-{n:012x}"))
            .expect("sequential request correlation")
    }
}

struct IssuedDocuments {
    inner: Mutex<HashMap<[u8; 16], IssuedDocumentTimingContext>>,
    unavailable: AtomicBool,
}

impl IssuedDocuments {
    fn new() -> Self {
        Self {
            inner: Mutex::new(HashMap::new()),
            unavailable: AtomicBool::new(false),
        }
    }

    fn remember(&self, document_id: ScreenDocumentId, context: IssuedDocumentTimingContext) {
        self.inner
            .lock()
            .expect("issued-document map")
            .insert(document_id.as_bytes(), context);
    }

    fn set_unavailable(&self, unavailable: bool) {
        self.unavailable.store(unavailable, Ordering::SeqCst);
    }
}

#[async_trait]
impl IssuedDocumentTimingLookup for IssuedDocuments {
    async fn lookup(
        &self,
        _owner: ProductUserId,
        document_id: ScreenDocumentId,
    ) -> Result<Option<IssuedDocumentTimingContext>, IssuedDocumentTimingLookupError> {
        if self.unavailable.load(Ordering::SeqCst) {
            return Err(IssuedDocumentTimingLookupError::Unavailable);
        }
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

struct DeliveryFaultHarness {
    _environment: PostgresTestEnv,
    database: IsolatedDatabase,
    admin: PgPool,
    identity_pool: PgPool,
    profile_pool: PgPool,
    onboarding_pool: PgPool,
    identity_clock: Arc<FixedClock>,
    profile: ProfileRuntime,
    onboarding: OnboardingRuntime,
    documents: Arc<IssuedDocuments>,
    router: Router,
}

impl DeliveryFaultHarness {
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
        let documents = Arc::new(IssuedDocuments::new());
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
            profile,
            onboarding,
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

    fn set_exposure_lookup_unavailable(&self, unavailable: bool) {
        self.documents.set_unavailable(unavailable);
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
        post_once(self, identity, "/api/v1/onboarding/events", body).await
    }

    async fn mutate(
        &self,
        identity: &ExternalIdentity,
        document: &ResolvedDocument,
    ) -> Result<(StatusCode, Value)> {
        post_json(
            self,
            identity,
            "/api/v1/language-profile/mutations",
            json!({
                "operationId": document.operation_id,
                "screenDocumentId": document.document_id,
                "onboardingSessionId": document.session_id,
                "correlationId": document.correlation_id,
                "nativeLanguageOptionId": MUTATION_NATIVE,
                "learningLanguageOptionId": MUTATION_LEARNING,
                "targetLanguageOptionIds": [MUTATION_TARGET],
            }),
        )
        .await
    }

    async fn read_profile(&self, identity: &ExternalIdentity) -> Result<(StatusCode, Value)> {
        let request =
            authenticated_request("GET", "/api/v1/language-profile", Body::empty(), identity)?;
        json_response(self.router.clone(), request).await
    }

    fn worker(&self) -> OutboxWorker {
        OutboxWorker::new(
            self.profile.profile_outbox(),
            self.onboarding.deliver_profile_event(),
            Arc::new(NoopOutboxWorkerSignals),
            Duration::ZERO,
        )
    }

    async fn outbox_row(&self) -> Result<OutboxRow> {
        let row: (i64, i64, i32, Option<String>) = sqlx::query_as(
            "SELECT
                COUNT(*)::bigint,
                COUNT(*) FILTER (WHERE processed_at IS NOT NULL)::bigint,
                COALESCE(MAX(attempt_count), 0),
                MAX(processed_at::pg_catalog.text)
               FROM language_profile.profile_outbox
              WHERE event_type = $1",
        )
        .bind(FIRST_LANGUAGE_SET_ACCEPTED_V1)
        .fetch_one(&self.admin)
        .await
        .context("read profile outbox")?;
        Ok(OutboxRow {
            count: row.0,
            processed_count: row.1,
            max_attempt_count: row.2,
            processed_at: row.3,
        })
    }

    async fn projection_count(&self) -> Result<i64> {
        sqlx::query_scalar("SELECT COUNT(*)::bigint FROM onboarding.profile_completion_projections")
            .fetch_one(&self.admin)
            .await
            .context("count completion projections")
    }

    async fn counted_exposure_count(&self) -> Result<i64> {
        sqlx::query_scalar("SELECT COUNT(*)::bigint FROM onboarding.counted_exposures")
            .fetch_one(&self.admin)
            .await
            .context("count counted exposures")
    }

    async fn language_set_heads(&self) -> Result<i64> {
        sqlx::query_scalar("SELECT COUNT(*)::bigint FROM language_profile.language_profiles")
            .fetch_one(&self.admin)
            .await
            .context("count language profile heads")
    }

    async fn claimed_envelope(&self) -> Result<FirstLanguageSetAcceptedV1Envelope> {
        let claimed = self
            .profile
            .profile_outbox()
            .claim_available()
            .await?
            .context("claim FirstLanguageSetAcceptedV1")?;
        let envelope = claimed.envelope().clone();
        self.profile
            .profile_outbox()
            .release(claimed.claim())
            .await
            .context("release claimed outbox after inspection")?;
        Ok(envelope)
    }

    async fn cleanup(self) -> Result<()> {
        self.identity_pool.close().await;
        self.profile_pool.close().await;
        self.onboarding_pool.close().await;
        self.admin.close().await;
        self.database.cleanup().await
    }
}

struct OutboxRow {
    count: i64,
    processed_count: i64,
    max_attempt_count: i32,
    processed_at: Option<String>,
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
    let identity_login = "t185_identity_access".to_owned();
    let profile_login = "t185_language_profile".to_owned();
    let onboarding_login = "t185_onboarding".to_owned();
    let password = "synthetic_t185_password";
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
    format!("{group:02x}a185a1-a185-4a85-8185-{index:012x}")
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

fn rendered_body(document: &ResolvedDocument, event_id: &str) -> Value {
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
    })
}

fn consume_event(
    envelope: &FirstLanguageSetAcceptedV1Envelope,
) -> Result<FirstLanguageSetAcceptedV1> {
    FirstLanguageSetAcceptedV1::try_from_versioned(
        envelope.event_type(),
        envelope.event_version(),
        envelope.language_set_version(),
        ProfileCompletionSourceEventId::from_bytes(envelope.event_id().as_bytes()),
        OnboardingLanguageSetId::from_bytes(envelope.language_set_id().as_bytes()),
        envelope.product_user_id(),
        envelope.occurred_at(),
        OperationId::from_bytes(envelope.operation_id().as_bytes()),
        OnboardingSessionId::from_bytes(envelope.onboarding_session_id().as_bytes()),
        ScreenDocumentId::from_bytes(envelope.document_id().as_bytes()),
        CorrelationId::from_bytes(envelope.correlation_id().as_bytes()),
    )
    .map_err(|error| anyhow::anyhow!("versioned envelope: {error}"))
}

fn outcome_window_micros() -> i64 {
    i64::try_from(OUTCOME_WINDOW.as_micros()).expect("reviewed 24h window fits i64")
}

fn unassociated_cutoff(occurred_at: ServerInstant) -> ServerInstant {
    ServerInstant::from_unix_micros(occurred_at.as_unix_micros() + outcome_window_micros())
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

async fn post_once(
    harness: &DeliveryFaultHarness,
    identity: &ExternalIdentity,
    uri: &str,
    body: Value,
) -> Result<(StatusCode, Value)> {
    let request = authenticated_request("POST", uri, Body::from(body.to_string()), identity)?;
    json_response(harness.router.clone(), request).await
}

async fn post_json(
    harness: &DeliveryFaultHarness,
    identity: &ExternalIdentity,
    uri: &str,
    body: Value,
) -> Result<(StatusCode, Value)> {
    let mut last = None;
    for attempt in 1_u8..=4 {
        let (status, response_body) = post_once(harness, identity, uri, body.clone()).await?;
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

fn assert_accepted_mutation(
    status: StatusCode,
    body: &Value,
    document: &ResolvedDocument,
) -> Result<()> {
    ensure!(
        status == StatusCode::OK,
        "valid mutation must succeed, got {status}: {body}"
    );
    ensure!(
        body.get("kind").and_then(Value::as_str) == Some("accepted"),
        "expected accepted mutation, body={body}"
    );
    ensure!(
        body.get("createdFirstLanguageSet").and_then(Value::as_bool) == Some(true),
        "expected createdFirstLanguageSet true, body={body}"
    );
    ensure!(body["operationId"] == document.operation_id);
    ensure!(body["profile"]["version"] == 1);
    ensure!(body.get("productUserId").is_none());
    Ok(())
}

fn assert_exposure_unavailable(status: StatusCode, body: &Value) -> Result<()> {
    ensure!(
        status == StatusCode::SERVICE_UNAVAILABLE,
        "exposure ingest outage must be unavailable, got {status}: {body}"
    );
    ensure!(body["code"] == "identity_unavailable");
    Ok(())
}

#[tokio::test]
async fn analytics_delivery_fault_mutation_succeeds_when_outbox_worker_unavailable() -> Result<()> {
    let harness = DeliveryFaultHarness::start("t185_worker").await?;
    harness.activate_experiment().await?;
    let identity = harness.provision("analytics-delivery-worker").await?;
    let document = harness.resolve_assigned(&identity, 1).await?;

    let (status, body) = harness.mutate(&identity, &document).await?;
    assert_accepted_mutation(status, &body, &document)?;

    let outbox = harness.outbox_row().await?;
    ensure!(outbox.count == 1, "first save must append one outbox event");
    ensure!(
        outbox.processed_count == 0 && outbox.processed_at.is_none(),
        "unavailable worker must leave the outbox queued"
    );
    ensure!(
        outbox.max_attempt_count == 0,
        "queued delivery must remain inside the 10-attempt bound, got {}",
        outbox.max_attempt_count
    );
    ensure!(DEFAULT_MAX_DELIVERY_ATTEMPTS == 10);
    ensure!(harness.projection_count().await? == 0);
    ensure!(harness.language_set_heads().await? == 1);

    let (read_status, read_body) = harness.read_profile(&identity).await?;
    ensure!(
        read_status == StatusCode::OK,
        "accepted profile must remain readable: {read_body}"
    );
    ensure!(read_body["version"] == 1);

    harness.cleanup().await
}

#[tokio::test]
async fn analytics_delivery_fault_mutation_succeeds_when_exposure_ingest_unavailable() -> Result<()>
{
    let harness = DeliveryFaultHarness::start("t185_ingest").await?;
    harness.activate_experiment().await?;
    let identity = harness.provision("analytics-delivery-ingest").await?;
    let document = harness.resolve_assigned(&identity, 2).await?;
    harness.set_exposure_lookup_unavailable(true);

    let event_id = uuid_at(0x21, 2);
    let (ingest_status, ingest_body) = harness
        .ingest(&identity, rendered_body(&document, &event_id))
        .await?;
    assert_exposure_unavailable(ingest_status, &ingest_body)?;
    ensure!(harness.counted_exposure_count().await? == 0);

    let (status, body) = harness.mutate(&identity, &document).await?;
    assert_accepted_mutation(status, &body, &document)?;
    ensure!(harness.language_set_heads().await? == 1);
    ensure!(harness.counted_exposure_count().await? == 0);

    let outbox = harness.outbox_row().await?;
    ensure!(outbox.count == 1);
    ensure!(outbox.processed_count == 0);
    ensure!(outbox.max_attempt_count < DEFAULT_MAX_DELIVERY_ATTEMPTS);

    let envelope = harness.claimed_envelope().await?;
    let completion = CompletionProjectionFacts::from_accepted_event(&consume_event(&envelope)?);
    let outcomes = derive_experiment_outcomes(
        OUTCOME_RULE_VERSION,
        unassociated_cutoff(envelope.occurred_at()),
        &[],
        &[completion],
        &[],
    )
    .map_err(|error| anyhow::anyhow!("reviewed outcome rule: {error}"))?;
    ensure!(outcomes.completed_count() == 0);
    ensure!(outcomes.abandoned_count() == 0);
    ensure!(
        outcomes.unassociated_completion_count() == 1,
        "completion without a counted exposure must be excluded"
    );

    harness.cleanup().await
}

#[tokio::test]
async fn analytics_delivery_fault_delayed_delivery_does_not_rollback_accepted_profile() -> Result<()>
{
    let harness = DeliveryFaultHarness::start("t185_delayed").await?;
    harness.activate_experiment().await?;
    let identity = harness.provision("analytics-delivery-delayed").await?;
    let document = harness.resolve_assigned(&identity, 3).await?;

    let (status, body) = harness.mutate(&identity, &document).await?;
    assert_accepted_mutation(status, &body, &document)?;
    ensure!(harness.outbox_row().await?.processed_count == 0);
    ensure!(harness.projection_count().await? == 0);

    let worker = harness.worker();
    let stop = OutboxWorkerStop::new();
    ensure!(worker.tick(&stop).await == OutboxWorkerTick::Delivered);
    ensure!(harness.outbox_row().await?.processed_count == 1);
    ensure!(harness.projection_count().await? == 1);
    ensure!(harness.language_set_heads().await? == 1);

    let (read_status, read_body) = harness.read_profile(&identity).await?;
    ensure!(
        read_status == StatusCode::OK,
        "delayed delivery must not roll back the save: {read_body}"
    );
    ensure!(read_body["version"] == 1);

    let (retry_status, retry_body) = harness.mutate(&identity, &document).await?;
    assert_accepted_mutation(retry_status, &retry_body, &document)?;
    ensure!(retry_body["profile"]["version"] == 1);
    ensure!(harness.language_set_heads().await? == 1);

    harness.cleanup().await
}

#[tokio::test]
async fn analytics_delivery_fault_lost_response_retries_while_delivery_unavailable() -> Result<()> {
    let harness = DeliveryFaultHarness::start("t185_retry").await?;
    harness.activate_experiment().await?;
    let identity = harness.provision("analytics-delivery-retry").await?;
    let document = harness.resolve_assigned(&identity, 4).await?;

    let (first_status, first) = harness.mutate(&identity, &document).await?;
    assert_accepted_mutation(first_status, &first, &document)?;
    let (retry_status, retry) = harness.mutate(&identity, &document).await?;
    assert_accepted_mutation(retry_status, &retry, &document)?;
    ensure!(retry["profile"]["version"] == first["profile"]["version"]);
    ensure!(retry["profile"]["accountBindingId"] == first["profile"]["accountBindingId"]);

    let outbox = harness.outbox_row().await?;
    ensure!(
        outbox.count == 1,
        "exact retry must not append a second outbox event"
    );
    ensure!(outbox.processed_count == 0);
    ensure!(harness.projection_count().await? == 0);
    ensure!(harness.language_set_heads().await? == 1);

    harness.cleanup().await
}

#[tokio::test]
async fn analytics_delivery_fault_late_association_after_ingest_outage() -> Result<()> {
    let harness = DeliveryFaultHarness::start("t185_late").await?;
    harness.activate_experiment().await?;
    let identity = harness.provision("analytics-delivery-late").await?;
    let document = harness.resolve_assigned(&identity, 5).await?;
    harness.set_exposure_lookup_unavailable(true);

    let event_id = uuid_at(0x21, 5);
    let (ingest_status, ingest_body) = harness
        .ingest(&identity, rendered_body(&document, &event_id))
        .await?;
    assert_exposure_unavailable(ingest_status, &ingest_body)?;

    let (status, body) = harness.mutate(&identity, &document).await?;
    assert_accepted_mutation(status, &body, &document)?;

    harness.set_exposure_lookup_unavailable(false);
    let (late_status, late_body) = harness
        .ingest(&identity, rendered_body(&document, &event_id))
        .await?;
    ensure!(
        late_status == StatusCode::OK && late_body["kind"] == "counted",
        "delayed exposure must ingest after the outage, got {late_status}: {late_body}"
    );
    ensure!(harness.counted_exposure_count().await? == 1);

    let worker = harness.worker();
    let stop = OutboxWorkerStop::new();
    ensure!(worker.tick(&stop).await == OutboxWorkerTick::Delivered);
    ensure!(harness.projection_count().await? == 1);
    ensure!(harness.language_set_heads().await? == 1);
    ensure!(
        harness
            .profile
            .profile_outbox()
            .claim_available()
            .await?
            .is_none(),
        "delivered outbox must no longer be claimable"
    );

    let (language_set_id, owner, accepted_at): (String, String, i64) = sqlx::query_as(
        "SELECT language_set_id::text, product_user_id::text,
                (EXTRACT(EPOCH FROM accepted_at) * 1000000)::bigint
           FROM onboarding.profile_completion_projections",
    )
    .fetch_one(&harness.admin)
    .await?;
    let canonical_exposure_at: i64 = sqlx::query_scalar(
        "SELECT (EXTRACT(EPOCH FROM canonical_exposure_at) * 1000000)::bigint
           FROM onboarding.counted_exposures",
    )
    .fetch_one(&harness.admin)
    .await?;
    let owner = ProductUserId::from_bytes(parse_uuid_bytes(&owner)?);
    let completion = CompletionProjectionFacts::new(
        OnboardingLanguageSetId::from_bytes(parse_uuid_bytes(&language_set_id)?),
        owner,
        OperationId::from_bytes(parse_uuid_bytes(&document.operation_id)?),
        OnboardingSessionId::from_bytes(parse_uuid_bytes(&document.session_id)?),
        ScreenDocumentId::from_bytes(parse_uuid_bytes(&document.document_id)?),
        ServerInstant::from_unix_micros(accepted_at),
    );
    let exposure = CountedExposureFacts::new(
        owner,
        OnboardingSessionId::from_bytes(parse_uuid_bytes(&document.session_id)?),
        OperationId::from_bytes(parse_uuid_bytes(&document.operation_id)?),
        ScreenDocumentId::from_bytes(parse_uuid_bytes(&document.document_id)?),
        ServerInstant::from_unix_micros(canonical_exposure_at),
    );
    let later = accepted_at.max(canonical_exposure_at);
    let outcomes = derive_experiment_outcomes(
        OUTCOME_RULE_VERSION,
        ServerInstant::from_unix_micros(later.saturating_add(1_000_000)),
        &[exposure],
        &[completion],
        &[],
    )
    .map_err(|error| anyhow::anyhow!("reviewed outcome rule: {error}"))?;
    ensure!(outcomes.abandoned_count() == 0);
    ensure!(
        outcomes.unassociated_completion_count() == 0,
        "shared correlation fields must associate a delayed counted exposure"
    );
    ensure!(outcomes.counted_outcomes().len() == 1);
    if accepted_at >= canonical_exposure_at {
        ensure!(outcomes.completed_count() == 1);
        ensure!(outcomes.counted_outcomes()[0].kind() == CountedExposureOutcomeKind::Completed);
    } else {
        ensure!(outcomes.counted_outcomes()[0].kind() == CountedExposureOutcomeKind::WindowOpen);
    }

    harness.cleanup().await
}
