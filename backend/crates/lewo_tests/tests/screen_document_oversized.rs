//! T145 ScreenDocument serialized-size refusals (FR-SEC-002, FM-SEC-001).
//!
//! Proves the guided resolve adapter never issues a ScreenDocument over 256 KiB.
//! Oversized serialized documents return HTTP 413 `input_limit_exceeded` without a
//! document body and without a language-profile mutation.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, ensure};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use api_runtime::composition::resolve_onboarding_screen::ResolveOnboardingScreen;
use api_runtime::config::database::SchemaScopedPoolSet;
use api_runtime::config::settings::{DEFAULT_SCREEN_DOCUMENT_MAX_BYTES, RuntimeSettings};
use api_runtime::http::routes::{OnboardingScreenRouteState, register_onboarding_screen_routes};
use api_runtime::http::{CorrelationIdProvider, RequestCorrelationId};
use async_trait::async_trait;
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
use language_profile::application::ports::catalogue_repository::{
    CataloguePublicationResult, CatalogueRepository, CatalogueRepositoryError,
};
use language_profile::domain::catalogue::{
    CatalogueInput, CatalogueVersion, LanguageOptionId, LanguageOptionInput, MAX_CATALOGUE_OPTIONS,
    ValidatedCatalogue,
};
use language_profile::interface::catalogue_runtime::CatalogueRuntime;
use language_profile::interface::profile_runtime::ProfileRuntime;
use lewo_tests::identity_phase11::production_policy_provisioner;
use onboarding::application::RejectingTimingAnchorIssuer;
use onboarding::interface::onboarding_runtime::OnboardingRuntime;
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
const ISSUER: &str = "https://securetoken.google.com/lewo-screen-document-oversized";
const FAMILY_DIR: &str = "profile/role-invariants";
const BASELINE_CAPABILITIES: &str = "v1/capabilities/baseline-v1.json";
const SCREEN_DOCUMENT_MAX_BYTES: usize = DEFAULT_SCREEN_DOCUMENT_MAX_BYTES as usize;
const OVERSIZE_AUTONYM_MARKER: &str = "t145-oversize-autonym-marker";
const MAX_LOCALIZED_NAME_KEY_CHARS: usize = 128;
const MAX_AUTONYM_CHARS: usize = 256;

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
        RequestCorrelationId::new(format!("55555555-5555-4555-b555-{n:012x}"))
            .expect("sequential request correlation")
    }
}

struct FixedCatalogueRepository {
    catalogue: ValidatedCatalogue,
}

#[async_trait]
impl CatalogueRepository for FixedCatalogueRepository {
    async fn load_active_published_catalogue(
        &self,
    ) -> Result<Option<ValidatedCatalogue>, CatalogueRepositoryError> {
        Ok(Some(self.catalogue.clone()))
    }

    async fn load_published_version(
        &self,
        _catalogue_version: CatalogueVersion,
    ) -> Result<Option<ValidatedCatalogue>, CatalogueRepositoryError> {
        Ok(Some(self.catalogue.clone()))
    }

    async fn load_current_option_support(
        &self,
        language_option_id: LanguageOptionId,
    ) -> Result<Option<language_profile::domain::catalogue::RoleSupport>, CatalogueRepositoryError>
    {
        Ok(self.catalogue.options().iter().find_map(|option| {
            (option.language_option_id() == language_option_id).then_some(option.role_support())
        }))
    }

    async fn publish(
        &self,
        _catalogue: &ValidatedCatalogue,
    ) -> Result<CataloguePublicationResult, CatalogueRepositoryError> {
        Err(CatalogueRepositoryError::Unavailable)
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
    async fn start(prefix: &str, screen_catalogue: Option<ValidatedCatalogue>) -> Result<Self> {
        let environment = PostgresTestEnv::start().await?;
        let database = environment.create_isolated_database(prefix).await?;
        run_reviewed_migrations(&MigrationConnection::new(database.database_url()))
            .await
            .context("run reviewed migrations")?;
        let admin = database.connect_pool().await?;
        let logins = create_capability_logins(&admin, database.name()).await?;
        CatalogueRuntime::new(admin.clone())
            .repository()
            .publish(&load_reviewed_catalogue()?)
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
        let published_catalogue = CatalogueRuntime::new(profile_pool.clone());
        let read_catalogue = match screen_catalogue {
            Some(catalogue) => ReadCatalogue::new(Arc::new(FixedCatalogueRepository { catalogue })),
            None => ReadCatalogue::new(published_catalogue.repository()),
        };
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
            read_catalogue,
            profile.authorize_profile_operation(),
        );
        let router = register_onboarding_screen_routes(
            Router::new(),
            OnboardingScreenRouteState::new(
                identity.resolve_product_user(),
                resolve_onboarding_screen,
                Arc::new(SequentialRequestCorrelation::new()),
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
    let identity_login = "t145_identity_access".to_owned();
    let profile_login = "t145_language_profile".to_owned();
    let onboarding_login = "t145_onboarding".to_owned();
    let password = "synthetic_t145_password";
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

fn load_reviewed_catalogue() -> Result<ValidatedCatalogue> {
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

fn oversized_catalogue() -> Result<ValidatedCatalogue> {
    let autonym = oversize_autonym();
    let options = (0..MAX_CATALOGUE_OPTIONS)
        .map(|index| {
            let tag = language_subtag(index);
            let key_prefix = format!("language.{tag}.");
            let localized_name_key = format!(
                "{key_prefix}{}",
                "x".repeat(MAX_LOCALIZED_NAME_KEY_CHARS - key_prefix.chars().count())
            );
            LanguageOptionInput {
                language_option_id: format!("aaaaaaaa-aaaa-4aaa-8aaa-{index:012x}"),
                language_subtag: tag.clone(),
                script_subtag: None,
                region_subtag: None,
                bcp47_tag: tag,
                direction: "ltr".to_owned(),
                native_supported: true,
                learning_supported: true,
                target_supported: true,
                requires_script_selection: false,
                localized_name_key,
                autonym_nfc: autonym.clone(),
            }
        })
        .collect();
    let input = CatalogueInput {
        schema_version: 1,
        catalogue_version: 1,
        content_digest: String::new(),
        options,
    }
    .with_recomputed_digest()
    .context("oversized catalogue digest")?;
    ValidatedCatalogue::try_from_input(input).context("validate oversized catalogue")
}

fn language_subtag(index: usize) -> String {
    let first = b'a' + u8::try_from(index / 26).expect("language subtag first");
    let second = b'a' + u8::try_from(index % 26).expect("language subtag second");
    format!("{}{}", first as char, second as char)
}

fn oversize_autonym() -> String {
    let mut text = OVERSIZE_AUTONYM_MARKER.to_owned();
    text.push_str(&"x".repeat(MAX_AUTONYM_CHARS - OVERSIZE_AUTONYM_MARKER.chars().count()));
    text
}

fn projected_catalog_language_bytes(catalogue: &ValidatedCatalogue) -> Result<usize> {
    let languages: Vec<Value> = catalogue
        .options()
        .iter()
        .map(|option| {
            let native_name = option.autonym_nfc();
            json!({
                "optionId": option.language_option_id().canonical(),
                "tag": option.bcp47_tag().as_str(),
                "baseLanguage": option.language_subtag().as_str(),
                "direction": option.direction().as_str(),
                "supportedRoles": ["native", "learning", "target"],
                "supportStatus": "supported",
                "requiresExplicitScript": false,
                "displayName": {
                    "messageId": option.localized_name_key(),
                    "fallbackText": native_name,
                },
                "nativeName": native_name,
            })
        })
        .collect();
    Ok(serde_json::to_vec(&languages)
        .context("serialize projected catalogue languages")?
        .len())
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

struct JsonHttpResponse {
    status: StatusCode,
    raw: Vec<u8>,
    body: Value,
}

async fn json_response(router: Router, request: Request<Body>) -> Result<JsonHttpResponse> {
    let response = router.oneshot(request).await.context("router oneshot")?;
    let status = response.status();
    let raw = response.into_body().collect().await?.to_bytes().to_vec();
    let body: Value = serde_json::from_slice(&raw).context("parse json body")?;
    Ok(JsonHttpResponse { status, raw, body })
}

fn retryable_infrastructure_unavailable(status: StatusCode, body: &Value) -> bool {
    status == StatusCode::SERVICE_UNAVAILABLE && body["code"] == "identity_unavailable"
}

async fn resolve_screen(
    harness: &GuidedScreenHarness,
    identity: &ExternalIdentity,
    operation_seed: u8,
    capabilities: Value,
) -> Result<JsonHttpResponse> {
    let body = resolve_body(operation_seed, capabilities);
    let mut last = None;
    for attempt in 1_u8..=4 {
        let request = authenticated_request(
            "POST",
            "/api/v1/onboarding/screen-documents:resolve",
            Body::from(body.to_string()),
            identity,
        )?;
        let response = json_response(harness.router.clone(), request).await?;
        if !retryable_infrastructure_unavailable(response.status, &response.body) {
            return Ok(response);
        }
        last = Some(response);
        if attempt < 4 {
            tokio::time::sleep(Duration::from_millis(200 * u64::from(attempt))).await;
        }
    }
    Ok(last.expect("at least one HTTP attempt"))
}

async fn count_language_sets(pool: &PgPool) -> Result<i64> {
    sqlx::query_scalar("SELECT COUNT(*)::bigint FROM language_sets")
        .fetch_one(pool)
        .await
        .context("count language_sets")
}

async fn assert_no_language_set_mutation(pool: &PgPool) -> Result<()> {
    ensure!(count_language_sets(pool).await? == 0);
    let active: Vec<(Option<String>, i64)> = sqlx::query_as(
        "SELECT active_language_set_id::text, active_version FROM language_profiles",
    )
    .fetch_all(pool)
    .await
    .context("load language_profiles heads")?;
    for (active_set, active_version) in active {
        ensure!(
            active_set.is_none() && active_version == 0,
            "oversized refusal must not accept a language set, got set={active_set:?} version={active_version}"
        );
    }
    let operations: Vec<(String, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT state, resulting_language_set_id::text, result_kind FROM profile_operations",
    )
    .fetch_all(pool)
    .await
    .context("load profile_operations")?;
    for (state, resulting_set, result_kind) in operations {
        ensure!(
            state == "authorized" && resulting_set.is_none() && result_kind.is_none(),
            "oversized refusal must not complete a profile mutation, got state={state} set={resulting_set:?} kind={result_kind:?}"
        );
    }
    Ok(())
}

fn assert_input_limit_exceeded_without_document(response: &JsonHttpResponse) -> Result<()> {
    ensure!(
        response.status == StatusCode::PAYLOAD_TOO_LARGE,
        "oversized ScreenDocument must be HTTP 413, got {}: {}",
        response.status,
        response.body
    );
    ensure!(
        response.raw.len() <= SCREEN_DOCUMENT_MAX_BYTES,
        "limit-exceeded envelope must itself stay at or under 256 KiB, got {} bytes",
        response.raw.len()
    );
    ensure!(response.body["code"] == "input_limit_exceeded");
    ensure!(response.body["messageId"] == "error.input_limit_exceeded");
    ensure!(response.body["context"]["maxAllowed"] == SCREEN_DOCUMENT_MAX_BYTES);
    ensure!(response.body["context"]["retryable"] == false);
    ensure!(response.body.get("accountBindingId").is_none());
    ensure!(response.body.get("requiredSections").is_none());
    ensure!(response.body.get("catalog").is_none());
    let serialized = response.body.to_string();
    ensure!(!serialized.contains("accountBindingId"));
    ensure!(!serialized.contains("requiredSections"));
    ensure!(
        !serialized.contains(OVERSIZE_AUTONYM_MARKER),
        "413 must not leak the oversized ScreenDocument body"
    );
    Ok(())
}

#[test]
fn screen_document_oversized_bound_is_256_kib() {
    assert_eq!(DEFAULT_SCREEN_DOCUMENT_MAX_BYTES, 256 * 1024);
    assert_eq!(SCREEN_DOCUMENT_MAX_BYTES, 256 * 1024);
}

#[test]
fn screen_document_oversized_catalogue_projection_exceeds_256_kib() -> Result<()> {
    let catalogue = oversized_catalogue()?;
    let projected = projected_catalog_language_bytes(&catalogue)?;
    ensure!(
        projected > SCREEN_DOCUMENT_MAX_BYTES,
        "oversized catalogue languages must exceed 256 KiB so the HTTP adapter has a document to refuse, got {projected}"
    );
    Ok(())
}

#[tokio::test]
async fn screen_document_serialized_over_256_kib_is_refused_with_input_limit_exceeded() -> Result<()>
{
    let harness = GuidedScreenHarness::start("scr_oversize", Some(oversized_catalogue()?)).await?;
    let principal = harness.provision("oversized-screen-document").await?;
    assert_no_language_set_mutation(&harness.profile_pool).await?;

    let baseline = load_contract_json(BASELINE_CAPABILITIES)?;
    let response = resolve_screen(&harness, &principal, 0x41, baseline.clone()).await?;
    assert_input_limit_exceeded_without_document(&response)?;
    assert_no_language_set_mutation(&harness.profile_pool).await?;

    let retried = resolve_screen(&harness, &principal, 0x41, baseline).await?;
    assert_input_limit_exceeded_without_document(&retried)?;
    assert_no_language_set_mutation(&harness.profile_pool).await?;

    harness.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn screen_document_serialized_at_or_under_256_kib_is_issued() -> Result<()> {
    let harness = GuidedScreenHarness::start("scr_under_limit", None).await?;
    let principal = harness.provision("under-limit-screen-document").await?;
    let baseline = load_contract_json(BASELINE_CAPABILITIES)?;
    let response = resolve_screen(&harness, &principal, 0x21, baseline).await?;
    ensure!(
        response.status == StatusCode::OK,
        "reviewed catalogue must issue under 256 KiB, got {}: {}",
        response.status,
        response.body
    );
    ensure!(
        response.raw.len() <= SCREEN_DOCUMENT_MAX_BYTES,
        "issued ScreenDocument must stay at or under 256 KiB, got {} bytes",
        response.raw.len()
    );
    ensure!(
        response
            .body
            .get("accountBindingId")
            .and_then(Value::as_str)
            .is_some()
    );
    ensure!(
        response
            .body
            .get("requiredSections")
            .and_then(Value::as_array)
            .is_some_and(|sections| !sections.is_empty())
    );
    ensure!(!response.body.to_string().contains(OVERSIZE_AUTONYM_MARKER));

    harness.cleanup().await?;
    Ok(())
}
