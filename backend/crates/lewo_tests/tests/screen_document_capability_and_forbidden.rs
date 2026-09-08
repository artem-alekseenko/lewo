//! T143 guided ScreenDocument capability, fallback, and AccountBindingId regressions.
//!
//! Hits `POST /api/v1/onboarding/screen-documents:resolve` for older/current/newer/future
//! matrices and independently supportable fallbacks (AC-US3-001, RISK-006, quickstart §6).
//! Domain/application assembly rejects the application-negative mismatch fixture,
//! accepts the matching positive fixture and documents without `currentProfile`, never
//! serializes two different bindings, and never discloses both values on failure
//! (ADR-0007, TS-ScreenDocument-accountBindingId-currentProfile-match).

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
use onboarding::domain::screen_document::{
    ActionEmphasis, CatalogSnapshotId, CatalogSnapshotRef, CurrentProfileBinding,
    ExperimentDelivery, GuidedWithoutAssignmentReason, LocalizedCopy, RequiredScreenSection,
    RoleExplanationComponent, SchemaVersion, ScreenAction, ScreenActionType, ScreenAllowlists,
    ScreenComponentType, ScreenDocument, ScreenDocumentAssembly, ScreenDocumentAssemblyError,
    ScreenDocumentId, ScreenVariant, SemanticId, TextDirection, TextNoticeFallbackComponent,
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
const ISSUER: &str = "https://securetoken.google.com/lewo-screen-document-capability";
const SCREEN_CACHE_LIFETIME_MICROS: i64 = 24 * 60 * 60 * 1_000_000;
const OPERATION_LIFETIME_MICROS: i64 = 7 * SCREEN_CACHE_LIFETIME_MICROS;
const FAMILY_DIR: &str = "profile/role-invariants";
const MUTATION_NATIVE: &str = "1d58cb8a-8e79-4a42-9e51-8ce19019b980";
const MUTATION_LEARNING: &str = "5e3a8df3-4fc2-46b8-ae5d-2d4c91a66e70";
const MUTATION_TARGET: &str = "0b9e6ad5-6d4a-4f31-8c27-0e8c71a93d11";
const MISMATCH_FIXTURE: &str =
    "v1/screen-document/application-negative/account-binding-current-profile-mismatch.json";
const MATCHING_FIXTURE: &str = "v1/screen-document/guided-without-assignment-no-timing-anchor.json";
const WITHOUT_PROFILE_FIXTURE: &str = "v1/screen-document/compact-with-guided-fallback.json";
const BASELINE_CAPABILITIES: &str = "v1/capabilities/baseline-v1.json";
const LEARNING_FALLBACK_CAPABILITIES: &str = "v1/capabilities/learning-fallback-only-v1.json";
const COMPATIBLE_CAPABILITY_FIXTURES: &[&str] = &[
    "v1/capabilities/baseline-v1.json",
    "v1/capabilities/android-baseline-v1.json",
    "v1/capabilities/ios-baseline-v1.json",
    "v1/capabilities/learning-fallback-only-v1.json",
    "v1/capabilities/downgrade-compact-to-guided-fallback.json",
];
const INCOMPATIBLE_CAPABILITY_FIXTURES: &[&str] = &["v1/capabilities/compact-capable-v1.json"];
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
        RequestCorrelationId::new(format!("43434343-4343-4343-b343-{n:012x}"))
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
    // Each harness owns an isolated PostgreSQL container, so fixed LOGIN names match T111
    // and avoid truncated-suffix collisions. Privileges come from IN ROLE membership;
    // SchemaScopedPoolSet still sets search_path on connect (ALTER ROLE SET is not inherited).
    let identity_login = "t143_identity_access".to_owned();
    let profile_login = "t143_language_profile".to_owned();
    let onboarding_login = "t143_onboarding".to_owned();
    let password = "synthetic_t143_password";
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

fn account_binding_ids(value: &Value) -> BTreeSet<String> {
    let mut ids = Vec::new();
    collect_string_fields(value, "accountBindingId", &mut ids);
    ids.into_iter().collect()
}

fn assert_single_or_absent_binding(body: &Value) -> Result<()> {
    let ids = account_binding_ids(body);
    ensure!(
        ids.len() <= 1,
        "serialized payload must not contain two different accountBindingId values: {ids:?}"
    );
    Ok(())
}

fn assert_no_forbidden_content(body: &Value) -> Result<()> {
    let serialized = body.to_string().to_ascii_lowercase();
    for marker in FORBIDDEN_MARKERS {
        ensure!(
            !serialized.contains(marker),
            "issued document must not contain forbidden marker {marker}"
        );
    }
    Ok(())
}

fn json_string_set<'a>(value: &'a Value, key: &str) -> Result<BTreeSet<&'a str>> {
    Ok(value
        .get(key)
        .and_then(Value::as_array)
        .with_context(|| format!("capabilities.{key}"))?
        .iter()
        .filter_map(Value::as_str)
        .collect())
}

struct ClientSupport<'a> {
    components: BTreeSet<&'a str>,
    variants: BTreeSet<&'a str>,
    actions: BTreeSet<&'a str>,
}

fn client_support(capabilities: &Value) -> Result<ClientSupport<'_>> {
    Ok(ClientSupport {
        components: json_string_set(capabilities, "supportedComponents")?,
        variants: json_string_set(capabilities, "supportedVariants")?,
        actions: json_string_set(capabilities, "supportedActions")?,
    })
}

fn own_action_types(component: &Value) -> Vec<String> {
    let mut actions = Vec::new();
    let Some(object) = component.as_object() else {
        return actions;
    };
    for (key, nested) in object {
        if key == "actionType" {
            if let Some(action) = nested.as_str() {
                actions.push(action.to_owned());
            }
            continue;
        }
        if key.ends_with("Action") || key.ends_with("Actions") {
            collect_string_fields(nested, "actionType", &mut actions);
        }
    }
    actions
}

fn collect_component_objects<'a>(value: &'a Value, out: &mut Vec<&'a Value>) {
    match value {
        Value::Object(map) => {
            if map.contains_key("componentType") && map.contains_key("variant") {
                out.push(value);
            }
            for nested in map.values() {
                collect_component_objects(nested, out);
            }
        }
        Value::Array(items) => {
            for nested in items {
                collect_component_objects(nested, out);
            }
        }
        _ => {}
    }
}

fn component_supported_by_client(
    component: &Value,
    support: &ClientSupport<'_>,
    context: &str,
) -> Result<bool> {
    let component_type = component["componentType"]
        .as_str()
        .with_context(|| format!("{context} componentType"))?;
    let variant = component["variant"]
        .as_str()
        .with_context(|| format!("{context} variant"))?;
    let actions = own_action_types(component);
    let component_ok = support.components.contains(component_type);
    let variant_ok = support.variants.contains(variant);
    let actions_ok = actions
        .iter()
        .all(|action| support.actions.contains(action.as_str()));
    Ok(component_ok && variant_ok && actions_ok)
}

fn subtree_supported_by_client(
    root: &Value,
    support: &ClientSupport<'_>,
    context: &str,
) -> Result<bool> {
    let mut components = Vec::new();
    collect_component_objects(root, &mut components);
    ensure!(
        !components.is_empty(),
        "{context} must emit at least one componentType/variant"
    );
    let mut supported = true;
    for (index, component) in components.iter().enumerate() {
        if !component_supported_by_client(component, support, &format!("{context}[{index}]"))? {
            supported = false;
        }
    }
    Ok(supported)
}

fn assert_allowlisted_semantics(body: &Value) -> Result<()> {
    let allowlists = body
        .get("allowlists")
        .context("issued document allowlists")?;
    let allowed_components: BTreeSet<&str> = allowlists["components"]
        .as_array()
        .context("allowlists.components")?
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let allowed_actions: BTreeSet<&str> = allowlists["actions"]
        .as_array()
        .context("allowlists.actions")?
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let allowed_variants: BTreeSet<&str> = allowlists["variants"]
        .as_array()
        .context("allowlists.variants")?
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let mut component_types = Vec::new();
    let mut action_types = Vec::new();
    let mut variants = Vec::new();
    collect_string_fields(body, "componentType", &mut component_types);
    collect_string_fields(body, "actionType", &mut action_types);
    collect_string_fields(body, "variant", &mut variants);
    for component in &component_types {
        ensure!(
            allowed_components.contains(component.as_str()),
            "componentType {component} is absent from document allowlists"
        );
    }
    for action in &action_types {
        ensure!(
            allowed_actions.contains(action.as_str()),
            "actionType {action} is absent from document allowlists"
        );
    }
    for variant in &variants {
        if variant == "guided_without_assignment" {
            continue;
        }
        ensure!(
            allowed_variants.contains(variant.as_str())
                || variant == "guided"
                || variant == "default"
                || variant == "compact",
            "variant {variant} is absent from document allowlists"
        );
    }
    Ok(())
}

fn assert_emitted_against_client_capabilities(body: &Value, capabilities: &Value) -> Result<()> {
    let support = client_support(capabilities)?;
    let sections = body["requiredSections"]
        .as_array()
        .context("requiredSections")?;
    for section in sections {
        let section_type = section["sectionType"]
            .as_str()
            .context("requiredSections[].sectionType")?;
        let primary = section.get("primary").context("section primary")?;
        let fallback = section.get("fallback").context("section fallback")?;
        let primary_type = primary["componentType"]
            .as_str()
            .context("primary.componentType")?;
        let primary_variant = primary["variant"].as_str().context("primary.variant")?;
        let fallback_type = fallback["componentType"]
            .as_str()
            .context("fallback.componentType")?;
        let fallback_variant = fallback["variant"].as_str().context("fallback.variant")?;
        ensure!(
            (primary_type, primary_variant) != (fallback_type, fallback_variant),
            "{section_type} fallback must use a distinct component/variant from primary"
        );
        let primary_supported =
            subtree_supported_by_client(primary, &support, &format!("{section_type}.primary"))?;
        let fallback_supported =
            subtree_supported_by_client(fallback, &support, &format!("{section_type}.fallback"))?;
        ensure!(
            fallback_supported,
            "{section_type} fallback {fallback_type}/{fallback_variant} must be independently supportable by the client fixture (components={:?} variants={:?} actions={:?})",
            support.components,
            support.variants,
            support.actions
        );
        if !primary_supported {
            ensure!(
                fallback_supported,
                "{section_type} primary {primary_type}/{primary_variant} is unsupported; independent fallback must be selected from the client fixture"
            );
        }
        if section_type == "learning_language_selection" {
            ensure!(primary_type == "language_role_selector");
            ensure!(primary_variant == "guided");
            ensure!(fallback_type == "learning_language_selector_fallback");
            ensure!(fallback_variant == "default");
            if !support.components.contains("language_role_selector") {
                ensure!(
                    !primary_supported,
                    "learning primary must be unsupported when language_role_selector is absent from the client fixture"
                );
            }
        }
    }
    Ok(())
}

fn assert_issued_compatible_document(body: &Value, capabilities: &Value) -> Result<()> {
    ensure!(body["contractMajor"] == 1);
    ensure!(body["schemaVersion"] == "1");
    ensure!(body.get("productUserId").is_none());
    ensure!(!body.to_string().contains("productUserId"));
    assert_single_or_absent_binding(body)?;
    assert_no_forbidden_content(body)?;
    assert_allowlisted_semantics(body)?;
    assert_emitted_against_client_capabilities(body, capabilities)?;
    let sections = body["requiredSections"]
        .as_array()
        .context("requiredSections")?;
    ensure!(!sections.is_empty(), "compatible document needs sections");
    Ok(())
}

fn assert_compatibility_unavailable(body: &Value) -> Result<()> {
    ensure!(body["code"] == "screen_compatibility_unavailable");
    ensure!(body["correlationId"].as_str().is_some());
    ensure!(body["screenDocumentId"].as_str().is_some());
    ensure!(body["onboardingSessionId"].as_str().is_some());
    ensure!(body.get("accountBindingId").is_none());
    ensure!(account_binding_ids(body).is_empty());
    let serialized = body.to_string().to_ascii_lowercase();
    ensure!(!serialized.contains("accountbindingid"));
    ensure!(!serialized.contains("productuserid"));
    Ok(())
}

fn learning_fallback_tuple(body: &Value) -> Result<(&str, &str)> {
    let sections = body["requiredSections"]
        .as_array()
        .context("requiredSections")?;
    let learning = sections
        .iter()
        .find(|section| section["sectionType"] == "learning_language_selection")
        .context("learning_language_selection section")?;
    Ok((
        learning["fallback"]["componentType"]
            .as_str()
            .context("learning fallback componentType")?,
        learning["fallback"]["variant"]
            .as_str()
            .context("learning fallback variant")?,
    ))
}

fn older_capability_matrix(baseline: &Value) -> Result<Value> {
    let mut older = baseline.clone();
    older["applicationVersion"] = json!("0.0.0-older");
    older["documentSchemaVersions"] = json!(["1"]);
    older["supportedComponents"] = json!([
        "text_notice_fallback",
        "native_language_selector_fallback",
        "learning_language_selector_fallback",
        "target_language_selector_fallback",
        "guided_language_profile_selection_fallback",
        "profile_summary_fallback",
        "submission_fallback"
    ]);
    Ok(older)
}

fn current_capability_matrix(baseline: &Value) -> Value {
    baseline.clone()
}

fn newer_capability_matrix(baseline: &Value) -> Result<Value> {
    let mut newer = baseline.clone();
    newer["applicationVersion"] = json!("0.1.0-newer");
    newer["documentSchemaVersions"] = json!(["1", "2"]);
    let mut components: Vec<Value> = newer["supportedComponents"]
        .as_array()
        .context("baseline supportedComponents")?
        .clone();
    if !components
        .iter()
        .any(|component| component == "language_role_selector")
    {
        components.insert(1, json!("language_role_selector"));
    }
    newer["supportedComponents"] = Value::Array(components);
    Ok(newer)
}

fn future_capability_matrix(baseline: &Value) -> Value {
    let mut future = baseline.clone();
    future["applicationVersion"] = json!("2.0.0-future");
    future["documentSchemaVersions"] = json!(["2"]);
    future
}

fn section_primary_supported(
    body: &Value,
    section_type: &str,
    capabilities: &Value,
) -> Result<bool> {
    let support = client_support(capabilities)?;
    let sections = body["requiredSections"]
        .as_array()
        .context("requiredSections")?;
    let section = sections
        .iter()
        .find(|candidate| candidate["sectionType"] == section_type)
        .with_context(|| format!("missing section {section_type}"))?;
    subtree_supported_by_client(
        section.get("primary").context("primary")?,
        &support,
        &format!("{section_type}.primary"),
    )
}

fn fixture_binding(document: &Value, pointer: &str) -> Result<AccountBindingId> {
    let raw = document
        .pointer(pointer)
        .and_then(Value::as_str)
        .with_context(|| format!("missing binding at {pointer}"))?;
    AccountBindingId::try_from_canonical_uuid_text(raw)
        .map_err(|error| anyhow::anyhow!("parse binding at {pointer}: {error:?}"))
}

fn uuid_bytes(seed: u8) -> [u8; 16] {
    let mut bytes = [seed; 16];
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    bytes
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

fn allowlists() -> ScreenAllowlists {
    ScreenAllowlists::try_new(
        1,
        vec![
            ScreenComponentType::RoleExplanation,
            ScreenComponentType::TextNoticeFallback,
        ],
        vec![ScreenVariant::Default, ScreenVariant::Guided],
        vec![ScreenActionType::Advance],
    )
    .expect("allowlists")
}

fn assemble_from_fixture_bindings(
    document: &Value,
    current_profile: Option<CurrentProfileBinding>,
) -> Result<std::result::Result<ScreenDocument, ScreenDocumentAssemblyError>> {
    let authoritative = fixture_binding(document, "/accountBindingId")?;
    let issued = ServerInstant::from_unix_micros(1_000_000);
    Ok(ScreenDocument::assemble(ScreenDocumentAssembly {
        document_version: 1,
        schema_version: SchemaVersion::new("1").expect("schema"),
        screen_document_id: ScreenDocumentId::from_bytes(uuid_bytes(0x04)),
        operation_id: onboarding::domain::screen_document::OperationId::from_bytes(uuid_bytes(
            0x03,
        )),
        onboarding_session_id: onboarding::domain::screen_document::OnboardingSessionId::from_bytes(
            uuid_bytes(0x05),
        ),
        correlation_id: onboarding::domain::screen_document::CorrelationId::from_bytes(uuid_bytes(
            0x01,
        )),
        account_binding_id: authoritative,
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
        locale: onboarding::domain::screen_document::LanguageTag::new("en").expect("locale"),
        direction: TextDirection::Ltr,
        allowlists: allowlists(),
        catalog: CatalogSnapshotRef::new(
            CatalogSnapshotId::new("00000000-0000-4000-8000-000000000010").expect("snapshot"),
            1,
        )
        .expect("catalog"),
        current_profile,
        experiment_delivery: ExperimentDelivery::GuidedWithoutAssignment {
            reason: GuidedWithoutAssignmentReason::ExperimentInactive,
        },
        required_sections: vec![role_section()],
    }))
}

#[test]
fn screen_document_mismatch_fixture_is_rejected_without_disclosing_bindings() -> Result<()> {
    let document = load_contract_json(MISMATCH_FIXTURE)?;
    let document_binding = fixture_binding(&document, "/accountBindingId")?;
    let profile_binding = fixture_binding(&document, "/currentProfile/accountBindingId")?;
    ensure!(
        document_binding != profile_binding,
        "mismatch fixture must contain two different bindings"
    );
    let error = assemble_from_fixture_bindings(
        &document,
        Some(CurrentProfileBinding::new(profile_binding)),
    )?
    .expect_err("application-negative mismatch must be rejected");
    ensure!(error == ScreenDocumentAssemblyError::AccountBindingMismatch);
    let rendered = format!("{error:?}{error}");
    let left = document_binding.to_canonical_uuid_text();
    let right = profile_binding.to_canonical_uuid_text();
    ensure!(
        !rendered.contains(&left) && !rendered.contains(&right),
        "mismatch failure must not disclose either binding: {rendered}"
    );
    Ok(())
}

#[test]
fn screen_document_matching_positive_fixture_is_accepted() -> Result<()> {
    let document = load_contract_json(MATCHING_FIXTURE)?;
    let document_binding = fixture_binding(&document, "/accountBindingId")?;
    let profile_binding = fixture_binding(&document, "/currentProfile/accountBindingId")?;
    ensure!(document_binding == profile_binding);
    let assembled = assemble_from_fixture_bindings(
        &document,
        Some(CurrentProfileBinding::new(profile_binding)),
    )?
    .context("matching positive fixture must assemble")?;
    ensure!(assembled.account_binding_id() == document_binding);
    ensure!(
        assembled
            .current_profile()
            .map(|profile| profile.account_binding_id())
            == Some(profile_binding)
    );
    Ok(())
}

#[test]
fn screen_document_without_current_profile_fixture_is_accepted() -> Result<()> {
    let document = load_contract_json(WITHOUT_PROFILE_FIXTURE)?;
    ensure!(document.get("currentProfile").is_none());
    let assembled = assemble_from_fixture_bindings(&document, None)?
        .context("document without currentProfile must assemble")?;
    ensure!(assembled.current_profile().is_none());
    ensure!(assembled.account_binding_id() == fixture_binding(&document, "/accountBindingId")?);
    Ok(())
}

#[tokio::test]
async fn screen_document_capability_matrices_older_current_newer_future() -> Result<()> {
    let harness = GuidedScreenHarness::start("scr_cap_matrices").await?;
    let identity = harness.provision("capability-matrices").await?;
    let baseline = load_contract_json(BASELINE_CAPABILITIES)?;
    let older = older_capability_matrix(&baseline)?;
    let current = current_capability_matrix(&baseline);
    let newer = newer_capability_matrix(&baseline)?;
    let future = future_capability_matrix(&baseline);
    ensure!(
        older != current && current != newer && older != newer,
        "older, current, and newer capability matrices must declare distinct client surfaces"
    );
    ensure!(older["applicationVersion"] != current["applicationVersion"]);
    ensure!(current["documentSchemaVersions"] != newer["documentSchemaVersions"]);
    ensure!(
        !client_support(&older)?
            .components
            .contains("role_explanation")
    );
    ensure!(
        client_support(&current)?
            .components
            .contains("role_explanation")
    );
    ensure!(
        client_support(&newer)?
            .components
            .contains("language_role_selector")
    );
    ensure!(
        !client_support(&current)?
            .components
            .contains("language_role_selector")
    );

    let (status, older_body) = resolve_screen(&harness, &identity, 0x11, older.clone()).await?;
    ensure!(
        status == StatusCode::OK,
        "older matrix HTTP {status}: {older_body}"
    );
    assert_issued_compatible_document(&older_body, &older)?;
    ensure!(!section_primary_supported(
        &older_body,
        "role_explanation",
        &older
    )?);
    ensure!(!section_primary_supported(
        &older_body,
        "learning_language_selection",
        &older
    )?);

    let (status, current_body) = resolve_screen(&harness, &identity, 0x12, current.clone()).await?;
    ensure!(
        status == StatusCode::OK,
        "current matrix HTTP {status}: {current_body}"
    );
    assert_issued_compatible_document(&current_body, &current)?;
    ensure!(section_primary_supported(
        &current_body,
        "role_explanation",
        &current
    )?);
    ensure!(!section_primary_supported(
        &current_body,
        "learning_language_selection",
        &current
    )?);

    let (status, newer_body) = resolve_screen(&harness, &identity, 0x13, newer.clone()).await?;
    ensure!(
        status == StatusCode::OK,
        "newer matrix HTTP {status}: {newer_body}"
    );
    assert_issued_compatible_document(&newer_body, &newer)?;
    ensure!(newer_body["schemaVersion"] == "1");
    ensure!(section_primary_supported(
        &newer_body,
        "learning_language_selection",
        &newer
    )?);

    for (index, relative) in COMPATIBLE_CAPABILITY_FIXTURES.iter().enumerate() {
        let capabilities = load_contract_json(relative)?;
        let (status, body) = resolve_screen(
            &harness,
            &identity,
            0x21 + u8::try_from(index)?,
            capabilities.clone(),
        )
        .await?;
        ensure!(status == StatusCode::OK, "{relative} HTTP {status}: {body}");
        assert_issued_compatible_document(&body, &capabilities)?;
        if *relative == LEARNING_FALLBACK_CAPABILITIES {
            let (component, variant) = learning_fallback_tuple(&body)?;
            ensure!(component == "learning_language_selector_fallback");
            ensure!(variant == "default");
            ensure!(
                !client_support(&capabilities)?
                    .components
                    .contains("language_role_selector")
            );
            ensure!(!section_primary_supported(
                &body,
                "learning_language_selection",
                &capabilities
            )?);
        }
    }

    let capabilities = load_contract_json(BASELINE_CAPABILITIES)?;
    let (status, first) = resolve_screen(&harness, &identity, 0x41, capabilities.clone()).await?;
    ensure!(
        status == StatusCode::OK,
        "first resolve HTTP {status}: {first}"
    );
    assert_issued_compatible_document(&first, &capabilities)?;
    ensure!(first.get("currentProfile").is_none());
    let first_binding = first["accountBindingId"]
        .as_str()
        .context("first accountBindingId")?
        .to_owned();

    let mutation = json!({
        "operationId": first["operationId"],
        "screenDocumentId": first["screenDocumentId"],
        "onboardingSessionId": first["onboardingSessionId"],
        "correlationId": first["correlationId"],
        "nativeLanguageOptionId": MUTATION_NATIVE,
        "learningLanguageOptionId": MUTATION_LEARNING,
        "targetLanguageOptionIds": [MUTATION_TARGET],
    });
    let (status, saved) = post_json(
        &harness,
        &identity,
        "/api/v1/language-profile/mutations",
        mutation,
    )
    .await?;
    ensure!(
        status == StatusCode::OK,
        "first save HTTP {status}: {saved}"
    );
    ensure!(saved.get("kind").and_then(Value::as_str) == Some("accepted"));
    assert_single_or_absent_binding(&saved)?;

    let (status, second) = resolve_screen(&harness, &identity, 0x42, capabilities.clone()).await?;
    ensure!(
        status == StatusCode::OK,
        "second resolve HTTP {status}: {second}"
    );
    assert_issued_compatible_document(&second, &capabilities)?;
    ensure!(
        second["currentProfile"]["accountBindingId"] == first_binding
            && second["accountBindingId"] == first_binding,
        "matching currentProfile must reuse the authoritative binding"
    );
    ensure!(account_binding_ids(&second).len() == 1);

    let (status, body) = resolve_screen(&harness, &identity, 0x14, future).await?;
    ensure!(
        status == StatusCode::NOT_ACCEPTABLE,
        "future-native matrix HTTP {status}: {body}"
    );
    assert_compatibility_unavailable(&body)?;

    for (index, relative) in INCOMPATIBLE_CAPABILITY_FIXTURES.iter().enumerate() {
        let capabilities = load_contract_json(relative)?;
        let (status, body) = resolve_screen(
            &harness,
            &identity,
            0x31 + u8::try_from(index)?,
            capabilities,
        )
        .await?;
        ensure!(
            status == StatusCode::NOT_ACCEPTABLE,
            "{relative} must fall back to 406, got {status}: {body}"
        );
        assert_compatibility_unavailable(&body)?;
    }

    harness.cleanup().await?;
    Ok(())
}

#[test]
fn screen_document_capability_fixtures_and_independent_fallbacks() -> Result<()> {
    let client = load_contract_json(LEARNING_FALLBACK_CAPABILITIES)?;
    let supported: Vec<&str> = client["supportedComponents"]
        .as_array()
        .context("supportedComponents")?
        .iter()
        .filter_map(Value::as_str)
        .collect();
    ensure!(!supported.contains(&"language_role_selector"));
    ensure!(supported.contains(&"learning_language_selector_fallback"));
    Ok(())
}

#[test]
fn screen_document_serialized_bindings_never_diverge() -> Result<()> {
    let matching = load_contract_json(MATCHING_FIXTURE)?;
    assert_single_or_absent_binding(&matching)?;
    ensure!(account_binding_ids(&matching).len() == 1);
    let mismatch = load_contract_json(MISMATCH_FIXTURE)?;
    ensure!(
        account_binding_ids(&mismatch).len() == 2,
        "application-negative mismatch fixture must contain two different bindings"
    );
    let without_profile = load_contract_json(WITHOUT_PROFILE_FIXTURE)?;
    assert_single_or_absent_binding(&without_profile)?;
    Ok(())
}
