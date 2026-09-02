//! Two-owner authorization acceptance (T116).
//!
//! Proves through the T108 HTTP surface that ownership is derived from the authenticated
//! `ProductUser` (FR-AUTH-010): two owners receive distinct server-issued
//! `AccountBindingId` values that are never derived from `ProductUserId` (FR-OFF-004,
//! ADR-0007); public responses contain no `ProductUserId`; and a wrong-owner read,
//! submit, retry, or pending-operation attempt returns non-enumerating
//! `resource_not_found` without changing either owner's stored profile (FM-OWN-001,
//! RISK-003).

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, ensure};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use api_runtime::config::database::SchemaScopedPoolSet;
use api_runtime::config::settings::RuntimeSettings;
use api_runtime::http::routes::{LanguageProfileRouteState, language_profile_routes};
use api_runtime::http::{CorrelationIdProvider, RequestCorrelationId};
use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use identity_access::application::ports::{
    AdultEligibilityDecision, AdultPolicyEvidence, ExternalIdentity, IdentityAudit,
    IdentityAuditCorrelationId, MappingRuleVersion, PolicyLifecycle, ProductAccessDecision,
    ProvisionPolicyPrincipalCommand, RequiredConsentDecision, TombstoneRepository,
};
use identity_access::application::{
    AuthorizeActiveUser, IdentityAuditPolicy, MappingConflictAlert, ResolveProductUser,
};
use identity_access::phase10_test_support::{
    ActiveDeletedIdentityKey, DELETED_IDENTITY_DIGEST_ENCODING_VERSION, DeletedIdentityDigest,
    DeletedIdentityKeyRing, DigestKeyMaterial, DigestKeyPurpose, SqlxIdentityAuditRepository,
    SqlxIdentityResolutionUnitOfWork, SqlxTombstoneRepository, synthetic_verified_principal,
};
use language_profile::application::{
    AuthorizeProfileOperationCommand, OnboardingSessionId, ProfileCorrelationId,
    ProfileOperationId, ScreenDocumentId,
};
use language_profile::domain::catalogue::{
    CatalogueInput, LanguageOptionInput, ValidatedCatalogue,
};
use language_profile::interface::catalogue_runtime::CatalogueRuntime;
use language_profile::interface::profile_runtime::ProfileRuntime;
use lewo_tests::identity_phase11::production_policy_provisioner;
use serde::Deserialize;
use serde_json::{Value, json};
use shared_kernel::{AccountBindingId, ProductUserId, ServerClock, ServerInstant};
use sqlx::PgPool;
use test_support::{
    FixedClock, FixtureLoader, IsolatedDatabase, PostgresTestEnv, lewo_test_fixtures_root,
    runtime_settings_fixture,
};
use tower::ServiceExt;
use url::Url;

const NOW_MICROS: i64 = 1_800_000_000_000_000;
const HORIZON: Duration = Duration::from_secs(180 * 24 * 60 * 60);
const IDENTITY_CORRELATION: IdentityAuditCorrelationId = IdentityAuditCorrelationId([0x16; 16]);
const REQUEST_CORRELATION: &str = "16161616-1616-4161-b161-161616161616";
const ISSUER: &str = "https://securetoken.google.com/lewo-identity-two-owner";
const FAMILY_DIR: &str = "profile/role-invariants";
const OWNER_A_FIXTURE: &str = "valid-one-target";
const OWNER_B_FIXTURE: &str = "valid-five-targets";

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FamilyManifest {
    catalogue: String,
    cases: String,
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

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RoleSelection {
    native_option_id: String,
    learning_option_id: String,
    target_option_ids: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CaseFixture {
    fixture_id: String,
    attempt: RoleSelection,
}

struct Family {
    catalogue: ValidatedCatalogue,
    cases: Vec<CaseFixture>,
}

impl Family {
    fn load() -> Result<Self> {
        let loader = FixtureLoader::from_repo_root()?;
        let root = lewo_test_fixtures_root();
        let manifest: FamilyManifest = loader
            .read_json(root, &format!("{FAMILY_DIR}/manifest.json"))
            .context("read role-invariants manifest")?;
        let catalogue_fixture: CatalogueFixture = loader
            .read_json(root, &format!("{FAMILY_DIR}/{}", manifest.catalogue))
            .context("read role-invariants catalogue")?;
        let cases: Vec<CaseFixture> = loader
            .read_json(root, &format!("{FAMILY_DIR}/{}", manifest.cases))
            .context("read role-invariants cases")?;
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
        Ok(Self {
            catalogue: ValidatedCatalogue::try_from_input(input).context("validate catalogue")?,
            cases,
        })
    }

    fn selection(&self, fixture_id: &str) -> Result<&RoleSelection> {
        self.cases
            .iter()
            .find(|case| case.fixture_id == fixture_id)
            .map(|case| &case.attempt)
            .with_context(|| format!("missing role-invariants fixture {fixture_id}"))
    }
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
struct FixedRequestCorrelation {
    correlation_id: RequestCorrelationId,
}

impl CorrelationIdProvider for FixedRequestCorrelation {
    fn next_correlation_id(&self) -> RequestCorrelationId {
        self.correlation_id.clone()
    }
}

struct AuthorizedMutation {
    operation_id: ProfileOperationId,
    document_id: ScreenDocumentId,
    session_id: OnboardingSessionId,
    correlation_id: ProfileCorrelationId,
    account_binding_id: AccountBindingId,
}

struct TwoOwnerHarness {
    _environment: PostgresTestEnv,
    database: IsolatedDatabase,
    identity: PgPool,
    profile: PgPool,
    identity_clock: Arc<FixedClock>,
    runtime: ProfileRuntime,
    router: Router,
}

impl TwoOwnerHarness {
    async fn start(prefix: &str) -> Result<Self> {
        let environment = PostgresTestEnv::start().await?;
        let database = environment.create_isolated_database(prefix).await?;
        run_reviewed_migrations(&MigrationConnection::new(database.database_url())).await?;
        let admin = database.connect_pool().await?;
        sqlx::raw_sql(sqlx::AssertSqlSafe(
            "CREATE ROLE identity_two_owner_identity LOGIN PASSWORD 'synthetic_t116_password'
                IN ROLE lewo_identity_access;
             GRANT CONNECT ON DATABASE CURRENT_DATABASE_PLACEHOLDER TO identity_two_owner_identity;
             CREATE ROLE identity_two_owner_profile LOGIN PASSWORD 'synthetic_t116_password'
                IN ROLE lewo_language_profile;
             GRANT CONNECT ON DATABASE CURRENT_DATABASE_PLACEHOLDER TO identity_two_owner_profile"
                .replace(
                    "CURRENT_DATABASE_PLACEHOLDER",
                    &format!("\"{}\"", database.name()),
                ),
        ))
        .execute(&admin)
        .await?;

        let family = Family::load()?;
        CatalogueRuntime::new(admin.clone())
            .repository()
            .publish(&family.catalogue)
            .await
            .context("publish role-invariants catalogue")?;

        let mut identity_url = Url::parse(&database.database_url())?;
        let _ = identity_url.set_username("identity_two_owner_identity");
        let _ = identity_url.set_password(Some("synthetic_t116_password"));
        let mut profile_url = Url::parse(&database.database_url())?;
        let _ = profile_url.set_username("identity_two_owner_profile");
        let _ = profile_url.set_password(Some("synthetic_t116_password"));
        let mut settings_source = runtime_settings_fixture();
        settings_source.insert(
            "LEWO_DATABASE_IDENTITY_ACCESS_URL",
            identity_url.to_string(),
        );
        settings_source.insert(
            "LEWO_DATABASE_LANGUAGE_PROFILE_URL",
            profile_url.to_string(),
        );
        let settings = RuntimeSettings::load(&settings_source)?;
        let pools = SchemaScopedPoolSet::from_settings(&settings)?;
        let identity = pools.identity_access.pool().clone();
        let profile = pools.language_profile.pool().clone();
        sqlx::query("SELECT 1").execute(&identity).await?;
        sqlx::query("SELECT 1").execute(&profile).await?;

        let identity_clock = Arc::new(FixedClock::from_unix_micros(NOW_MICROS));
        let runtime = ProfileRuntime::new(profile.clone(), vec![0x5a; 32], Arc::new(WallClock))
            .context("construct profile runtime")?;
        let resolver = identity_resolver(&identity, Arc::clone(&identity_clock) as Arc<_>).await?;
        let correlation =
            RequestCorrelationId::new(REQUEST_CORRELATION.to_owned()).expect("fixed correlation");
        let router = language_profile_routes(LanguageProfileRouteState::new(
            resolver,
            runtime.read_language_profile(),
            runtime.mutate_language_profile(),
            Arc::new(FixedRequestCorrelation {
                correlation_id: correlation,
            }),
        ));
        admin.close().await;
        Ok(Self {
            _environment: environment,
            database,
            identity,
            profile,
            identity_clock,
            runtime,
            router,
        })
    }

    async fn provision(&self, subject: &str) -> Result<ExternalIdentity> {
        let identity = ExternalIdentity::synthetic_for_tests(ISSUER.to_owned(), subject.to_owned())
            .context("synthetic external identity")?;
        let provisioner =
            production_policy_provisioner(self.identity.clone(), self.identity_clock.clone())?;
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

    async fn resolve_owner(&self, identity: &ExternalIdentity) -> Result<ProductUserId> {
        let resolver =
            identity_resolver(&self.identity, Arc::clone(&self.identity_clock) as Arc<_>).await?;
        Ok(resolver
            .resolve(identity, Some(IDENTITY_CORRELATION))
            .await
            .context("resolve product user")?
            .product_user()
            .id())
    }

    async fn cleanup(self) -> Result<()> {
        self.identity.close().await;
        self.profile.close().await;
        self.database.cleanup().await
    }
}

async fn identity_resolver(
    identity: &PgPool,
    clock: Arc<dyn ServerClock + Send + Sync>,
) -> Result<ResolveProductUser> {
    let mut secret = vec![0x33_u8; 32];
    secret[0] = 0x7e;
    let digest = DeletedIdentityDigest::new(
        DeletedIdentityKeyRing::new(
            ActiveDeletedIdentityKey::new(DigestKeyMaterial::new(
                DigestKeyPurpose::deleted_identity(),
                DELETED_IDENTITY_DIGEST_ENCODING_VERSION,
                secret,
            )?)?,
            Vec::new(),
        )?,
        Arc::clone(&clock),
    );
    let tombstone = Arc::new(SqlxTombstoneRepository::new(
        identity.clone(),
        digest,
        HORIZON,
    )?);
    tombstone.validate_active_key_coverage().await?;
    let unit_of_work = Arc::new(SqlxIdentityResolutionUnitOfWork::new(
        identity.clone(),
        Arc::clone(&clock),
        tombstone.digest(),
        tombstone.coverage_validated_handle(),
    ));
    let audit: Arc<dyn IdentityAudit> =
        Arc::new(SqlxIdentityAuditRepository::new(identity.clone(), clock));
    let audit_policy = IdentityAuditPolicy::new(audit, "synthetic_producer", "audit-rule-v1")
        .expect("identity audit policy");
    Ok(ResolveProductUser::new(
        unit_of_work,
        AuthorizeActiveUser::new(audit_policy.clone()),
        audit_policy.clone(),
        MappingConflictAlert::new(audit_policy),
        MappingRuleVersion::new("synthetic-mapping-rule-v1".to_owned()).expect("rule"),
    ))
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

fn owner_uuid_text(owner: ProductUserId) -> String {
    uuid_text(owner.as_bytes())
}

fn uuid_v4(discriminator: u8, kind: u8) -> [u8; 16] {
    let mut bytes = [discriminator; 16];
    bytes[1] = kind;
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    bytes
}

fn request_correlation() -> RequestCorrelationId {
    RequestCorrelationId::new(REQUEST_CORRELATION.to_owned()).expect("request correlation")
}

fn assert_public_json_hides_owners(body: &Value, owners: &[ProductUserId]) -> Result<()> {
    ensure!(
        body.get("productUserId").is_none(),
        "public body must omit productUserId"
    );
    let serialized = body.to_string();
    ensure!(
        !serialized.contains("productUserId"),
        "public body text must not mention productUserId"
    );
    ensure!(
        !serialized.to_lowercase().contains("productuserid"),
        "public body text must not mention ProductUserId"
    );
    for owner in owners {
        let owner_text = owner_uuid_text(*owner);
        ensure!(
            !serialized.contains(&owner_text),
            "public body must not leak owner UUID {owner_text}"
        );
    }
    Ok(())
}

fn assert_non_enumerating_not_found(
    status: StatusCode,
    body: &Value,
    owners: &[ProductUserId],
    foreign_bindings: &[&str],
) -> Result<()> {
    ensure!(
        status == StatusCode::NOT_FOUND,
        "wrong-owner or missing access must be HTTP 404, got {status}: {body}"
    );
    ensure!(body["code"] == "resource_not_found");
    ensure!(body["messageId"] == "error.resource_not_found");
    ensure!(
        body.get("context").is_none(),
        "non-enumerating denial must omit context, body={body}"
    );
    let object = body.as_object().context("error body object")?;
    ensure!(
        object.len() == 3
            && object.contains_key("code")
            && object.contains_key("messageId")
            && object.contains_key("correlationId"),
        "non-enumerating denial must use the bounded envelope, keys={:?}",
        object.keys().collect::<Vec<_>>()
    );
    assert_public_json_hides_owners(body, owners)?;
    let serialized = body.to_string();
    for binding in foreign_bindings {
        ensure!(
            !serialized.contains(binding),
            "denial must not disclose a foreign AccountBindingId"
        );
    }
    Ok(())
}

async fn json_response(router: Router, request: Request<Body>) -> Result<(StatusCode, Value)> {
    let response = router.oneshot(request).await.context("router oneshot")?;
    let status = response.status();
    let bytes = response.into_body().collect().await?.to_bytes();
    let body: Value = serde_json::from_slice(&bytes).context("parse json body")?;
    Ok((status, body))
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
    request.extensions_mut().insert(request_correlation());
    Ok(request)
}

fn mutation_body(authorized: &AuthorizedMutation, selection: &RoleSelection) -> Value {
    json!({
        "operationId": uuid_text(&authorized.operation_id.as_bytes()),
        "screenDocumentId": uuid_text(&authorized.document_id.as_bytes()),
        "onboardingSessionId": uuid_text(&authorized.session_id.as_bytes()),
        "correlationId": uuid_text(&authorized.correlation_id.as_bytes()),
        "nativeLanguageOptionId": selection.native_option_id,
        "learningLanguageOptionId": selection.learning_option_id,
        "targetLanguageOptionIds": selection.target_option_ids,
    })
}

async fn authorize_operation(
    harness: &TwoOwnerHarness,
    owner: ProductUserId,
    discriminator: u8,
    kind: u8,
) -> Result<AuthorizedMutation> {
    let operation_id = ProfileOperationId::from_bytes(uuid_v4(discriminator, kind));
    let document_id = ScreenDocumentId::from_bytes(uuid_v4(discriminator, kind.wrapping_add(1)));
    let session_id = OnboardingSessionId::from_bytes(uuid_v4(discriminator, kind.wrapping_add(2)));
    let correlation_id =
        ProfileCorrelationId::from_bytes(uuid_v4(discriminator, kind.wrapping_add(3)));
    let authorized = harness
        .runtime
        .authorize_profile_operation()
        .authorize(AuthorizeProfileOperationCommand::new(
            owner,
            operation_id,
            session_id,
            document_id,
            correlation_id,
        ))
        .await
        .context("authorize profile operation")?;
    let account_binding_id = authorized.account_binding_id();
    ensure!(
        account_binding_id.to_canonical_uuid_text() != owner_uuid_text(owner),
        "AccountBindingId must not equal ProductUserId"
    );
    Ok(AuthorizedMutation {
        operation_id,
        document_id,
        session_id,
        correlation_id,
        account_binding_id,
    })
}

async fn save_first_language_set(
    harness: &TwoOwnerHarness,
    identity: &ExternalIdentity,
    owner: ProductUserId,
    selection: &RoleSelection,
    discriminator: u8,
) -> Result<(AuthorizedMutation, Value)> {
    let authorized = authorize_operation(harness, owner, discriminator, 0x01).await?;
    let request = authenticated_request(
        "POST",
        "/api/v1/language-profile/mutations",
        Body::from(mutation_body(&authorized, selection).to_string()),
        identity,
    )?;
    let (status, body) = json_response(harness.router.clone(), request).await?;
    ensure!(status == StatusCode::OK, "first save HTTP {status}: {body}");
    ensure!(body.get("kind").and_then(Value::as_str) == Some("accepted"));
    ensure!(body["profile"]["version"] == 1);
    ensure!(
        body["profile"]["accountBindingId"]
            == authorized.account_binding_id.to_canonical_uuid_text()
    );
    ensure!(body["profile"]["nativeLanguage"]["optionId"] == selection.native_option_id);
    ensure!(body["profile"]["learningLanguage"]["optionId"] == selection.learning_option_id);
    assert_public_json_hides_owners(&body, &[owner])?;
    AccountBindingId::try_from_canonical_uuid_text(
        body["profile"]["accountBindingId"]
            .as_str()
            .context("accountBindingId text")?,
    )
    .map_err(|error| anyhow::anyhow!("public accountBindingId must be UUIDv4: {error:?}"))?;
    Ok((authorized, body))
}

async fn read_profile(
    harness: &TwoOwnerHarness,
    identity: &ExternalIdentity,
) -> Result<(StatusCode, Value)> {
    let request =
        authenticated_request("GET", "/api/v1/language-profile", Body::empty(), identity)?;
    json_response(harness.router.clone(), request).await
}

async fn post_mutation(
    harness: &TwoOwnerHarness,
    identity: &ExternalIdentity,
    body: Value,
) -> Result<(StatusCode, Value)> {
    let request = authenticated_request(
        "POST",
        "/api/v1/language-profile/mutations",
        Body::from(body.to_string()),
        identity,
    )?;
    json_response(harness.router.clone(), request).await
}

async fn language_set_count(profile: &PgPool, owner: ProductUserId) -> Result<i64> {
    sqlx::query_scalar(
        "SELECT COUNT(*)::bigint
           FROM language_profile.language_sets
          WHERE product_user_id = $1::uuid",
    )
    .bind(owner_uuid_text(owner))
    .fetch_one(profile)
    .await
    .context("count language sets")
}

async fn operation_count(profile: &PgPool, owner: ProductUserId) -> Result<i64> {
    sqlx::query_scalar(
        "SELECT COUNT(*)::bigint
           FROM language_profile.profile_operations
          WHERE product_user_id = $1::uuid",
    )
    .bind(owner_uuid_text(owner))
    .fetch_one(profile)
    .await
    .context("count operations")
}

#[tokio::test]
async fn identity_two_owners_receive_distinct_bindings_and_public_bodies_omit_owner_id()
-> Result<()> {
    let family = Family::load()?;
    let owner_a_selection = family.selection(OWNER_A_FIXTURE)?;
    let owner_b_selection = family.selection(OWNER_B_FIXTURE)?;
    ensure!(
        owner_a_selection.target_option_ids != owner_b_selection.target_option_ids,
        "two-owner selections must differ so a leaked view is detectable"
    );

    let harness = TwoOwnerHarness::start("id_two_bind").await?;
    let identity_a = harness.provision("owner-a-bindings").await?;
    let identity_b = harness.provision("owner-b-bindings").await?;
    let owner_a = harness.resolve_owner(&identity_a).await?;
    let owner_b = harness.resolve_owner(&identity_b).await?;
    ensure!(
        owner_a != owner_b,
        "two principals must map to distinct owners"
    );

    let (authorized_a, mutation_a) =
        save_first_language_set(&harness, &identity_a, owner_a, owner_a_selection, 0x21).await?;
    let (authorized_b, mutation_b) =
        save_first_language_set(&harness, &identity_b, owner_b, owner_b_selection, 0x22).await?;
    ensure!(
        authorized_a.account_binding_id != authorized_b.account_binding_id,
        "two owners must receive different AccountBindingId values"
    );
    assert_public_json_hides_owners(&mutation_a, &[owner_a, owner_b])?;
    assert_public_json_hides_owners(&mutation_b, &[owner_a, owner_b])?;
    ensure!(mutation_a["profile"]["accountBindingId"] != mutation_b["profile"]["accountBindingId"]);

    let (status_a, read_a) = read_profile(&harness, &identity_a).await?;
    let (status_b, read_b) = read_profile(&harness, &identity_b).await?;
    ensure!(
        status_a == StatusCode::OK,
        "owner A read HTTP {status_a}: {read_a}"
    );
    ensure!(
        status_b == StatusCode::OK,
        "owner B read HTTP {status_b}: {read_b}"
    );
    ensure!(read_a["accountBindingId"] == authorized_a.account_binding_id.to_canonical_uuid_text());
    ensure!(read_b["accountBindingId"] == authorized_b.account_binding_id.to_canonical_uuid_text());
    ensure!(read_a["accountBindingId"] != read_b["accountBindingId"]);
    ensure!(read_a["targetLanguages"].as_array().map(Vec::len) == Some(1));
    ensure!(read_b["targetLanguages"].as_array().map(Vec::len) == Some(5));
    assert_public_json_hides_owners(&read_a, &[owner_a, owner_b])?;
    assert_public_json_hides_owners(&read_b, &[owner_a, owner_b])?;
    ensure!(
        !read_a
            .to_string()
            .contains(&authorized_b.account_binding_id.to_canonical_uuid_text()),
        "owner A view must not disclose owner B binding"
    );
    ensure!(
        !read_b
            .to_string()
            .contains(&authorized_a.account_binding_id.to_canonical_uuid_text()),
        "owner B view must not disclose owner A binding"
    );

    harness.cleanup().await
}

#[tokio::test]
async fn identity_wrong_owner_read_submit_retry_and_pending_return_non_enumerating_resource_not_found()
-> Result<()> {
    let family = Family::load()?;
    let owner_a_selection = family.selection(OWNER_A_FIXTURE)?;
    let owner_b_selection = family.selection(OWNER_B_FIXTURE)?;
    let harness = TwoOwnerHarness::start("id_two_deny").await?;
    let identity_a = harness.provision("owner-a-denial").await?;
    let identity_b = harness.provision("owner-b-denial").await?;
    let owner_a = harness.resolve_owner(&identity_a).await?;
    let owner_b = harness.resolve_owner(&identity_b).await?;
    let owners = [owner_a, owner_b];

    let (authorized_a, _) =
        save_first_language_set(&harness, &identity_a, owner_a, owner_a_selection, 0x31).await?;
    let owner_a_binding = authorized_a.account_binding_id.to_canonical_uuid_text();
    let pending_a = authorize_operation(&harness, owner_a, 0x33, 0x01).await?;
    ensure!(pending_a.account_binding_id == authorized_a.account_binding_id);

    let (status, missing_b) = read_profile(&harness, &identity_b).await?;
    assert_non_enumerating_not_found(status, &missing_b, &owners, &[&owner_a_binding])?;

    let (authorized_b, _) =
        save_first_language_set(&harness, &identity_b, owner_b, owner_b_selection, 0x32).await?;
    let owner_b_binding = authorized_b.account_binding_id.to_canonical_uuid_text();
    ensure!(authorized_a.account_binding_id != authorized_b.account_binding_id);

    let sets_a = language_set_count(&harness.profile, owner_a).await?;
    let sets_b = language_set_count(&harness.profile, owner_b).await?;
    let ops_a = operation_count(&harness.profile, owner_a).await?;
    let ops_b = operation_count(&harness.profile, owner_b).await?;
    ensure!(sets_a == 1 && sets_b == 1);
    ensure!(ops_a == 2 && ops_b == 1);

    let (status, read_b) = read_profile(&harness, &identity_b).await?;
    ensure!(
        status == StatusCode::OK,
        "owner B read HTTP {status}: {read_b}"
    );
    ensure!(read_b["accountBindingId"] == owner_b_binding);
    ensure!(read_b["targetLanguages"].as_array().map(Vec::len) == Some(5));
    ensure!(
        !read_b.to_string().contains(&owner_a_binding),
        "owner B read must not disclose owner A profile or binding"
    );
    assert_public_json_hides_owners(&read_b, &owners)?;

    let unknown = AuthorizedMutation {
        operation_id: ProfileOperationId::from_bytes(uuid_v4(0x3e, 0x01)),
        document_id: ScreenDocumentId::from_bytes(uuid_v4(0x3e, 0x02)),
        session_id: OnboardingSessionId::from_bytes(uuid_v4(0x3e, 0x03)),
        correlation_id: ProfileCorrelationId::from_bytes(uuid_v4(0x3e, 0x04)),
        account_binding_id: authorized_b.account_binding_id,
    };
    let (unknown_status, unknown_body) = post_mutation(
        &harness,
        &identity_b,
        mutation_body(&unknown, owner_a_selection),
    )
    .await?;
    assert_non_enumerating_not_found(
        unknown_status,
        &unknown_body,
        &owners,
        &[&owner_a_binding, &owner_b_binding],
    )?;

    let (submit_status, submit_body) = post_mutation(
        &harness,
        &identity_b,
        mutation_body(&authorized_a, owner_a_selection),
    )
    .await?;
    assert_non_enumerating_not_found(
        submit_status,
        &submit_body,
        &owners,
        &[&owner_a_binding, &owner_b_binding],
    )?;
    ensure!(
        submit_body == unknown_body,
        "wrong-owner submit must match the unknown-operation public envelope"
    );

    let (retry_status, retry_body) = post_mutation(
        &harness,
        &identity_b,
        mutation_body(&authorized_a, owner_a_selection),
    )
    .await?;
    assert_non_enumerating_not_found(
        retry_status,
        &retry_body,
        &owners,
        &[&owner_a_binding, &owner_b_binding],
    )?;
    ensure!(
        retry_body == unknown_body,
        "wrong-owner retry must not return the stored owner-A result"
    );

    let (pending_status, pending_body) = post_mutation(
        &harness,
        &identity_b,
        mutation_body(&pending_a, owner_a_selection),
    )
    .await?;
    assert_non_enumerating_not_found(
        pending_status,
        &pending_body,
        &owners,
        &[&owner_a_binding, &owner_b_binding],
    )?;
    ensure!(
        pending_body == unknown_body,
        "wrong-owner pending submit must not enumerate or return owner A's operation"
    );

    let (cross_status, cross_body) = post_mutation(
        &harness,
        &identity_a,
        mutation_body(&authorized_b, owner_b_selection),
    )
    .await?;
    assert_non_enumerating_not_found(
        cross_status,
        &cross_body,
        &owners,
        &[&owner_a_binding, &owner_b_binding],
    )?;

    ensure!(language_set_count(&harness.profile, owner_a).await? == sets_a);
    ensure!(language_set_count(&harness.profile, owner_b).await? == sets_b);
    ensure!(operation_count(&harness.profile, owner_a).await? == ops_a);
    ensure!(operation_count(&harness.profile, owner_b).await? == ops_b);

    let (status, read_a) = read_profile(&harness, &identity_a).await?;
    ensure!(status == StatusCode::OK);
    ensure!(read_a["accountBindingId"] == owner_a_binding);
    ensure!(read_a["targetLanguages"].as_array().map(Vec::len) == Some(1));
    assert_public_json_hides_owners(&read_a, &owners)?;

    harness.cleanup().await
}
