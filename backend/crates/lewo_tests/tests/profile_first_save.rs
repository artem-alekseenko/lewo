//! First-save PostgreSQL acceptance for AC-US1-003/005 (T111).
//!
//! Proves that first profile-operation authorization generates one stable
//! `AccountBindingId`, exact retries retain it, valid language-role fixtures create
//! active `LanguageSet` version `1`, unknown/unavailable adult eligibility still
//! allows that first save, and public HTTP responses contain no `ProductUserId`.

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail, ensure};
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
const IDENTITY_CORRELATION: IdentityAuditCorrelationId = IdentityAuditCorrelationId([0x71; 16]);
const ISSUER: &str = "https://securetoken.google.com/lewo-profile-first-save";
const FAMILY_DIR: &str = "profile/role-invariants";
const REQUIRED_ACCEPT_IDS: &[&str] = &[
    "valid-one-target",
    "valid-five-targets",
    "learning-among-targets",
    "native-equals-learning",
    "rtl",
    "region-variants",
    "script-variants",
];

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
    expected: ExpectedOutcome,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "outcome", rename_all = "camelCase")]
enum ExpectedOutcome {
    #[serde(rename_all = "camelCase")]
    Accept {
        version: u64,
        native_option_id: String,
        learning_option_id: String,
        target_option_ids: Vec<String>,
    },
    Reject {},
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

    fn accept_cases(&self) -> Result<Vec<&CaseFixture>> {
        let accepts: Vec<&CaseFixture> = self
            .cases
            .iter()
            .filter(|case| matches!(case.expected, ExpectedOutcome::Accept { .. }))
            .collect();
        for required in REQUIRED_ACCEPT_IDS {
            ensure!(
                accepts.iter().any(|case| case.fixture_id == *required),
                "missing required accept fixture {required}"
            );
        }
        ensure!(
            !accepts.is_empty(),
            "role-invariants family must include at least one accept fixture"
        );
        Ok(accepts)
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

struct FirstSaveHarness {
    _environment: PostgresTestEnv,
    database: IsolatedDatabase,
    identity: PgPool,
    profile: PgPool,
    identity_clock: Arc<FixedClock>,
    runtime: ProfileRuntime,
    router: Router,
}

impl FirstSaveHarness {
    async fn start(prefix: &str) -> Result<Self> {
        let environment = PostgresTestEnv::start().await?;
        let database = environment.create_isolated_database(prefix).await?;
        run_reviewed_migrations(&MigrationConnection::new(database.database_url())).await?;
        let admin = database.connect_pool().await?;
        sqlx::raw_sql(sqlx::AssertSqlSafe(
            "CREATE ROLE profile_first_save_identity LOGIN PASSWORD 'synthetic_t111_password'
                IN ROLE lewo_identity_access;
             GRANT CONNECT ON DATABASE CURRENT_DATABASE_PLACEHOLDER TO profile_first_save_identity;
             CREATE ROLE profile_first_save_profile LOGIN PASSWORD 'synthetic_t111_password'
                IN ROLE lewo_language_profile;
             GRANT CONNECT ON DATABASE CURRENT_DATABASE_PLACEHOLDER TO profile_first_save_profile"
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
        let _ = identity_url.set_username("profile_first_save_identity");
        let _ = identity_url.set_password(Some("synthetic_t111_password"));
        let mut profile_url = Url::parse(&database.database_url())?;
        let _ = profile_url.set_username("profile_first_save_profile");
        let _ = profile_url.set_password(Some("synthetic_t111_password"));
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
            RequestCorrelationId::new("71717171-7171-4171-b171-717171717171".to_owned())
                .expect("fixed request correlation");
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
        let provisioner =
            production_policy_provisioner(self.identity.clone(), self.identity_clock.clone())?;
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

fn assert_public_json_hides_owner(body: &Value, owner: ProductUserId) -> Result<()> {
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
    let owner_text = owner_uuid_text(owner);
    ensure!(
        !serialized.contains(&owner_text),
        "public body must not leak the owner UUID"
    );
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
    request.extensions_mut().insert(
        RequestCorrelationId::new("71717171-7171-4171-b171-717171717171".to_owned())
            .expect("request correlation"),
    );
    Ok(request)
}

async fn authorize_and_save(
    harness: &FirstSaveHarness,
    identity: &ExternalIdentity,
    owner: ProductUserId,
    case: &CaseFixture,
    case_index: u8,
) -> Result<AccountBindingId> {
    let ExpectedOutcome::Accept {
        version,
        native_option_id,
        learning_option_id,
        target_option_ids,
    } = &case.expected
    else {
        bail!("{} is not an accept fixture", case.fixture_id);
    };
    ensure!(
        *version == 1,
        "{}: accept fixtures must be version 1",
        case.fixture_id
    );

    let operation_id = ProfileOperationId::from_bytes(uuid_v4(case_index, 0x01));
    let document_id = ScreenDocumentId::from_bytes(uuid_v4(case_index, 0x02));
    let session_id = OnboardingSessionId::from_bytes(uuid_v4(case_index, 0x03));
    let correlation_id = ProfileCorrelationId::from_bytes(uuid_v4(case_index, 0x04));
    let authorize = harness.runtime.authorize_profile_operation();
    let command = AuthorizeProfileOperationCommand::new(
        owner,
        operation_id,
        session_id,
        document_id,
        correlation_id,
    );
    let first = authorize
        .authorize(command)
        .await
        .with_context(|| format!("{}: first authorization", case.fixture_id))?;
    let retry = authorize
        .authorize(command)
        .await
        .with_context(|| format!("{}: exact authorization retry", case.fixture_id))?;
    ensure!(
        first.account_binding_id() == retry.account_binding_id(),
        "{}: exact authorization retry rotated AccountBindingId",
        case.fixture_id
    );
    let binding = first.account_binding_id();
    ensure!(
        binding.to_canonical_uuid_text() != owner_uuid_text(owner),
        "{}: AccountBindingId must not equal ProductUserId",
        case.fixture_id
    );

    let heads: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint
           FROM language_profile.language_profiles
          WHERE product_user_id = $1::uuid",
    )
    .bind(owner_uuid_text(owner))
    .fetch_one(&harness.profile)
    .await?;
    ensure!(
        heads == 1,
        "{}: expected one profile head, got {heads}",
        case.fixture_id
    );

    let missing =
        authenticated_request("GET", "/api/v1/language-profile", Body::empty(), identity)?;
    let (status, body) = json_response(harness.router.clone(), missing).await?;
    ensure!(
        status == StatusCode::NOT_FOUND,
        "{}: read before first save must be resource_not_found, got {status}",
        case.fixture_id
    );
    ensure!(body["code"] == "resource_not_found");
    assert_public_json_hides_owner(&body, owner)?;

    let mutation = json!({
        "operationId": uuid_text(&operation_id.as_bytes()),
        "screenDocumentId": uuid_text(&document_id.as_bytes()),
        "onboardingSessionId": uuid_text(&session_id.as_bytes()),
        "correlationId": uuid_text(&correlation_id.as_bytes()),
        "nativeLanguageOptionId": case.attempt.native_option_id,
        "learningLanguageOptionId": case.attempt.learning_option_id,
        "targetLanguageOptionIds": case.attempt.target_option_ids,
    });
    let first_save = authenticated_request(
        "POST",
        "/api/v1/language-profile/mutations",
        Body::from(mutation.to_string()),
        identity,
    )?;
    let (status, body) = json_response(harness.router.clone(), first_save).await?;
    ensure!(
        status == StatusCode::OK,
        "{}: first save HTTP {status}: {body}",
        case.fixture_id
    );
    ensure!(
        body.get("kind").and_then(Value::as_str) == Some("accepted"),
        "{}: expected accepted mutation, body={body}",
        case.fixture_id
    );
    ensure!(
        body.get("createdFirstLanguageSet").and_then(Value::as_bool) == Some(true),
        "{}: expected createdFirstLanguageSet true, body={body}",
        case.fixture_id
    );
    ensure!(
        body.get("operationId").and_then(Value::as_str)
            == Some(uuid_text(&operation_id.as_bytes()).as_str()),
        "{}: TypeSpec mutation fields must be camelCase, body={body}",
        case.fixture_id
    );
    ensure!(
        body.get("operation_id").is_none() && body.get("created_first_language_set").is_none(),
        "{}: public mutation body must not use snake_case field names, body={body}",
        case.fixture_id
    );
    ensure!(body["profile"]["version"] == 1);
    ensure!(
        body["profile"]["accountBindingId"] == binding.to_canonical_uuid_text(),
        "{}: mutation response binding diverged from authorization",
        case.fixture_id
    );
    ensure!(body["profile"]["nativeLanguage"]["optionId"] == *native_option_id);
    ensure!(body["profile"]["learningLanguage"]["optionId"] == *learning_option_id);
    let response_targets: Vec<String> = body["profile"]["targetLanguages"]
        .as_array()
        .context("targetLanguages array")?
        .iter()
        .map(|value| {
            value["optionId"]
                .as_str()
                .map(str::to_owned)
                .context("target optionId")
        })
        .collect::<Result<Vec<_>>>()?;
    ensure!(
        response_targets == *target_option_ids,
        "{}: target option mismatch",
        case.fixture_id
    );
    assert_public_json_hides_owner(&body, owner)?;
    AccountBindingId::try_from_canonical_uuid_text(
        body["profile"]["accountBindingId"]
            .as_str()
            .context("accountBindingId text")?,
    )
    .map_err(|error| anyhow::anyhow!("public accountBindingId must be UUIDv4: {error:?}"))?;

    let retry_save = authenticated_request(
        "POST",
        "/api/v1/language-profile/mutations",
        Body::from(mutation.to_string()),
        identity,
    )?;
    let (status, retry_body) = json_response(harness.router.clone(), retry_save).await?;
    ensure!(
        status == StatusCode::OK,
        "{}: exact mutation retry HTTP {status}: {retry_body}",
        case.fixture_id
    );
    ensure!(
        retry_body.get("kind").and_then(Value::as_str) == Some("accepted"),
        "{}: expected accepted exact retry, body={retry_body}",
        case.fixture_id
    );
    ensure!(
        retry_body
            .get("createdFirstLanguageSet")
            .and_then(Value::as_bool)
            == Some(true),
        "{}: expected createdFirstLanguageSet true on retry, body={retry_body}",
        case.fixture_id
    );
    ensure!(retry_body["profile"]["version"] == 1);
    ensure!(retry_body["profile"]["accountBindingId"] == binding.to_canonical_uuid_text());
    assert_public_json_hides_owner(&retry_body, owner)?;

    let read = authenticated_request("GET", "/api/v1/language-profile", Body::empty(), identity)?;
    let (status, read_body) = json_response(harness.router.clone(), read).await?;
    ensure!(
        status == StatusCode::OK,
        "{}: profile read HTTP {status}: {read_body}",
        case.fixture_id
    );
    ensure!(read_body["version"] == 1);
    ensure!(read_body["accountBindingId"] == binding.to_canonical_uuid_text());
    assert_public_json_hides_owner(&read_body, owner)?;

    let versions: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint
           FROM language_profile.language_sets
          WHERE product_user_id = $1::uuid",
    )
    .bind(owner_uuid_text(owner))
    .fetch_one(&harness.profile)
    .await?;
    ensure!(
        versions == 1,
        "{}: expected exactly one stored LanguageSet, got {versions}",
        case.fixture_id
    );
    let distinct_bindings: i64 = sqlx::query_scalar(
        "SELECT COUNT(DISTINCT account_binding_id)::bigint
           FROM language_profile.profile_operations
          WHERE product_user_id = $1::uuid",
    )
    .bind(owner_uuid_text(owner))
    .fetch_one(&harness.profile)
    .await?;
    ensure!(
        distinct_bindings == 1,
        "{}: operation rows must copy one AccountBindingId",
        case.fixture_id
    );

    let language_set_id: String = sqlx::query_scalar(
        "SELECT language_set_id::pg_catalog.text
           FROM language_profile.language_sets
          WHERE product_user_id = $1::uuid",
    )
    .bind(owner_uuid_text(owner))
    .fetch_one(&harness.profile)
    .await?;
    let outbox: Vec<(String, i32, Value, String)> = sqlx::query_as(
        "SELECT event_type, event_version, payload, aggregate_id::pg_catalog.text
           FROM language_profile.profile_outbox
          WHERE product_user_id = $1::uuid
          ORDER BY occurred_at",
    )
    .bind(owner_uuid_text(owner))
    .fetch_all(&harness.profile)
    .await?;
    ensure!(
        outbox.len() == 1,
        "{}: first accepted LanguageSet must emit exactly one FirstLanguageSetAcceptedV1 after exact retry, got {}",
        case.fixture_id,
        outbox.len()
    );
    ensure!(outbox[0].0 == "FirstLanguageSetAcceptedV1");
    ensure!(outbox[0].1 == 1);
    ensure!(
        outbox[0].3 == language_set_id,
        "{}: outbox aggregate_id must be the accepted language_set_id",
        case.fixture_id
    );
    let payload = outbox[0].2.as_object().context("outbox payload object")?;
    ensure!(payload.len() == 6);
    ensure!(
        payload.get("language_set_id").and_then(Value::as_str) == Some(language_set_id.as_str())
    );
    ensure!(
        payload.get("operation_id").and_then(Value::as_str)
            == Some(uuid_text(&operation_id.as_bytes()).as_str())
    );
    ensure!(
        payload.get("onboarding_session_id").and_then(Value::as_str)
            == Some(uuid_text(&session_id.as_bytes()).as_str())
    );
    ensure!(
        payload.get("document_id").and_then(Value::as_str)
            == Some(uuid_text(&document_id.as_bytes()).as_str())
    );
    ensure!(
        payload.get("correlation_id").and_then(Value::as_str)
            == Some(uuid_text(&correlation_id.as_bytes()).as_str())
    );
    ensure!(payload.get("language_set_version") == Some(&Value::from(1)));
    ensure!(!payload.contains_key("product_user_id"));
    ensure!(!payload.contains_key("account_binding_id"));
    ensure!(!payload.contains_key("native_option_id"));
    ensure!(!payload.contains_key("learning_option_id"));
    ensure!(!payload.contains_key("target_option_ids"));
    Ok(binding)
}

#[tokio::test]
async fn profile_postgres_valid_role_fixtures_issue_stable_binding_and_version_one() -> Result<()> {
    let family = Family::load()?;
    let accepts = family.accept_cases()?;
    let harness = FirstSaveHarness::start("profile_first_save_valid").await?;
    let mut seen_bindings = Vec::new();
    for (index, case) in accepts.iter().enumerate() {
        let identity = harness
            .provision(
                &format!("first-save-{}", case.fixture_id),
                AdultEligibilityDecision::Unknown,
            )
            .await?;
        let owner = harness.resolve_owner(&identity).await?;
        let binding = authorize_and_save(
            &harness,
            &identity,
            owner,
            case,
            u8::try_from(index + 1).context("fixture index fits u8")?,
        )
        .await?;
        seen_bindings.push(binding);
    }
    ensure!(
        seen_bindings.len() == accepts.len(),
        "every accept fixture must produce a binding"
    );
    harness.cleanup().await
}

#[tokio::test]
async fn profile_postgres_unavailable_adult_state_still_creates_first_language_set() -> Result<()> {
    let family = Family::load()?;
    let accepts = family.accept_cases()?;
    let case = accepts
        .iter()
        .find(|case| case.fixture_id == "valid-one-target")
        .context("valid-one-target accept fixture")?;
    let harness = FirstSaveHarness::start("profile_first_save_unavailable").await?;
    let identity = harness
        .provision(
            "first-save-unavailable-adult",
            AdultEligibilityDecision::Unavailable,
        )
        .await?;
    let owner = harness.resolve_owner(&identity).await?;
    authorize_and_save(&harness, &identity, owner, case, 0x11).await?;
    harness.cleanup().await
}

async fn install_outbox_append_failure_trigger(admin: &PgPool) -> Result<()> {
    sqlx::raw_sql(
        "CREATE FUNCTION language_profile.fail_first_language_set_outbox_append()
         RETURNS trigger
         LANGUAGE plpgsql
         AS $$
         BEGIN
             RAISE EXCEPTION 'bounded first-language-set outbox append failure';
         END
         $$;
         CREATE TRIGGER fail_first_language_set_outbox_append_trg
         BEFORE INSERT ON language_profile.profile_outbox
         FOR EACH ROW
         EXECUTE PROCEDURE language_profile.fail_first_language_set_outbox_append();",
    )
    .execute(admin)
    .await?;
    Ok(())
}

async fn remove_outbox_append_failure_trigger(admin: &PgPool) -> Result<()> {
    sqlx::raw_sql(
        "DROP TRIGGER IF EXISTS fail_first_language_set_outbox_append_trg
            ON language_profile.profile_outbox;
         DROP FUNCTION IF EXISTS language_profile.fail_first_language_set_outbox_append();",
    )
    .execute(admin)
    .await?;
    Ok(())
}

async fn owner_mutation_row_counts(
    pool: &PgPool,
    owner: ProductUserId,
) -> Result<(i64, i64, i64, i64)> {
    let language_sets: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint
           FROM language_profile.language_sets
          WHERE product_user_id = $1::uuid",
    )
    .bind(owner_uuid_text(owner))
    .fetch_one(pool)
    .await?;
    let terminal_operations: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint
           FROM language_profile.profile_operations
          WHERE product_user_id = $1::uuid
            AND state = 'terminal'",
    )
    .bind(owner_uuid_text(owner))
    .fetch_one(pool)
    .await?;
    let mutation_audits: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint
           FROM language_profile.profile_audit_records
          WHERE product_user_id = $1::uuid
            AND category = 'profile_change'",
    )
    .bind(owner_uuid_text(owner))
    .fetch_one(pool)
    .await?;
    let outbox: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint
           FROM language_profile.profile_outbox
          WHERE product_user_id = $1::uuid",
    )
    .bind(owner_uuid_text(owner))
    .fetch_one(pool)
    .await?;
    Ok((language_sets, terminal_operations, mutation_audits, outbox))
}

#[tokio::test]
async fn profile_postgres_outbox_append_failure_rolls_back_first_language_set() -> Result<()> {
    let family = Family::load()?;
    let accepts = family.accept_cases()?;
    let case = accepts
        .iter()
        .find(|case| case.fixture_id == "valid-one-target")
        .context("valid-one-target accept fixture")?;
    let ExpectedOutcome::Accept {
        native_option_id,
        learning_option_id,
        target_option_ids,
        ..
    } = &case.expected
    else {
        bail!("{} is not an accept fixture", case.fixture_id);
    };
    let harness = FirstSaveHarness::start("profile_first_save_outbox_rollback").await?;
    let identity = harness
        .provision(
            "first-save-outbox-rollback",
            AdultEligibilityDecision::Unknown,
        )
        .await?;
    let owner = harness.resolve_owner(&identity).await?;
    let operation_id = ProfileOperationId::from_bytes(uuid_v4(0x51, 0x01));
    let document_id = ScreenDocumentId::from_bytes(uuid_v4(0x51, 0x02));
    let session_id = OnboardingSessionId::from_bytes(uuid_v4(0x51, 0x03));
    let correlation_id = ProfileCorrelationId::from_bytes(uuid_v4(0x51, 0x04));
    harness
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
        .context("authorize operation before forced outbox failure")?;

    let admin = harness.database.connect_pool().await?;
    install_outbox_append_failure_trigger(&admin).await?;
    let mutation = json!({
        "operationId": uuid_text(&operation_id.as_bytes()),
        "screenDocumentId": uuid_text(&document_id.as_bytes()),
        "onboardingSessionId": uuid_text(&session_id.as_bytes()),
        "correlationId": uuid_text(&correlation_id.as_bytes()),
        "nativeLanguageOptionId": case.attempt.native_option_id,
        "learningLanguageOptionId": case.attempt.learning_option_id,
        "targetLanguageOptionIds": case.attempt.target_option_ids,
    });
    let failed_save = authenticated_request(
        "POST",
        "/api/v1/language-profile/mutations",
        Body::from(mutation.to_string()),
        &identity,
    )?;
    let (status, body) = json_response(harness.router.clone(), failed_save).await?;
    remove_outbox_append_failure_trigger(&admin).await?;
    admin.close().await;
    ensure!(
        status == StatusCode::SERVICE_UNAVAILABLE,
        "forced outbox append failure must be identity_unavailable, got {status}: {body}"
    );
    ensure!(body["code"] == "identity_unavailable");
    assert_public_json_hides_owner(&body, owner)?;

    let (language_sets, terminal_operations, mutation_audits, outbox) =
        owner_mutation_row_counts(&harness.profile, owner).await?;
    ensure!(
        language_sets == 0,
        "outbox append failure must not commit a LanguageSet, got {language_sets}"
    );
    ensure!(
        terminal_operations == 0,
        "outbox append failure must not commit a terminal operation result, got {terminal_operations}"
    );
    ensure!(
        mutation_audits == 0,
        "outbox append failure must not commit a profile-change audit, got {mutation_audits}"
    );
    ensure!(
        outbox == 0,
        "outbox append failure must not commit an outbox row, got {outbox}"
    );

    sqlx::query("SELECT 1")
        .execute(&harness.profile)
        .await
        .context("pooled profile connection must be usable after outbox append rollback")?;

    let retry_save = authenticated_request(
        "POST",
        "/api/v1/language-profile/mutations",
        Body::from(mutation.to_string()),
        &identity,
    )?;
    let (status, retry_body) = json_response(harness.router.clone(), retry_save).await?;
    ensure!(
        status == StatusCode::OK,
        "mutation after outbox-append rollback HTTP {status}: {retry_body}"
    );
    ensure!(
        retry_body.get("kind").and_then(Value::as_str) == Some("accepted"),
        "expected accepted mutation after rollback, body={retry_body}"
    );
    ensure!(
        retry_body
            .get("createdFirstLanguageSet")
            .and_then(Value::as_bool)
            == Some(true)
    );
    ensure!(retry_body["profile"]["version"] == 1);
    ensure!(retry_body["profile"]["nativeLanguage"]["optionId"] == *native_option_id);
    ensure!(retry_body["profile"]["learningLanguage"]["optionId"] == *learning_option_id);
    let response_targets: Vec<String> = retry_body["profile"]["targetLanguages"]
        .as_array()
        .context("targetLanguages array")?
        .iter()
        .map(|value| {
            value["optionId"]
                .as_str()
                .map(str::to_owned)
                .context("target optionId")
        })
        .collect::<Result<Vec<_>>>()?;
    ensure!(response_targets == *target_option_ids);
    assert_public_json_hides_owner(&retry_body, owner)?;

    let (language_sets, terminal_operations, mutation_audits, outbox) =
        owner_mutation_row_counts(&harness.profile, owner).await?;
    ensure!(
        language_sets == 1,
        "retry must persist one LanguageSet, got {language_sets}"
    );
    ensure!(
        terminal_operations == 1,
        "retry must persist one terminal operation result, got {terminal_operations}"
    );
    ensure!(
        mutation_audits == 1,
        "retry must persist one profile-change audit, got {mutation_audits}"
    );
    ensure!(
        outbox == 1,
        "retry must persist one FirstLanguageSetAcceptedV1 row, got {outbox}"
    );
    harness.cleanup().await
}
