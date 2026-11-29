//! T166 exposure-timing matrix through `POST /api/v1/onboarding/events`.
//!
//! Fixture family `exposure/render-and-time` (AC-US3-006, quickstart §8, RISK-016):
//! online receipt, valid anchored offline, delayed ingestion, skewed client wall
//! clock, unverifiable/forged evidence, clock discontinuity, and out-of-range
//! derived times. Valid offline fixtures derive `canonicalExposureAt` from
//! `anchoredAt + elapsed` and never substitute `receivedAt` or `occurredAt`.
//! Unverifiable and out-of-range fixtures stay `diagnostic_only` with zero counted
//! exposures. Assignment/receipt without render remains T155; event-ID retries
//! remain T165; analysis contribution windows remain T182.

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
use jsonwebtoken::{EncodingKey, decode_header};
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
const ISSUER: &str = "https://securetoken.google.com/lewo-exposure-timing";
const FAMILY_DIR: &str = "profile/role-invariants";
const BASELINE_CAPABILITIES: &str = "v1/capabilities/baseline-v1.json";
const TIMING_SECRET: [u8; 32] = [0x71; 32];
const EVENT_DIGEST_SECRET: [u8; 32] = [0x5a; 32];
const OCCURRED_AT: &str = "2026-07-20T12:05:00Z";
const SKEWED_OCCURRED_AT: &str = "2020-01-01T00:00:00Z";
const MICROS_PER_MILLISECOND: i64 = 1_000;
const DELAY_AFTER_ISSUE: Duration = Duration::from_secs(35);
const OFFLINE_ELAPSED_MS: u32 = 5_000;
const FUTURE_ELAPSED_MS: u32 = 120_000;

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
        RequestCorrelationId::new(format!("16616616-6166-4166-b166-{n:012x}"))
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

impl ResolvedDocument {
    fn anchored_at_micros(&self) -> Result<i64> {
        decode_jwt_payload(&self.token)?["aat"]
            .as_i64()
            .context("timing-anchor aat")
    }
}

struct ExposureTimingHarness {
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

impl ExposureTimingHarness {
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
    let identity_login = "t166_identity_access".to_owned();
    let profile_login = "t166_language_profile".to_owned();
    let onboarding_login = "t166_onboarding".to_owned();
    let password = "synthetic_t166_password";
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
    format!("{group:02x}166166-6166-4166-8166-{index:012x}")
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

fn format_rfc3339_utc(micros: i64) -> Result<String> {
    ensure!(micros >= 0, "unix micros must be non-negative");
    let seconds = micros / 1_000_000;
    let subsec_micros = u32::try_from(micros % 1_000_000)?;
    let days = seconds / 86_400;
    let tod = u32::try_from(seconds % 86_400)?;
    let (year, month, day) = civil_from_unix_days(days)?;
    let hour = tod / 3_600;
    let minute = (tod % 3_600) / 60;
    let second = tod % 60;
    if subsec_micros == 0 {
        Ok(format!(
            "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z"
        ))
    } else {
        Ok(format!(
            "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{subsec_micros:06}Z"
        ))
    }
}

fn civil_from_unix_days(days: i64) -> Result<(i32, u32, u32)> {
    let z = days.checked_add(719_468).context("civil day overflow")?;
    let era = if z >= 0 {
        z
    } else {
        z.checked_sub(146_096).context("civil era underflow")?
    } / 146_097;
    let doe = u32::try_from(z - era * 146_097)?;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = i32::try_from(i64::from(yoe) + era * 400)?;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = year
        .checked_add(i32::from(month <= 2))
        .context("civil year overflow")?;
    Ok((year, month, day))
}

fn expected_offline_canonical(document: &ResolvedDocument, elapsed_ms: u32) -> Result<String> {
    let candidate = document
        .anchored_at_micros()?
        .checked_add(i64::from(elapsed_ms) * MICROS_PER_MILLISECOND)
        .context("candidate overflow")?;
    format_rfc3339_utc(candidate)
}

fn envelope(document: &ResolvedDocument, event_id: &str, occurred_at: &str) -> Value {
    json!({
        "eventId": event_id,
        "schemaVersion": "1",
        "occurredAt": occurred_at,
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

fn rendered_body(document: &ResolvedDocument, event_id: &str, elapsed_milliseconds: u32) -> Value {
    rendered_body_at(
        document,
        event_id,
        elapsed_milliseconds,
        OCCURRED_AT,
        None,
        document.token.clone(),
        document.variant.as_str(),
        document.correlation_id.clone(),
    )
}

#[allow(clippy::too_many_arguments)]
fn rendered_body_at(
    document: &ResolvedDocument,
    event_id: &str,
    elapsed_milliseconds: u32,
    occurred_at: &str,
    client_occurred_at: Option<&str>,
    token: String,
    variant: &str,
    correlation_id: String,
) -> Value {
    let mut timing = json!({
        "anchorId": document.anchor_id,
        "token": token,
        "elapsedMilliseconds": elapsed_milliseconds,
    });
    if let Some(client_occurred_at) = client_occurred_at {
        timing["clientOccurredAt"] = json!(client_occurred_at);
    }
    let mut body = envelope(document, event_id, occurred_at);
    body["correlationId"] = json!(correlation_id);
    with_fields(
        body,
        json!({
            "eventType": "experiment_variant_rendered",
            "experiment": {
                "experimentKey": LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID,
                "experimentVersion": LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION.to_string(),
                "assignmentId": document.assignment_id,
                "variant": variant,
            },
            "renderEvidence": {
                "visible": true,
                "inAccessibilityTree": true,
                "operable": true,
                "timing": timing,
            },
        }),
    )
}

fn clock_discontinuity_body(document: &ResolvedDocument, event_id: &str) -> Value {
    with_fields(
        envelope(document, event_id, OCCURRED_AT),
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
                    "kind": "clock_discontinuity",
                    "clientOccurredAt": SKEWED_OCCURRED_AT,
                },
            },
        }),
    )
}

fn opposite_variant(variant: &str) -> &'static str {
    if variant == "compact" {
        "guided"
    } else {
        "compact"
    }
}

fn forged_signature_token(token: &str) -> Result<String> {
    let mut parts = token.split('.');
    let header = parts.next().context("timing-anchor header")?;
    let payload = parts.next().context("timing-anchor payload")?;
    let signature = parts.next().context("timing-anchor signature")?;
    ensure!(parts.next().is_none(), "compact JWS has three parts");
    ensure!(!signature.is_empty(), "signature part must exist");
    let last = signature.as_bytes()[signature.len() - 1];
    let flipped = if last == b'A' { 'B' } else { 'A' };
    let prefix = &signature[..signature.len() - 1];
    Ok(format!("{header}.{payload}.{prefix}{flipped}"))
}

fn reencoded_token(token: &str, secret: &[u8], mutate: impl FnOnce(&mut Value)) -> Result<String> {
    let header = decode_header(token).context("decode timing-anchor header")?;
    let mut claims = decode_jwt_payload(token)?;
    mutate(&mut claims);
    let key = EncodingKey::from_secret(secret).context("timing-anchor fixture key")?;
    jsonwebtoken::encode(&header, &claims, &key).context("re-encode timing-anchor token")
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
    harness: &ExposureTimingHarness,
    identity: &ExternalIdentity,
    uri: &str,
    body: Value,
) -> Result<(StatusCode, Value)> {
    let mut last = None;
    for attempt in 1_u8..=8 {
        let request = authenticated_request("POST", uri, Body::from(body.to_string()), identity)?;
        let (status, response_body) = json_response(harness.router.clone(), request).await?;
        if !retryable_infrastructure_unavailable(status, &response_body) {
            return Ok((status, response_body));
        }
        last = Some((status, response_body));
        if attempt < 8 {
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

fn assert_counted(status: StatusCode, body: &Value, event_id: &str) -> Result<(String, String)> {
    ensure!(
        status == StatusCode::OK,
        "counted ingest must succeed: {body}"
    );
    ensure!(body["kind"] == "counted", "expected counted, got {body}");
    ensure!(body["eventId"] == event_id);
    ensure!(body.get("reason").is_none());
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

fn assert_diagnostic(status: StatusCode, body: &Value, event_id: &str, reason: &str) -> Result<()> {
    ensure!(
        status == StatusCode::OK,
        "diagnostic ingest must succeed: {body}"
    );
    ensure!(
        body["kind"] == "diagnostic_only",
        "expected diagnostic_only, got {body}"
    );
    ensure!(body["eventId"] == event_id);
    ensure!(body["reason"] == reason, "expected {reason}, got {body}");
    ensure!(body.get("canonicalExposureAt").is_none());
    assert_no_owner_fields(body)?;
    Ok(())
}

#[tokio::test]
async fn exposure_timing_online_valid_anchor_canonical_equals_server_receipt() -> Result<()> {
    let harness = ExposureTimingHarness::start("t166_online").await?;
    harness.activate_experiment().await?;
    let identity = harness.provision("exposure-timing-online").await?;
    let document = harness.resolve_assigned(&identity, 1).await?;
    ensure!(harness.counted_exposure_count().await? == 0);
    let event_id = uuid_at(0x21, 1);
    let (status, body) = harness
        .ingest(&identity, rendered_body(&document, &event_id, 0))
        .await?;
    let (received_at, canonical) = assert_counted(status, &body, &event_id)?;
    ensure!(
        canonical == received_at,
        "online canonical must equal server receipt, got {canonical} vs {received_at}"
    );
    ensure!(canonical != OCCURRED_AT);
    ensure!(harness.counted_exposure_count().await? == 1);
    harness.cleanup().await
}

#[tokio::test]
async fn exposure_timing_online_window_interior_gaps_use_server_receipt() -> Result<()> {
    let harness = ExposureTimingHarness::start("t166_online_window").await?;
    harness.activate_experiment().await?;
    let identity = harness.provision("exposure-timing-online-window").await?;
    let document = harness.resolve_assigned(&identity, 1).await?;
    let event_id = uuid_at(0x21, 2);
    let (status, body) = harness
        .ingest(&identity, rendered_body(&document, &event_id, 1_000))
        .await?;
    let (received_at, canonical) = assert_counted(status, &body, &event_id)?;
    ensure!(canonical == received_at);
    ensure!(harness.counted_exposure_count().await? == 1);
    harness.cleanup().await
}

#[tokio::test]
async fn exposure_timing_offline_valid_anchor_canonical_is_anchor_plus_elapsed() -> Result<()> {
    let harness = ExposureTimingHarness::start("t166_offline").await?;
    harness.activate_experiment().await?;
    let identity = harness.provision("exposure-timing-offline").await?;
    let document = harness.resolve_assigned(&identity, 1).await?;
    tokio::time::sleep(DELAY_AFTER_ISSUE).await;
    let event_id = uuid_at(0x21, 3);
    let expected = expected_offline_canonical(&document, OFFLINE_ELAPSED_MS)?;
    let (status, body) = harness
        .ingest(
            &identity,
            rendered_body(&document, &event_id, OFFLINE_ELAPSED_MS),
        )
        .await?;
    let (received_at, canonical) = assert_counted(status, &body, &event_id)?;
    ensure!(
        canonical != received_at,
        "offline canonical must not equal delayed receipt"
    );
    ensure!(canonical == expected);
    ensure!(canonical != OCCURRED_AT);
    ensure!(harness.counted_exposure_count().await? == 1);
    harness.cleanup().await
}

#[tokio::test]
async fn exposure_timing_delayed_delivery_does_not_use_received_at() -> Result<()> {
    let harness = ExposureTimingHarness::start("t166_delayed").await?;
    harness.activate_experiment().await?;
    let identity = harness.provision("exposure-timing-delayed").await?;
    let document = harness.resolve_assigned(&identity, 1).await?;
    tokio::time::sleep(DELAY_AFTER_ISSUE).await;
    let event_id = uuid_at(0x21, 4);
    let expected = expected_offline_canonical(&document, 0)?;
    let (status, body) = harness
        .ingest(&identity, rendered_body(&document, &event_id, 0))
        .await?;
    let (received_at, canonical) = assert_counted(status, &body, &event_id)?;
    ensure!(canonical != received_at);
    ensure!(canonical == expected);
    ensure!(harness.counted_exposure_count().await? == 1);
    harness.cleanup().await
}

#[tokio::test]
async fn exposure_timing_skewed_client_wall_clock_does_not_replace_derived_canonical() -> Result<()>
{
    let harness = ExposureTimingHarness::start("t166_skew").await?;
    harness.activate_experiment().await?;
    let identity = harness.provision("exposure-timing-skew").await?;
    let document = harness.resolve_assigned(&identity, 1).await?;
    tokio::time::sleep(DELAY_AFTER_ISSUE).await;
    let event_id = uuid_at(0x21, 5);
    let expected = expected_offline_canonical(&document, OFFLINE_ELAPSED_MS)?;
    let (status, body) = harness
        .ingest(
            &identity,
            rendered_body_at(
                &document,
                &event_id,
                OFFLINE_ELAPSED_MS,
                SKEWED_OCCURRED_AT,
                Some(SKEWED_OCCURRED_AT),
                document.token.clone(),
                document.variant.as_str(),
                document.correlation_id.clone(),
            ),
        )
        .await?;
    let (received_at, canonical) = assert_counted(status, &body, &event_id)?;
    ensure!(canonical != received_at);
    ensure!(canonical != SKEWED_OCCURRED_AT);
    ensure!(canonical == expected);
    ensure!(harness.counted_exposure_count().await? == 1);
    harness.cleanup().await
}

#[tokio::test]
async fn exposure_timing_clock_discontinuity_is_diagnostic_only() -> Result<()> {
    let harness = ExposureTimingHarness::start("t166_discontinuity").await?;
    harness.activate_experiment().await?;
    let identity = harness.provision("exposure-timing-discontinuity").await?;
    let document = harness.resolve_assigned(&identity, 1).await?;
    let event_id = uuid_at(0x21, 6);
    let (status, body) = harness
        .ingest(&identity, clock_discontinuity_body(&document, &event_id))
        .await?;
    assert_diagnostic(status, &body, &event_id, "clock_discontinuity")?;
    ensure!(harness.counted_exposure_count().await? == 0);
    harness.cleanup().await
}

#[tokio::test]
async fn exposure_timing_forged_signature_key_purpose_binding_and_variant_are_diagnostic_only()
-> Result<()> {
    let harness = ExposureTimingHarness::start("t166_forged").await?;
    harness.activate_experiment().await?;
    let identity = harness.provision("exposure-timing-forged").await?;
    let document = harness.resolve_assigned(&identity, 1).await?;

    let signature_event = uuid_at(0x31, 1);
    let (status, body) = harness
        .ingest(
            &identity,
            rendered_body_at(
                &document,
                &signature_event,
                0,
                OCCURRED_AT,
                None,
                forged_signature_token(&document.token)?,
                document.variant.as_str(),
                document.correlation_id.clone(),
            ),
        )
        .await?;
    assert_diagnostic(status, &body, &signature_event, "anchor_invalid")
        .context("forged signature")?;

    let key_event = uuid_at(0x31, 2);
    let (status, body) = harness
        .ingest(
            &identity,
            rendered_body_at(
                &document,
                &key_event,
                0,
                OCCURRED_AT,
                None,
                reencoded_token(&document.token, &[0x99; 32], |_| {})?,
                document.variant.as_str(),
                document.correlation_id.clone(),
            ),
        )
        .await?;
    assert_diagnostic(status, &body, &key_event, "anchor_invalid").context("wrong key")?;

    let purpose_event = uuid_at(0x31, 3);
    let (status, body) = harness
        .ingest(
            &identity,
            rendered_body_at(
                &document,
                &purpose_event,
                0,
                OCCURRED_AT,
                None,
                reencoded_token(&document.token, &TIMING_SECRET, |claims| {
                    claims["pur"] = json!("profile-operation-digest");
                })?,
                document.variant.as_str(),
                document.correlation_id.clone(),
            ),
        )
        .await?;
    assert_diagnostic(status, &body, &purpose_event, "anchor_invalid").context("wrong purpose")?;

    let binding_event = uuid_at(0x31, 4);
    let (status, body) = harness
        .ingest(
            &identity,
            rendered_body_at(
                &document,
                &binding_event,
                0,
                OCCURRED_AT,
                None,
                reencoded_token(&document.token, &TIMING_SECRET, |claims| {
                    claims["cid"] = json!(uuid_at(0x99, 4));
                })?,
                document.variant.as_str(),
                document.correlation_id.clone(),
            ),
        )
        .await?;
    assert_diagnostic(status, &body, &binding_event, "anchor_binding_mismatch")
        .context("binding mismatch")?;

    let variant_event = uuid_at(0x31, 5);
    let (status, body) = harness
        .ingest(
            &identity,
            rendered_body_at(
                &document,
                &variant_event,
                0,
                OCCURRED_AT,
                None,
                document.token.clone(),
                opposite_variant(&document.variant),
                document.correlation_id.clone(),
            ),
        )
        .await?;
    assert_diagnostic(status, &body, &variant_event, "variant_mismatch")
        .context("variant mismatch")?;

    ensure!(harness.counted_exposure_count().await? == 0);
    harness.cleanup().await
}

#[tokio::test]
async fn exposure_timing_out_of_range_derived_time_is_diagnostic_only() -> Result<()> {
    let harness = ExposureTimingHarness::start("t166_future").await?;
    harness.activate_experiment().await?;
    let identity = harness.provision("exposure-timing-future").await?;
    let document = harness.resolve_assigned(&identity, 1).await?;
    let event_id = uuid_at(0x21, 7);
    let (status, body) = harness
        .ingest(
            &identity,
            rendered_body(&document, &event_id, FUTURE_ELAPSED_MS),
        )
        .await?;
    assert_diagnostic(status, &body, &event_id, "derived_time_in_future")?;
    ensure!(harness.counted_exposure_count().await? == 0);
    harness.cleanup().await
}
