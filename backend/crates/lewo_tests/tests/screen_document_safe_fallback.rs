//! T144 ScreenDocument safe-fallback and forbidden-action regressions.
//!
//! Proves FM-SCR-003: forbidden actions and values never parse into the closed
//! allowlist, never assemble into an issued document, and never authorize a
//! profile mutation. Proves FR-SCR-009 / quickstart §6: when a required section
//! has no independently supportable fallback, HTTP 406 returns the
//! server-issued document, session, and correlation identifiers and authorizes
//! no mutation.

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
use http_body_util::BodyExt;
use identity_access::application::ports::{
    AdultEligibilityDecision, ExternalIdentity, PolicyLifecycle, ProductAccessDecision,
    ProvisionPolicyPrincipalCommand, RequiredConsentDecision,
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
use onboarding::application::RejectingTimingAnchorIssuer;
use onboarding::application::{NegotiateScreenDocumentError, OnboardingCompatibilityFailure};
use onboarding::domain::screen_document::{
    ActionEmphasis, CatalogSnapshotId, CatalogSnapshotRef, CorrelationId, ExperimentDelivery,
    GuidedWithoutAssignmentReason, LanguageTag, LocalizedCopy, OnboardingSessionId, OperationId,
    RequiredScreenSection, RoleExplanationComponent, SchemaVersion, ScreenAction, ScreenActionType,
    ScreenAllowlists, ScreenComponentType, ScreenDocument, ScreenDocumentAssembly,
    ScreenDocumentAssemblyError, ScreenDocumentId, ScreenVariant, SemanticId, TextDirection,
    TextNoticeFallbackComponent,
};
use onboarding::interface::onboarding_runtime::OnboardingRuntime;
use serde::Deserialize;
use serde_json::{Value, json};
use shared_kernel::{AccountBindingId, ServerClock, ServerInstant};
use sqlx::PgPool;
use test_support::{
    FixedClock, FixtureLoader, IsolatedDatabase, PostgresTestEnv, contract_fixtures_root,
    lewo_test_fixtures_root, runtime_settings_fixture,
};
use tower::ServiceExt;
use url::Url;

const NOW_MICROS: i64 = 1_800_000_000_000_000;
const HORIZON: Duration = Duration::from_secs(180 * 24 * 60 * 60);
const ISSUER: &str = "https://securetoken.google.com/lewo-screen-document-safe-fallback";
const SCREEN_CACHE_LIFETIME_MICROS: i64 = 24 * 60 * 60 * 1_000_000;
const OPERATION_LIFETIME_MICROS: i64 = 7 * SCREEN_CACHE_LIFETIME_MICROS;
const FAMILY_DIR: &str = "profile/role-invariants";
const MUTATION_NATIVE: &str = "1d58cb8a-8e79-4a42-9e51-8ce19019b980";
const MUTATION_LEARNING: &str = "5e3a8df3-4fc2-46b8-ae5d-2d4c91a66e70";
const MUTATION_TARGET: &str = "0b9e6ad5-6d4a-4f31-8c27-0e8c71a93d11";
const BASELINE_CAPABILITIES: &str = "v1/capabilities/baseline-v1.json";
const COMPACT_CAPABLE: &str = "v1/capabilities/compact-capable-v1.json";
const CLOSED_ACTIONS: &[&str] = &[
    "advance",
    "go_back",
    "confirm_role",
    "submit_language_profile",
    "exit_onboarding",
];
const FORBIDDEN_ACTION_VALUES: &[&str] = &[
    "javascript:",
    "open_url",
    "navigate",
    "eval",
    "<script",
    "onclick=",
    "android.widget",
    "uiviewcontroller",
    "http://example.invalid",
    "https://example.invalid",
];
const FORBIDDEN_MARKERS: &[&str] = &[
    "javascript:",
    "<script",
    "android.widget",
    "uiviewcontroller",
    "onclick=",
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
        RequestCorrelationId::new(format!("44444444-4444-4444-b444-{n:012x}"))
            .expect("sequential request correlation")
    }
}

struct GuidedScreenHarness {
    _environment: PostgresTestEnv,
    database: IsolatedDatabase,
    identity_pool: PgPool,
    profile_pool: PgPool,
    onboarding_pool: PgPool,
    identity_clock: Arc<FixedClock>,
    router: Router,
}

impl GuidedScreenHarness {
    async fn start(prefix: &str) -> Result<Self> {
        let environment = PostgresTestEnv::start().await?;
        let database = environment.create_isolated_database(prefix).await?;
        run_reviewed_migrations(&MigrationConnection::new(database.database_url()))
            .await
            .context("run reviewed migrations")?;
        let admin = database.connect_pool().await?;
        let logins = create_capability_logins(&admin, database.name()).await?;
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
        let catalogue = CatalogueRuntime::new(profile_pool.clone());
        let resolve_onboarding_screen = ResolveOnboardingScreen::new(
            onboarding.feature_configuration(),
            onboarding.experiment_configuration(),
            onboarding.create_or_resume_screen_resolution(),
            onboarding.finalize_screen_resolution(),
            onboarding.record_compatibility_failure(),
            onboarding.assign_experiment(),
            std::sync::Arc::new(RejectingTimingAnchorIssuer),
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
        admin.close().await;
        assert_search_path(&identity_pool, "identity_access").await?;
        assert_search_path(&profile_pool, "language_profile").await?;
        assert_search_path(&onboarding_pool, "onboarding").await?;
        Ok(Self {
            _environment: environment,
            database,
            identity_pool,
            profile_pool,
            onboarding_pool,
            identity_clock,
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
                adult_eligibility: AdultEligibilityDecision::Unknown,
                adult_evidence: None,
                policy_version: format!("synthetic-policy-{subject}"),
                decided_at: ServerInstant::from_unix_micros(NOW_MICROS - 1_000_000),
                valid_until: ServerInstant::from_unix_micros(NOW_MICROS + 1_000_000_000),
            })
            .await?;
        Ok(identity)
    }

    async fn cleanup(self) -> Result<()> {
        self.identity_pool.close().await;
        self.profile_pool.close().await;
        self.onboarding_pool.close().await;
        self.database.cleanup().await
    }
}

struct CapabilityLogins {
    identity_login: String,
    identity_pw: String,
    profile_login: String,
    profile_pw: String,
    onboarding_login: String,
    onboarding_pw: String,
}

async fn create_capability_logins(admin: &PgPool, db_name: &str) -> Result<CapabilityLogins> {
    let identity_login = "t144_identity_access".to_owned();
    let profile_login = "t144_language_profile".to_owned();
    let onboarding_login = "t144_onboarding".to_owned();
    let password = "synthetic_t144_password";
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
    Ok(CapabilityLogins {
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

fn uuid_v4(discriminator: u8, kind: u8) -> [u8; 16] {
    let mut bytes = [discriminator; 16];
    bytes[1] = kind;
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    bytes
}

fn uuid_bytes(seed: u8) -> [u8; 16] {
    let mut bytes = [seed; 16];
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    bytes
}

fn uuid_text(bytes: &[u8; 16]) -> String {
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-\
         {:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0],
        bytes[1],
        bytes[2],
        bytes[3],
        bytes[4],
        bytes[5],
        bytes[6],
        bytes[7],
        bytes[8],
        bytes[9],
        bytes[10],
        bytes[11],
        bytes[12],
        bytes[13],
        bytes[14],
        bytes[15],
    )
}

fn resolve_body(operation_seed: u8, capabilities: Value) -> Value {
    json!({
        "operationId": uuid_text(&uuid_v4(operation_seed, 0x0a)),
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
    harness: &GuidedScreenHarness,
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
    harness: &GuidedScreenHarness,
    identity: &ExternalIdentity,
    operation_seed: u8,
    capabilities: Value,
) -> Result<(StatusCode, Value)> {
    post_json(
        harness,
        identity,
        "/api/v1/onboarding/screen-documents:resolve",
        resolve_body(operation_seed, capabilities),
    )
    .await
}

fn collect_string_fields(value: &Value, key: &str, out: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            if let Some(Value::String(field)) = map.get(key) {
                out.push(field.clone());
            }
            for nested in map.values() {
                collect_string_fields(nested, key, out);
            }
        }
        Value::Array(items) => {
            for nested in items {
                collect_string_fields(nested, key, out);
            }
        }
        _ => {}
    }
}

fn require_uuid_v4(value: &Value, field: &str) -> Result<String> {
    let raw = value
        .get(field)
        .and_then(Value::as_str)
        .with_context(|| format!("missing {field}"))?;
    ensure!(
        raw.len() == 36 && raw.as_bytes()[14] == b'4',
        "{field} must be a UUID v4 text, got {raw}"
    );
    let variant = raw.as_bytes()[19];
    ensure!(
        matches!(variant, b'8' | b'9' | b'a' | b'b' | b'A' | b'B'),
        "{field} must use RFC 4122 variant, got {raw}"
    );
    Ok(raw.to_owned())
}

fn assert_no_forbidden_content(body: &Value) -> Result<()> {
    let serialized = body.to_string().to_ascii_lowercase();
    for marker in FORBIDDEN_MARKERS {
        ensure!(
            !serialized.contains(marker),
            "payload must not contain forbidden marker {marker}"
        );
    }
    Ok(())
}

fn assert_only_closed_actions(body: &Value) -> Result<()> {
    let mut actions = Vec::new();
    collect_string_fields(body, "actionType", &mut actions);
    let allowed: BTreeSet<&str> = CLOSED_ACTIONS.iter().copied().collect();
    for action in &actions {
        ensure!(
            allowed.contains(action.as_str()),
            "actionType {action} is not a closed declarative action"
        );
    }
    Ok(())
}

fn assert_no_mutation_authorization(body: &Value) -> Result<()> {
    ensure!(body.get("accountBindingId").is_none());
    ensure!(body.get("operationId").is_none());
    ensure!(body.get("operationExpiresAt").is_none());
    ensure!(body.get("requiredSections").is_none());
    let serialized = body.to_string().to_ascii_lowercase();
    ensure!(!serialized.contains("accountbindingid"));
    ensure!(!serialized.contains("productuserid"));
    ensure!(!serialized.contains("operationexpiresat"));
    Ok(())
}

fn assert_compatibility_unavailable_ids(body: &Value) -> Result<(String, String, String)> {
    ensure!(body["code"] == "screen_compatibility_unavailable");
    ensure!(body["messageId"] == "error.screen_compatibility_unavailable");
    ensure!(body["context"]["retryable"] == false);
    let document_id = require_uuid_v4(body, "screenDocumentId")?;
    let session_id = require_uuid_v4(body, "onboardingSessionId")?;
    let correlation_id = require_uuid_v4(body, "correlationId")?;
    ensure!(
        document_id != session_id && document_id != correlation_id && session_id != correlation_id,
        "406 must return three distinct server identifiers"
    );
    assert_no_mutation_authorization(body)?;
    assert_no_forbidden_content(body)?;
    let mut actions = Vec::new();
    collect_string_fields(body, "actionType", &mut actions);
    ensure!(
        actions.is_empty(),
        "406 must not return executable actionType values: {actions:?}"
    );
    Ok((document_id, session_id, correlation_id))
}

async fn count_profile_heads(pool: &PgPool) -> Result<i64> {
    sqlx::query_scalar("SELECT COUNT(*)::bigint FROM language_profiles")
        .fetch_one(pool)
        .await
        .context("count language_profiles")
}

async fn count_profile_operations(pool: &PgPool) -> Result<i64> {
    sqlx::query_scalar("SELECT COUNT(*)::bigint FROM profile_operations")
        .fetch_one(pool)
        .await
        .context("count profile_operations")
}

async fn load_resolution(
    pool: &PgPool,
    document_id: &str,
) -> Result<(String, Option<String>, String)> {
    let row: (String, Option<String>, String) = sqlx::query_as(
        "SELECT resolution_state, account_binding_id::text, failure_reason
           FROM screen_document_resolutions
          WHERE document_id = $1::uuid",
    )
    .bind(document_id)
    .fetch_one(pool)
    .await
    .with_context(|| format!("load resolution {document_id}"))?;
    Ok(row)
}

fn copy(message_id: &str, fallback: &str) -> LocalizedCopy {
    LocalizedCopy::new(message_id, fallback).expect("copy")
}

fn action(id: &str, action_type: ScreenActionType) -> ScreenAction {
    ScreenAction::new(
        SemanticId::new(id).expect("action id"),
        action_type,
        copy("action.label", "Continue"),
        ActionEmphasis::Primary,
    )
}

fn role_section() -> RequiredScreenSection {
    RequiredScreenSection::RoleExplanation {
        section_id: SemanticId::new("role_explanation").expect("section"),
        primary: RoleExplanationComponent::new(
            SemanticId::new("role_primary").expect("primary"),
            copy("role.heading", "Roles"),
            copy("role.body", "Choose roles."),
            action("advance_role", ScreenActionType::Advance),
        )
        .expect("primary"),
        fallback: TextNoticeFallbackComponent::new(
            SemanticId::new("role_fallback").expect("fallback"),
            copy("role.fallback.heading", "Continue"),
            copy("role.fallback.body", "Continue in text."),
            action("advance_fallback", ScreenActionType::Advance),
        )
        .expect("fallback"),
    }
}

fn allowlists_with_actions(actions: Vec<ScreenActionType>) -> ScreenAllowlists {
    ScreenAllowlists::try_new(
        1,
        vec![
            ScreenComponentType::RoleExplanation,
            ScreenComponentType::TextNoticeFallback,
        ],
        vec![ScreenVariant::Default, ScreenVariant::Guided],
        actions,
    )
    .expect("allowlists")
}

fn binding() -> AccountBindingId {
    AccountBindingId::try_from_persisted_uuid_bytes(uuid_bytes(0xaa)).expect("v4 binding")
}

fn assembly(allowlists: ScreenAllowlists) -> ScreenDocumentAssembly {
    let issued = ServerInstant::from_unix_micros(1_000_000);
    ScreenDocumentAssembly {
        document_version: 1,
        schema_version: SchemaVersion::new("1").expect("schema"),
        screen_document_id: ScreenDocumentId::from_bytes(uuid_bytes(0x04)),
        operation_id: OperationId::from_bytes(uuid_bytes(0x03)),
        onboarding_session_id: OnboardingSessionId::from_bytes(uuid_bytes(0x05)),
        correlation_id: CorrelationId::from_bytes(uuid_bytes(0x01)),
        account_binding_id: binding(),
        issued_at: issued,
        expires_at: ServerInstant::from_unix_micros(
            issued.as_unix_micros() + SCREEN_CACHE_LIFETIME_MICROS,
        ),
        operation_expires_at: ServerInstant::from_unix_micros(
            issued.as_unix_micros() + OPERATION_LIFETIME_MICROS,
        ),
        cache_until: ServerInstant::from_unix_micros(
            issued.as_unix_micros() + SCREEN_CACHE_LIFETIME_MICROS / 2,
        ),
        locale: LanguageTag::new("en").expect("locale"),
        direction: TextDirection::Ltr,
        allowlists,
        catalog: CatalogSnapshotRef::new(
            CatalogSnapshotId::new("00000000-0000-4000-8000-000000000010").expect("snapshot"),
            1,
        )
        .expect("catalog"),
        current_profile: None,
        experiment_delivery: ExperimentDelivery::GuidedWithoutAssignment {
            reason: GuidedWithoutAssignmentReason::ExperimentInactive,
        },
        required_sections: vec![role_section()],
    }
}

#[test]
fn screen_document_forbidden_actions_never_parse_or_assemble() -> Result<()> {
    for allowed in CLOSED_ACTIONS {
        ensure!(
            ScreenActionType::parse(allowed).is_some(),
            "closed action {allowed} must parse"
        );
    }
    for forbidden in FORBIDDEN_ACTION_VALUES {
        ensure!(
            ScreenActionType::parse(forbidden).is_none(),
            "forbidden action {forbidden} must never parse into a declarative action"
        );
    }

    let unexpected = RoleExplanationComponent::new(
        SemanticId::new("role_primary").expect("primary"),
        copy("role.heading", "Roles"),
        copy("role.body", "Choose roles."),
        action("submit", ScreenActionType::SubmitLanguageProfile),
    )
    .expect_err("unexpected action must not construct");
    ensure!(unexpected == ScreenDocumentAssemblyError::UnexpectedActionType);

    let error = ScreenDocument::assemble(assembly(allowlists_with_actions(vec![
        ScreenActionType::GoBack,
    ])))
    .expect_err("action absent from allowlists must not assemble");
    ensure!(error == ScreenDocumentAssemblyError::ActionNotAllowlisted);

    ScreenDocument::assemble(assembly(allowlists_with_actions(vec![
        ScreenActionType::Advance,
    ])))
    .context("allowlisted advance must assemble")?;

    ensure!(
        NegotiateScreenDocumentError::ForbiddenActionOrValue.compatibility_failure()
            == OnboardingCompatibilityFailure::ForbiddenActionOrValue
    );
    ensure!(OnboardingCompatibilityFailure::ForbiddenActionOrValue.as_str() == "forbidden_action");
    ensure!(
        NegotiateScreenDocumentError::RequiredSectionUnsupported.compatibility_failure()
            == OnboardingCompatibilityFailure::RequiredSectionUnsupported
    );
    Ok(())
}

#[tokio::test]
async fn screen_document_safe_fallback_406_returns_ids_without_mutation_authorization() -> Result<()>
{
    let harness = GuidedScreenHarness::start("scr_safe_fallback").await?;
    let incompatible = harness.provision("safe-fallback-incompatible").await?;
    let compact = load_contract_json(COMPACT_CAPABLE)?;
    let (status, body) = resolve_screen(&harness, &incompatible, 0x11, compact).await?;
    ensure!(
        status == StatusCode::NOT_ACCEPTABLE,
        "compact-capable client must receive 406, got {status}: {body}"
    );
    let (document_id, session_id, correlation_id) = assert_compatibility_unavailable_ids(&body)?;

    let (state, stored_binding, failure_reason) =
        load_resolution(&harness.onboarding_pool, &document_id).await?;
    ensure!(state == "compatibility_unavailable");
    ensure!(
        stored_binding.is_none(),
        "compatibility_unavailable must keep a null account_binding_id"
    );
    ensure!(
        failure_reason == "required_section_unsupported",
        "unsupported required section without independent fallback must record required_section_unsupported, got {failure_reason}"
    );
    ensure!(count_profile_heads(&harness.profile_pool).await? == 0);
    ensure!(count_profile_operations(&harness.profile_pool).await? == 0);

    let mutation = json!({
        "operationId": uuid_text(&uuid_v4(0x11, 0x0a)),
        "screenDocumentId": document_id,
        "onboardingSessionId": session_id,
        "correlationId": correlation_id,
        "nativeLanguageOptionId": MUTATION_NATIVE,
        "learningLanguageOptionId": MUTATION_LEARNING,
        "targetLanguageOptionIds": [MUTATION_TARGET],
    });
    let (status, saved) = post_json(
        &harness,
        &incompatible,
        "/api/v1/language-profile/mutations",
        mutation,
    )
    .await?;
    ensure!(
        status != StatusCode::OK,
        "406 must not authorize a later mutation, got {status}: {saved}"
    );
    ensure!(saved["code"] == "resource_not_found");
    ensure!(saved.get("kind").and_then(Value::as_str) != Some("accepted"));
    ensure!(count_profile_heads(&harness.profile_pool).await? == 0);
    ensure!(count_profile_operations(&harness.profile_pool).await? == 0);

    let mut future = load_contract_json(BASELINE_CAPABILITIES)?;
    future["documentSchemaVersions"] = json!(["2"]);
    let (status, body) = resolve_screen(&harness, &incompatible, 0x12, future).await?;
    ensure!(
        status == StatusCode::NOT_ACCEPTABLE,
        "future-only schema must receive 406, got {status}: {body}"
    );
    let (future_document_id, _, _) = assert_compatibility_unavailable_ids(&body)?;
    let (state, stored_binding, failure_reason) =
        load_resolution(&harness.onboarding_pool, &future_document_id).await?;
    ensure!(state == "compatibility_unavailable");
    ensure!(stored_binding.is_none());
    ensure!(failure_reason == "capability_mismatch");

    let mut forbidden_capabilities = load_contract_json(BASELINE_CAPABILITIES)?;
    forbidden_capabilities["supportedActions"] = json!(["javascript:", "open_url"]);
    let (status, body) =
        resolve_screen(&harness, &incompatible, 0x13, forbidden_capabilities).await?;
    ensure!(
        status == StatusCode::NOT_FOUND,
        "forbidden client actions must fail closed before issue, got {status}: {body}"
    );
    ensure!(body["code"] == "resource_not_found");
    assert_no_mutation_authorization(&body)?;
    assert_no_forbidden_content(&body)?;
    ensure!(count_profile_heads(&harness.profile_pool).await? == 0);
    ensure!(count_profile_operations(&harness.profile_pool).await? == 0);

    let compatible = harness.provision("safe-fallback-compatible").await?;
    let baseline = load_contract_json(BASELINE_CAPABILITIES)?;
    let (status, issued) = resolve_screen(&harness, &compatible, 0x21, baseline).await?;
    ensure!(
        status == StatusCode::OK,
        "baseline capabilities must issue a document, got {status}: {issued}"
    );
    assert_no_forbidden_content(&issued)?;
    assert_only_closed_actions(&issued)?;
    ensure!(
        issued
            .get("accountBindingId")
            .and_then(Value::as_str)
            .is_some()
    );
    ensure!(issued.get("operationId").and_then(Value::as_str).is_some());
    ensure!(
        issued
            .get("operationExpiresAt")
            .and_then(Value::as_str)
            .is_some(),
        "issued documents authorize mutation; 406 responses must not"
    );

    harness.cleanup().await?;
    Ok(())
}
