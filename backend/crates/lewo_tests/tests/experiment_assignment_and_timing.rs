//! T155 experiment assignment and feature/experiment fail-safe delivery.
//!
//! Hits `POST /api/v1/onboarding/screen-documents:resolve` after reviewed feature
//! seed `3004` and experiment seed `3005`. Assigned documents include sticky
//! assignment plus a bound timing anchor. Feature enablement and experiment
//! activation remain independent (FR-EXP-001). Assignment and document receipt
//! do not create counted exposures (FR-EXP-006, RISK-007, AC-US3-003). Stopped
//! experiments force guided delivery without new assignments (FR-EXP-015).
//! Missing or malformed experiment configuration fail-safes to guided with audit.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, ensure};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use api_runtime::composition::resolve_onboarding_screen::ResolveOnboardingScreen;
use api_runtime::config::database::SchemaScopedPoolSet;
use api_runtime::config::settings::RuntimeSettings;
use api_runtime::http::routes::{
    LanguageProfileRouteState, OnboardingScreenRouteState, language_profile_routes,
    register_onboarding_screen_routes,
};
use api_runtime::http::{CorrelationIdProvider, RequestCorrelationId};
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
use onboarding::application::ports::{
    LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID, LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION,
    LANGUAGE_PROFILE_ONBOARDING_FEATURE_KEY,
};
use onboarding::interface::onboarding_runtime::OnboardingRuntime;
use onboarding::interface::timing_anchor::timing_anchor_issuer_from_secret;
use serde::Deserialize;
use serde_json::{Value, json};
use shared_kernel::{ServerClock, ServerInstant};
use sqlx::PgPool;
use test_support::{
    FixedClock, FixtureLoader, IsolatedDatabase, PostgresTestEnv, contract_fixtures_root,
    lewo_test_fixtures_root, runtime_settings_fixture,
};
use tower::ServiceExt;
use url::Url;

const NOW_MICROS: i64 = 1_800_000_000_000_000;
const HORIZON: Duration = Duration::from_secs(180 * 24 * 60 * 60);
const ISSUER: &str = "https://securetoken.google.com/lewo-experiment-assignment";
const FAMILY_DIR: &str = "profile/role-invariants";
const BASELINE_CAPABILITIES: &str = "v1/capabilities/baseline-v1.json";
const ASSIGNED_RECEIPT_COUNT: i64 = 1_000;
const DETERMINISTIC_SUBJECTS: [&str; 4] = [
    "exp-assign-user-a",
    "exp-assign-user-b",
    "exp-assign-user-c",
    "exp-assign-user-d",
];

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

#[derive(Debug, Clone, Copy)]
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
        RequestCorrelationId::new(format!("43434343-4343-4343-b343-{n:012x}"))
            .expect("sequential request correlation")
    }
}

struct ExperimentAssignmentHarness {
    _environment: PostgresTestEnv,
    database: IsolatedDatabase,
    admin: PgPool,
    identity_pool: PgPool,
    profile_pool: PgPool,
    onboarding_pool: PgPool,
    identity_clock: Arc<FixedClock>,
    router: Router,
}

impl ExperimentAssignmentHarness {
    async fn start(prefix: &str) -> Result<Self> {
        let environment = PostgresTestEnv::start().await?;
        let database = environment.create_isolated_database(prefix).await?;
        run_reviewed_migrations(&MigrationConnection::new(database.database_url()))
            .await
            .context("run reviewed migrations")?;
        let admin = database.connect_pool().await?;
        let logins = create_assignment_logins(&admin, database.name()).await?;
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
        let timing_anchors = timing_anchor_issuer_from_secret(vec![0x71; 32], Arc::clone(&wall))
            .context("construct timing-anchor issuer")?;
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
        let router = register_onboarding_screen_routes(
            language_profile_routes(LanguageProfileRouteState::new(
                identity.resolve_product_user(),
                profile.read_language_profile(),
                profile.mutate_language_profile(),
                Arc::clone(&correlation_ids) as Arc<_>,
            )),
            OnboardingScreenRouteState::new(
                identity.resolve_product_user(),
                resolve_onboarding_screen,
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
            router,
        })
    }

    async fn provision(
        &self,
        subject: &str,
        adult: AdultEligibilityDecision,
    ) -> Result<ExternalIdentity> {
        let identity = ExternalIdentity::synthetic_for_tests(ISSUER.to_owned(), subject.to_owned())
            .context("synthetic external identity")?;
        let adult_evidence = match adult {
            AdultEligibilityDecision::Confirmed | AdultEligibilityDecision::Ineligible => {
                Some(AdultPolicyEvidence {
                    kind: "synthetic-attestation".to_owned(),
                    version: "synthetic-adult-v1".to_owned(),
                })
            }
            AdultEligibilityDecision::Unknown | AdultEligibilityDecision::Unavailable => None,
        };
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
                adult_eligibility: adult,
                adult_evidence,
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

    async fn stop_experiment(&self) -> Result<()> {
        sqlx::query(
            "UPDATE onboarding.experiment_configurations
                SET status = 'stopped',
                    started_at = COALESCE(started_at, now()),
                    stopped_at = now(),
                    stop_reason = 'protection_regression',
                    updated_at = now()
              WHERE experiment_id = $1
                AND experiment_version = $2",
        )
        .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID)
        .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION)
        .execute(&self.admin)
        .await
        .context("stop layout experiment")?;
        Ok(())
    }

    async fn disable_feature(&self) -> Result<()> {
        sqlx::query(
            "UPDATE onboarding.onboarding_feature_configurations
                SET enabled = false
              WHERE feature_key = $1",
        )
        .bind(LANGUAGE_PROFILE_ONBOARDING_FEATURE_KEY)
        .execute(&self.admin)
        .await
        .context("disable onboarding feature")?;
        Ok(())
    }

    async fn delete_experiment_row(&self) -> Result<()> {
        sqlx::query(
            "DELETE FROM onboarding.experiment_configurations
              WHERE experiment_id = $1
                AND experiment_version = $2",
        )
        .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID)
        .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION)
        .execute(&self.admin)
        .await
        .context("delete reviewed experiment-configuration row")?;
        Ok(())
    }

    async fn malform_experiment_weights(&self) -> Result<()> {
        sqlx::query(
            "UPDATE onboarding.experiment_configurations
                SET guided_weight_bps = 6000,
                    compact_weight_bps = 4000,
                    updated_at = now()
              WHERE experiment_id = $1
                AND experiment_version = $2",
        )
        .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID)
        .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION)
        .execute(&self.admin)
        .await
        .context("store non-reviewed experiment weights")?;
        Ok(())
    }

    async fn assignment_count(&self) -> Result<i64> {
        sqlx::query_scalar("SELECT COUNT(*) FROM onboarding.experiment_assignments")
            .fetch_one(&self.onboarding_pool)
            .await
            .context("count experiment assignments")
    }

    async fn counted_exposure_count(&self) -> Result<i64> {
        sqlx::query_scalar("SELECT COUNT(*) FROM onboarding.counted_exposures")
            .fetch_one(&self.onboarding_pool)
            .await
            .context("count counted exposures")
    }

    async fn rendered_event_count(&self) -> Result<i64> {
        sqlx::query_scalar(
            "SELECT COUNT(*) FROM onboarding.onboarding_event_ingestions
              WHERE event_type = 'experiment_variant_rendered'",
        )
        .fetch_one(&self.onboarding_pool)
        .await
        .context("count rendered-variant ingestions")
    }

    async fn resolution_count(&self) -> Result<i64> {
        sqlx::query_scalar("SELECT COUNT(*) FROM onboarding.screen_document_resolutions")
            .fetch_one(&self.onboarding_pool)
            .await
            .context("count screen resolutions")
    }

    async fn assignment_decision_audits(&self) -> Result<Vec<(String, String)>> {
        sqlx::query_as(
            "SELECT outcome, reason FROM onboarding.onboarding_audit_records
              WHERE category = 'assignment_decision'
              ORDER BY occurred_at, audit_id",
        )
        .fetch_all(&self.onboarding_pool)
        .await
        .context("load assignment-decision audits")
    }

    async fn cleanup(self) -> Result<()> {
        self.identity_pool.close().await;
        self.profile_pool.close().await;
        self.onboarding_pool.close().await;
        self.admin.close().await;
        self.database.cleanup().await
    }
}

struct AssignmentLogins {
    identity_login: String,
    identity_pw: String,
    profile_login: String,
    profile_pw: String,
    onboarding_login: String,
    onboarding_pw: String,
}

async fn create_assignment_logins(admin: &PgPool, db_name: &str) -> Result<AssignmentLogins> {
    let identity_login = "t155_identity_access".to_owned();
    let profile_login = "t155_language_profile".to_owned();
    let onboarding_login = "t155_onboarding".to_owned();
    let password = "synthetic_t155_password";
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
    Ok(AssignmentLogins {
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

fn operation_id(index: u32) -> String {
    format!("55555555-5555-4000-8000-{index:012x}")
}

fn resolve_body(index: u32, capabilities: &Value) -> Value {
    json!({
        "operationId": operation_id(index),
        "capabilities": capabilities,
    })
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
    harness: &ExperimentAssignmentHarness,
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

async fn resolve_screen(
    harness: &ExperimentAssignmentHarness,
    identity: &ExternalIdentity,
    index: u32,
    capabilities: &Value,
) -> Result<(StatusCode, Value)> {
    post_json(
        harness,
        identity,
        "/api/v1/onboarding/screen-documents:resolve",
        resolve_body(index, capabilities),
    )
    .await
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

fn assert_no_owner_or_exposure_fields(body: &Value) -> Result<()> {
    let serialized = body.to_string();
    ensure!(body.get("productUserId").is_none());
    ensure!(!serialized.contains("productUserId"));
    ensure!(body.get("canonicalExposureAt").is_none());
    ensure!(!serialized.to_ascii_lowercase().contains("counted_exposure"));
    Ok(())
}

fn assert_assigned_document_with_bound_anchor(body: &Value) -> Result<(String, String)> {
    ensure!(body["contractMajor"] == 1);
    ensure!(body["experimentDelivery"]["kind"] == "assigned");
    ensure!(
        body["experimentDelivery"]["experimentKey"] == LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID
    );
    ensure!(
        body["experimentDelivery"]["experimentVersion"]
            == LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION.to_string()
    );
    let assignment_id = body["experimentDelivery"]["assignmentId"]
        .as_str()
        .context("assignmentId")?
        .to_owned();
    let variant = body["experimentDelivery"]["variant"]
        .as_str()
        .context("assigned variant")?
        .to_owned();
    ensure!(variant == "guided" || variant == "compact");
    let document_id = body["screenDocumentId"]
        .as_str()
        .context("screenDocumentId")?;
    let account_binding_id = body["accountBindingId"]
        .as_str()
        .context("accountBindingId")?;
    let session_id = body["onboardingSessionId"]
        .as_str()
        .context("onboardingSessionId")?;
    let correlation_id = body["correlationId"].as_str().context("correlationId")?;
    let anchor = body
        .get("timingAnchor")
        .context("assigned documents must include a timing anchor")?;
    let anchor_id = anchor["anchorId"]
        .as_str()
        .context("timingAnchor.anchorId")?;
    let token = anchor["token"].as_str().context("timingAnchor.token")?;
    ensure!(!token.is_empty(), "timing-anchor token must be present");
    let payload = decode_jwt_payload(token)?;
    ensure!(payload["aid"] == anchor_id);
    ensure!(payload["did"] == document_id);
    ensure!(payload["uid"] == account_binding_id);
    ensure!(payload["sid"] == session_id);
    ensure!(payload["cid"] == correlation_id);
    ensure!(payload["asid"] == assignment_id);
    ensure!(payload["var"] == variant);
    ensure!(payload["eid"] == LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID);
    ensure!(payload["evr"] == LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION);
    ensure!(payload["pur"] == "timing-anchor-v1");
    assert_no_owner_or_exposure_fields(body)?;
    Ok((assignment_id, variant))
}

fn assert_guided_without_assignment(body: &Value, reason: &str) -> Result<()> {
    ensure!(body["contractMajor"] == 1);
    ensure!(body["experimentDelivery"]["kind"] == "guided_without_assignment");
    ensure!(body["experimentDelivery"]["variant"] == "guided");
    ensure!(body["experimentDelivery"]["reason"] == reason);
    ensure!(body.get("timingAnchor").is_none());
    ensure!(body["experimentDelivery"].get("assignmentId").is_none());
    assert_no_owner_or_exposure_fields(body)?;
    Ok(())
}

async fn assert_zero_exposures(harness: &ExperimentAssignmentHarness) -> Result<()> {
    ensure!(
        harness.counted_exposure_count().await? == 0,
        "assignment and document receipt must not create counted exposures"
    );
    ensure!(
        harness.rendered_event_count().await? == 0,
        "assignment and document receipt must not ingest experiment_variant_rendered"
    );
    Ok(())
}

#[tokio::test]
async fn experiment_assignment_assigned_document_includes_bound_anchor() -> Result<()> {
    let harness = ExperimentAssignmentHarness::start("t155_assigned").await?;
    harness.activate_experiment().await?;
    let capabilities = dual_variant_capabilities()?;
    let mut seen_variants = BTreeSet::new();

    for (subject_index, subject) in DETERMINISTIC_SUBJECTS.iter().enumerate() {
        let identity = harness
            .provision(subject, AdultEligibilityDecision::Confirmed)
            .await?;
        let first_op = u32::try_from(subject_index * 2).expect("subject index");
        let (status, first) = resolve_screen(&harness, &identity, first_op, &capabilities).await?;
        ensure!(status == StatusCode::OK, "assigned resolve must succeed");
        let (assignment_id, variant) = assert_assigned_document_with_bound_anchor(&first)?;
        seen_variants.insert(variant.clone());

        let (retry_status, retried) =
            resolve_screen(&harness, &identity, first_op, &capabilities).await?;
        ensure!(retry_status == StatusCode::OK, "exact retry must succeed");
        let (retry_assignment, retry_variant) =
            assert_assigned_document_with_bound_anchor(&retried)?;
        ensure!(retry_assignment == assignment_id);
        ensure!(retry_variant == variant);
        ensure!(retried["screenDocumentId"] == first["screenDocumentId"]);

        let (second_status, second) =
            resolve_screen(&harness, &identity, first_op + 1, &capabilities).await?;
        ensure!(
            second_status == StatusCode::OK,
            "second document must succeed"
        );
        let (second_assignment, second_variant) =
            assert_assigned_document_with_bound_anchor(&second)?;
        ensure!(second_assignment == assignment_id);
        ensure!(second_variant == variant);
    }

    ensure!(
        harness.assignment_count().await?
            == i64::try_from(DETERMINISTIC_SUBJECTS.len()).expect("subject count")
    );
    ensure!(
        !seen_variants.is_empty(),
        "deterministic fixtures must return a version-1 variant"
    );
    assert_zero_exposures(&harness).await?;
    harness.cleanup().await
}

#[tokio::test]
async fn experiment_assignment_feature_enabled_inactive_experiment_delivers_guided() -> Result<()> {
    let harness = ExperimentAssignmentHarness::start("t155_inactive").await?;
    let identity = harness
        .provision("exp-assign-inactive", AdultEligibilityDecision::Confirmed)
        .await?;
    let capabilities = load_contract_json(BASELINE_CAPABILITIES)?;
    let (status, body) = resolve_screen(&harness, &identity, 1, &capabilities).await?;
    ensure!(status == StatusCode::OK);
    assert_guided_without_assignment(&body, "experiment_inactive")?;
    ensure!(harness.assignment_count().await? == 0);
    let audits = harness.assignment_decision_audits().await?;
    ensure!(
        audits
            .iter()
            .any(|(outcome, reason)| outcome == "guided_without_assignment"
                && reason == "experiment_inactive"),
        "inactive experiment must audit guided without assignment"
    );
    assert_zero_exposures(&harness).await?;
    harness.cleanup().await
}

#[tokio::test]
async fn experiment_assignment_feature_disabled_active_experiment_delivers_no_onboarding()
-> Result<()> {
    let harness = ExperimentAssignmentHarness::start("t155_disabled").await?;
    harness.activate_experiment().await?;
    harness.disable_feature().await?;
    let identity = harness
        .provision("exp-assign-disabled", AdultEligibilityDecision::Confirmed)
        .await?;
    let capabilities = dual_variant_capabilities()?;
    let (status, body) = resolve_screen(&harness, &identity, 1, &capabilities).await?;
    ensure!(status == StatusCode::NOT_FOUND);
    ensure!(body["code"] == "resource_not_found");
    ensure!(body.get("experimentDelivery").is_none());
    ensure!(body.get("timingAnchor").is_none());
    ensure!(body.get("requiredSections").is_none());
    ensure!(harness.assignment_count().await? == 0);
    ensure!(harness.resolution_count().await? == 0);
    ensure!(harness.assignment_decision_audits().await?.is_empty());
    assert_zero_exposures(&harness).await?;
    harness.cleanup().await
}

#[tokio::test]
async fn experiment_assignment_stopped_experiment_delivers_guided_without_new_row() -> Result<()> {
    let harness = ExperimentAssignmentHarness::start("t155_stopped").await?;
    harness.activate_experiment().await?;
    let identity = harness
        .provision("exp-assign-stopped", AdultEligibilityDecision::Confirmed)
        .await?;
    let capabilities = dual_variant_capabilities()?;
    let (first_status, first) = resolve_screen(&harness, &identity, 1, &capabilities).await?;
    ensure!(first_status == StatusCode::OK);
    let (assignment_id, _) = assert_assigned_document_with_bound_anchor(&first)?;
    ensure!(harness.assignment_count().await? == 1);

    harness.stop_experiment().await?;
    let (second_status, second) = resolve_screen(&harness, &identity, 2, &capabilities).await?;
    ensure!(second_status == StatusCode::OK);
    assert_guided_without_assignment(&second, "experiment_inactive")?;
    ensure!(second.get("timingAnchor").is_none());
    ensure!(
        second["experimentDelivery"].get("assignmentId").is_none()
            || second["experimentDelivery"]["assignmentId"] != assignment_id
    );
    ensure!(
        harness.assignment_count().await? == 1,
        "stopped experiment must not create a new assignment"
    );
    let audits = harness.assignment_decision_audits().await?;
    ensure!(
        audits
            .iter()
            .any(|(outcome, reason)| outcome == "guided_without_assignment"
                && reason == "experiment_inactive")
    );
    assert_zero_exposures(&harness).await?;
    harness.cleanup().await
}

#[tokio::test]
async fn experiment_assignment_missing_configuration_fail_safes_to_guided_with_audit() -> Result<()>
{
    let harness = ExperimentAssignmentHarness::start("t155_missing").await?;
    harness.delete_experiment_row().await?;
    let identity = harness
        .provision("exp-assign-missing", AdultEligibilityDecision::Confirmed)
        .await?;
    let capabilities = load_contract_json(BASELINE_CAPABILITIES)?;
    let (status, body) = resolve_screen(&harness, &identity, 1, &capabilities).await?;
    ensure!(status == StatusCode::OK);
    assert_guided_without_assignment(&body, "experiment_inactive")?;
    ensure!(harness.assignment_count().await? == 0);
    let audits = harness.assignment_decision_audits().await?;
    ensure!(
        audits
            .iter()
            .any(|(outcome, reason)| outcome == "guided_without_assignment"
                && reason == "experiment_inactive"),
        "missing experiment configuration must audit guided fail-safe"
    );
    assert_zero_exposures(&harness).await?;
    harness.cleanup().await
}

#[tokio::test]
async fn experiment_assignment_malformed_configuration_fail_safes_to_guided_with_audit()
-> Result<()> {
    let harness = ExperimentAssignmentHarness::start("t155_malformed").await?;
    harness.malform_experiment_weights().await?;
    let identity = harness
        .provision("exp-assign-malformed", AdultEligibilityDecision::Confirmed)
        .await?;
    let capabilities = load_contract_json(BASELINE_CAPABILITIES)?;
    let (status, body) = resolve_screen(&harness, &identity, 1, &capabilities).await?;
    ensure!(status == StatusCode::OK);
    assert_guided_without_assignment(&body, "excluded_by_policy")?;
    ensure!(harness.assignment_count().await? == 0);
    let audits = harness.assignment_decision_audits().await?;
    ensure!(
        audits
            .iter()
            .any(|(outcome, reason)| outcome == "guided_without_assignment"
                && reason == "excluded_by_policy"),
        "malformed experiment configuration must audit guided fail-safe"
    );
    assert_zero_exposures(&harness).await?;
    harness.cleanup().await
}

#[tokio::test]
async fn experiment_assignment_document_receipt_creates_zero_counted_exposures() -> Result<()> {
    let harness = ExperimentAssignmentHarness::start("t155_receipt").await?;
    harness.activate_experiment().await?;
    let identity = harness
        .provision("exp-assign-receipt", AdultEligibilityDecision::Confirmed)
        .await?;
    let capabilities = dual_variant_capabilities()?;
    let mut sticky_assignment = None;
    let mut document_id = None;
    for index in 0..u32::try_from(ASSIGNED_RECEIPT_COUNT).expect("receipt count") {
        let (status, body) = resolve_screen(&harness, &identity, 1, &capabilities).await?;
        ensure!(
            status == StatusCode::OK,
            "assigned receipt {index} must succeed status={status} code={}",
            body["code"]
        );
        let (assignment_id, _) = assert_assigned_document_with_bound_anchor(&body)?;
        let received_document = body["screenDocumentId"]
            .as_str()
            .context("screenDocumentId")?
            .to_owned();
        match &sticky_assignment {
            None => sticky_assignment = Some(assignment_id),
            Some(expected) => ensure!(
                &assignment_id == expected,
                "repeated receipt must reuse the sticky assignment"
            ),
        }
        match &document_id {
            None => document_id = Some(received_document),
            Some(expected) => ensure!(
                &received_document == expected,
                "receiving or caching must return the same assigned document"
            ),
        }
    }
    ensure!(harness.assignment_count().await? == 1);
    assert_zero_exposures(&harness).await?;
    harness.cleanup().await
}

#[tokio::test]
async fn experiment_assignment_non_confirmed_adult_states_receive_guided() -> Result<()> {
    let harness = ExperimentAssignmentHarness::start("t155_adult").await?;
    harness.activate_experiment().await?;
    let capabilities = dual_variant_capabilities()?;
    let cases = [
        (
            AdultEligibilityDecision::Ineligible,
            "not_eligible",
            "exp-assign-ineligible",
        ),
        (
            AdultEligibilityDecision::Unknown,
            "eligibility_unknown",
            "exp-assign-unknown-adult",
        ),
        (
            AdultEligibilityDecision::Unavailable,
            "eligibility_unavailable",
            "exp-assign-unavailable-adult",
        ),
    ];
    for (index, (adult, reason, subject)) in cases.into_iter().enumerate() {
        let identity = harness.provision(subject, adult).await?;
        let (status, body) = resolve_screen(
            &harness,
            &identity,
            u32::try_from(index + 1).expect("case index"),
            &capabilities,
        )
        .await?;
        ensure!(status == StatusCode::OK, "{subject} must receive guided");
        assert_guided_without_assignment(&body, reason)?;
    }
    ensure!(harness.assignment_count().await? == 0);
    let audits = harness.assignment_decision_audits().await?;
    for expected_reason in [
        "not_eligible",
        "eligibility_unknown",
        "eligibility_unavailable",
    ] {
        ensure!(
            audits
                .iter()
                .any(|(outcome, reason)| outcome == "guided_without_assignment"
                    && reason == expected_reason),
            "missing guided-fallback audit for {expected_reason}"
        );
    }
    assert_zero_exposures(&harness).await?;
    harness.cleanup().await
}
