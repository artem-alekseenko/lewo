//! Operation resurrection after compaction (T115).
//!
//! Fixture family `operation/replay-and-resurrection` (data-model Fixture Map;
//! quickstart §5): after analytics retention, `CompactOperations` replaces the full
//! row with `operation_nonreuse_tombstones`. The tombstone has no `AccountBindingId`,
//! digest, or key ID; knowledge of the old binding cannot resurrect the operation;
//! the same owner receives `operation_expired` and a different owner receives
//! non-enumerating `resource_not_found`; compaction retry is idempotent and does not
//! restore removed fields (AC-US4-003, RISK-010, FR-OFF-011, ADR-0007).

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail, ensure};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use api_runtime::config::database::SchemaScopedPoolSet;
use api_runtime::config::settings::RuntimeSettings;
use language_profile::application::{
    ActiveLanguageProfile, AuthorizeProfileOperationCommand, AuthorizeProfileOperationError,
    CompactOperationCommand, CompactOperationResult, MutateLanguageProfileCommand,
    MutateLanguageProfileError, MutateLanguageProfileResult, OnboardingSessionId,
    OperationTombstoneContribution, ProfileCompactionOutcome, ProfileCorrelationId,
    ProfileOperationId, ScreenDocumentId,
};
use language_profile::domain::catalogue::{
    CatalogueInput, LanguageOptionId, LanguageOptionInput, LanguageOptionRevision,
    ValidatedCatalogue,
};
use language_profile::domain::language_set::{LanguageSet, LanguageSetVersion};
use language_profile::interface::catalogue_runtime::CatalogueRuntime;
use language_profile::interface::profile_runtime::ProfileRuntime;
use serde::Deserialize;
use shared_kernel::{AccountBindingId, ProductUserId, ServerClock, ServerInstant};
use sqlx::PgPool;
use test_support::{
    FixtureLoader, IsolatedDatabase, PostgresTestEnv, lewo_test_fixtures_root,
    runtime_settings_fixture,
};
use url::Url;

const CATALOGUE_DIR: &str = "profile/role-invariants";
const OWNER: ProductUserId = ProductUserId::from_bytes(uuid_v4(0x0115, 0x00));
const OTHER_OWNER: ProductUserId = ProductUserId::from_bytes(uuid_v4(0x0115, 0x0e));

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

#[derive(Debug, Clone, PartialEq, Eq)]
struct Selection {
    native: LanguageOptionId,
    learning: LanguageOptionId,
    targets: Vec<LanguageOptionId>,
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

struct ResurrectionHarness {
    _environment: PostgresTestEnv,
    database: IsolatedDatabase,
    admin: PgPool,
    profile: PgPool,
    runtime: ProfileRuntime,
}

impl ResurrectionHarness {
    async fn start(prefix: &str) -> Result<Self> {
        let environment = PostgresTestEnv::start().await?;
        let database = environment.create_isolated_database(prefix).await?;
        run_reviewed_migrations(&MigrationConnection::new(database.database_url())).await?;
        let admin = database.connect_pool().await?;
        sqlx::raw_sql(sqlx::AssertSqlSafe(
            "CREATE ROLE operation_resurrection_profile LOGIN PASSWORD 'synthetic_t115_password'
                IN ROLE lewo_language_profile;
             GRANT CONNECT ON DATABASE CURRENT_DATABASE_PLACEHOLDER TO operation_resurrection_profile"
                .replace(
                    "CURRENT_DATABASE_PLACEHOLDER",
                    &format!("\"{}\"", database.name()),
                ),
        ))
        .execute(&admin)
        .await?;

        let catalogue = load_catalogue()?;
        CatalogueRuntime::new(admin.clone())
            .repository()
            .publish(&catalogue)
            .await
            .context("publish operation-resurrection catalogue")?;

        let mut profile_url = Url::parse(&database.database_url())?;
        let _ = profile_url.set_username("operation_resurrection_profile");
        let _ = profile_url.set_password(Some("synthetic_t115_password"));
        let mut settings_source = runtime_settings_fixture();
        settings_source.insert(
            "LEWO_DATABASE_LANGUAGE_PROFILE_URL",
            profile_url.to_string(),
        );
        settings_source.insert("LEWO_DATABASE_MAX_CONNECTIONS", "16");
        settings_source.insert("LEWO_DATABASE_ACQUIRE_TIMEOUT_SECS", "60");
        let settings = RuntimeSettings::load(&settings_source)?;
        let pools = SchemaScopedPoolSet::from_settings(&settings)?;
        let profile = pools.language_profile.pool().clone();
        sqlx::query("SELECT 1").execute(&profile).await?;

        let runtime = ProfileRuntime::new(profile.clone(), vec![0x5a; 32], Arc::new(WallClock))
            .context("construct profile runtime")?;
        Ok(Self {
            _environment: environment,
            database,
            admin,
            profile,
            runtime,
        })
    }

    async fn cleanup(self) -> Result<()> {
        self.profile.close().await;
        self.admin.close().await;
        self.database.cleanup().await
    }
}

struct AuthorizedOperation {
    owner: ProductUserId,
    operation_id: ProfileOperationId,
    document_id: ScreenDocumentId,
    session_id: OnboardingSessionId,
    correlation_id: ProfileCorrelationId,
    account_binding_id: AccountBindingId,
}

impl AuthorizedOperation {
    fn command(
        &self,
        selection: &Selection,
        observed_version: Option<u32>,
    ) -> MutateLanguageProfileCommand {
        MutateLanguageProfileCommand::new(
            self.owner,
            self.operation_id,
            self.session_id,
            self.document_id,
            self.correlation_id,
            observed_version,
            selection.native,
            selection.learning,
            selection.targets.clone(),
        )
    }

    fn compact_command(&self) -> CompactOperationCommand {
        CompactOperationCommand::new(self.owner, self.operation_id)
    }
}

struct FullOperationSnapshot {
    account_binding_id: String,
    canonical_payload_hmac: Vec<u8>,
    payload_hmac_key_id: String,
    expired_at_micros: i64,
}

const fn uuid_v4(index: u32, kind: u8) -> [u8; 16] {
    let index_bytes = index.to_be_bytes();
    [
        index_bytes[0],
        index_bytes[1],
        index_bytes[2],
        index_bytes[3],
        kind,
        0x11,
        0x40,
        0x22,
        0x80,
        0x33,
        0x44,
        0x55,
        0x66,
        0x77,
        0x88,
        0x99,
    ]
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

fn load_catalogue() -> Result<ValidatedCatalogue> {
    let loader = FixtureLoader::from_repo_root()?;
    let root = lewo_test_fixtures_root();
    let manifest: FamilyManifest = loader
        .read_json(root, &format!("{CATALOGUE_DIR}/manifest.json"))
        .context("read role-invariants manifest")?;
    let catalogue_fixture: CatalogueFixture = loader
        .read_json(root, &format!("{CATALOGUE_DIR}/{}", manifest.catalogue))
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

fn two_valid_selections(catalogue: &ValidatedCatalogue) -> Result<(Selection, Selection)> {
    let natives = role_ids(catalogue, |option| option.role_support().native());
    let learnings = role_ids(catalogue, |option| option.role_support().learning());
    let targets = role_ids(catalogue, |option| option.role_support().target());
    let native = *natives
        .first()
        .context("catalogue must include a native-capable option")?;
    let target_pool: Vec<LanguageOptionId> = targets
        .into_iter()
        .filter(|option_id| *option_id != native)
        .collect();
    ensure!(
        learnings.len() >= 2 && !target_pool.is_empty(),
        "catalogue must include two learning options and a non-native target"
    );
    let first = accept_selection(catalogue, native, learnings[0], &[target_pool[0]])?;
    let second_learning = learnings
        .iter()
        .copied()
        .find(|learning| *learning != first.learning)
        .context("need a second distinct learning option")?;
    let second = accept_selection(catalogue, native, second_learning, &[target_pool[0]])?;
    ensure!(first != second, "changed payload must differ canonically");
    Ok((first, second))
}

fn role_ids(
    catalogue: &ValidatedCatalogue,
    supported: impl Fn(&LanguageOptionRevision) -> bool,
) -> Vec<LanguageOptionId> {
    catalogue
        .options()
        .iter()
        .filter(|option| !option.requires_script_selection() && supported(option))
        .map(LanguageOptionRevision::language_option_id)
        .collect()
}

fn accept_selection(
    catalogue: &ValidatedCatalogue,
    native: LanguageOptionId,
    learning: LanguageOptionId,
    targets: &[LanguageOptionId],
) -> Result<Selection> {
    let accepted = LanguageSet::try_accept(
        LanguageSetVersion::FIRST,
        catalogue,
        native,
        learning,
        targets.iter().copied(),
    )
    .context("selection must be domain-valid")?;
    Ok(Selection {
        native: accepted.native_option_id(),
        learning: accepted.learning_option_id(),
        targets: accepted.target_option_ids().to_vec(),
    })
}

fn profile_selection(profile: &ActiveLanguageProfile) -> Selection {
    Selection {
        native: profile.native_language().option_id(),
        learning: profile.learning_language().option_id(),
        targets: profile
            .target_languages()
            .iter()
            .map(|option| option.option_id())
            .collect(),
    }
}

async fn authorize(
    harness: &ResurrectionHarness,
    owner: ProductUserId,
    index: u32,
) -> Result<AuthorizedOperation> {
    let operation_id = ProfileOperationId::from_bytes(uuid_v4(index, 0x01));
    let document_id = ScreenDocumentId::from_bytes(uuid_v4(index, 0x02));
    let session_id = OnboardingSessionId::from_bytes(uuid_v4(index, 0x03));
    let correlation_id = ProfileCorrelationId::from_bytes(uuid_v4(index, 0x04));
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
        .with_context(|| format!("authorize operation {index}"))?;
    ensure!(
        authorized.account_binding_id().to_canonical_uuid_text() != owner_uuid_text(owner),
        "AccountBindingId must not equal ProductUserId"
    );
    Ok(AuthorizedOperation {
        owner,
        operation_id,
        document_id,
        session_id,
        correlation_id,
        account_binding_id: authorized.account_binding_id(),
    })
}

async fn first_save(
    harness: &ResurrectionHarness,
    operation: &AuthorizedOperation,
    selection: &Selection,
) -> Result<MutateLanguageProfileResult> {
    let result = harness
        .runtime
        .mutate_language_profile()
        .mutate(operation.command(selection, None))
        .await
        .context("first mutation")?;
    match &result {
        MutateLanguageProfileResult::Accepted {
            created_first_language_set,
            profile,
            ..
        } => {
            ensure!(
                *created_first_language_set,
                "first save must create LanguageSet version 1"
            );
            ensure!(profile.version().get() == 1, "first save version must be 1");
            ensure!(
                profile.account_binding_id() == operation.account_binding_id,
                "mutation result must reuse the stored operation binding"
            );
            ensure!(
                profile_selection(profile) == *selection,
                "accepted selection must match the submitted canonical payload"
            );
        }
        MutateLanguageProfileResult::Unchanged { .. } => {
            bail!("first save must accept, not return unchanged")
        }
    }
    Ok(result)
}

async fn language_set_count(profile: &PgPool, owner: ProductUserId) -> Result<i64> {
    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint
           FROM language_profile.language_sets
          WHERE product_user_id = $1::uuid",
    )
    .bind(owner_uuid_text(owner))
    .fetch_one(profile)
    .await?;
    Ok(count)
}

async fn full_operation_snapshot(
    pool: &PgPool,
    operation_id: ProfileOperationId,
) -> Result<FullOperationSnapshot> {
    let row: (String, Vec<u8>, String, i64) = sqlx::query_as(
        "SELECT account_binding_id::pg_catalog.text,
                canonical_payload_hmac,
                payload_hmac_key_id,
                (EXTRACT(EPOCH FROM expires_at) * 1000000)::bigint
           FROM language_profile.profile_operations
          WHERE operation_id = $1::uuid",
    )
    .bind(uuid_text(&operation_id.as_bytes()))
    .fetch_one(pool)
    .await
    .context("load full operation snapshot before compaction")?;
    Ok(FullOperationSnapshot {
        account_binding_id: row.0,
        canonical_payload_hmac: row.1,
        payload_hmac_key_id: row.2,
        expired_at_micros: row.3,
    })
}

async fn operation_row_count(pool: &PgPool, operation_id: ProfileOperationId) -> Result<i64> {
    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint
           FROM language_profile.profile_operations
          WHERE operation_id = $1::uuid",
    )
    .bind(uuid_text(&operation_id.as_bytes()))
    .fetch_one(pool)
    .await?;
    Ok(count)
}

async fn tombstone_row_count(pool: &PgPool, operation_id: ProfileOperationId) -> Result<i64> {
    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint
           FROM language_profile.operation_nonreuse_tombstones
          WHERE operation_id = $1::uuid",
    )
    .bind(uuid_text(&operation_id.as_bytes()))
    .fetch_one(pool)
    .await?;
    Ok(count)
}

async fn tombstone_row(
    pool: &PgPool,
    operation_id: ProfileOperationId,
) -> Result<(String, String, i64)> {
    sqlx::query_as(
        "SELECT operation_id::pg_catalog.text,
                product_user_id::pg_catalog.text,
                (EXTRACT(EPOCH FROM expired_at) * 1000000)::bigint
           FROM language_profile.operation_nonreuse_tombstones
          WHERE operation_id = $1::uuid",
    )
    .bind(uuid_text(&operation_id.as_bytes()))
    .fetch_one(pool)
    .await
    .context("load compacted tombstone row")
}

async fn tombstone_column_names(pool: &PgPool) -> Result<Vec<String>> {
    sqlx::query_scalar(
        "SELECT column_name::text
           FROM information_schema.columns
          WHERE table_schema = 'language_profile'
            AND table_name = 'operation_nonreuse_tombstones'
          ORDER BY ordinal_position",
    )
    .fetch_all(pool)
    .await
    .context("list tombstone columns")
}

async fn forbidden_tombstone_column_count(pool: &PgPool) -> Result<i64> {
    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint
           FROM information_schema.columns
          WHERE table_schema = 'language_profile'
            AND table_name = 'operation_nonreuse_tombstones'
            AND column_name IN (
                'account_binding_id', 'canonical_payload_hmac', 'payload_hmac_key_id',
                'hash_rule_version', 'result_details', 'result_kind',
                'onboarding_session_id', 'document_id', 'correlation_id')",
    )
    .fetch_one(pool)
    .await?;
    Ok(count)
}

async fn compaction_audit_details(
    pool: &PgPool,
    operation_id: ProfileOperationId,
) -> Result<Vec<(String, String)>> {
    sqlx::query_as(
        "SELECT outcome, details::text
           FROM language_profile.profile_audit_records
          WHERE operation_id = $1::uuid
            AND category = 'operation_compaction'
          ORDER BY occurred_at, audit_id",
    )
    .bind(uuid_text(&operation_id.as_bytes()))
    .fetch_all(pool)
    .await
    .context("load compaction audits")
}

async fn make_compaction_eligible(
    admin: &PgPool,
    operation_id: ProfileOperationId,
) -> Result<FullOperationSnapshot> {
    sqlx::query(
        "UPDATE language_profile.profile_operations
            SET authorized_at = clock_timestamp() - INTERVAL '100 days',
                expires_at = clock_timestamp() - INTERVAL '93 days'
          WHERE operation_id = $1::uuid",
    )
    .bind(uuid_text(&operation_id.as_bytes()))
    .execute(admin)
    .await
    .context("backdate operation into the compaction horizon")?;
    full_operation_snapshot(admin, operation_id).await
}

async fn compact_eligible_operation(
    harness: &ResurrectionHarness,
    operation: &AuthorizedOperation,
) -> Result<(CompactOperationResult, FullOperationSnapshot)> {
    let snapshot = make_compaction_eligible(&harness.admin, operation.operation_id).await?;
    let compact_command = operation.compact_command();
    let debug = format!("{compact_command:?}");
    ensure!(
        debug.contains("REDACTED"),
        "compaction command Debug must redact identifiers"
    );
    ensure!(
        !debug.to_ascii_lowercase().contains("accountbinding"),
        "compaction command Debug must not carry AccountBindingId"
    );
    ensure!(
        !debug.to_ascii_lowercase().contains("digest"),
        "compaction command Debug must not carry digest material"
    );

    let result = harness
        .runtime
        .compact_operations()
        .compact(compact_command)
        .await
        .context("compact eligible operation")?;
    ensure!(
        result.outcome() == ProfileCompactionOutcome::Compacted,
        "eligible full row must compact, got {:?}",
        result.outcome()
    );
    Ok((result, snapshot))
}

fn assert_tombstone_omits_removed_fields(
    snapshot: &FullOperationSnapshot,
    tombstone: &OperationTombstoneContribution,
    operation: &AuthorizedOperation,
) -> Result<()> {
    ensure!(tombstone.product_user_id() == operation.owner);
    ensure!(tombstone.operation_id() == operation.operation_id);
    ensure!(tombstone.expired_at().as_unix_micros() == snapshot.expired_at_micros);
    let rendered = format!("{tombstone:?}");
    ensure!(
        !rendered.contains(&snapshot.account_binding_id),
        "tombstone Debug must not leak the stored AccountBindingId"
    );
    ensure!(
        !rendered.to_ascii_lowercase().contains("accountbinding"),
        "tombstone Debug must not name AccountBindingId"
    );
    ensure!(
        !rendered.to_ascii_lowercase().contains("digest"),
        "tombstone Debug must not name digest material"
    );
    ensure!(
        !rendered.contains(&snapshot.payload_hmac_key_id),
        "tombstone Debug must not leak the payload HMAC key ID"
    );
    Ok(())
}

#[tokio::test]
async fn operation_resurrection_tombstone_contains_no_binding_digest_or_key_id() -> Result<()> {
    let catalogue = load_catalogue()?;
    let (selection, _) = two_valid_selections(&catalogue)?;
    let harness = ResurrectionHarness::start("op_resurrection_tombstone").await?;
    let operation = authorize(&harness, OWNER, 1).await?;
    first_save(&harness, &operation, &selection).await?;

    let (compacted, snapshot) = compact_eligible_operation(&harness, &operation).await?;
    ensure!(!snapshot.account_binding_id.is_empty());
    ensure!(snapshot.canonical_payload_hmac.len() == 32);
    ensure!(!snapshot.payload_hmac_key_id.is_empty());

    let tombstone = compacted.tombstone().context("compacted tombstone")?;
    assert_tombstone_omits_removed_fields(&snapshot, &tombstone, &operation)?;

    ensure!(operation_row_count(&harness.profile, operation.operation_id).await? == 0);
    ensure!(tombstone_row_count(&harness.profile, operation.operation_id).await? == 1);
    ensure!(forbidden_tombstone_column_count(&harness.profile).await? == 0);
    let columns = tombstone_column_names(&harness.profile).await?;
    ensure!(
        columns == ["operation_id", "product_user_id", "expired_at"],
        "tombstone must keep only owner, operation id, and original expiry, got {columns:?}"
    );

    let (stored_operation_id, stored_owner, stored_expiry) =
        tombstone_row(&harness.profile, operation.operation_id).await?;
    ensure!(stored_operation_id == uuid_text(&operation.operation_id.as_bytes()));
    ensure!(stored_owner == owner_uuid_text(OWNER));
    ensure!(stored_expiry == snapshot.expired_at_micros);
    ensure!(stored_owner != snapshot.account_binding_id);

    let audits = compaction_audit_details(&harness.profile, operation.operation_id).await?;
    ensure!(!audits.is_empty(), "compaction must record an audit");
    for (outcome, details) in &audits {
        ensure!(outcome == "compacted" || outcome == "already_compacted");
        ensure!(
            !details.contains(&snapshot.account_binding_id),
            "compaction audit details must not include AccountBindingId"
        );
        ensure!(
            !details.contains(&snapshot.payload_hmac_key_id),
            "compaction audit details must not include the payload HMAC key ID"
        );
        let lowered = details.to_ascii_lowercase();
        ensure!(!lowered.contains("account_binding"));
        ensure!(!lowered.contains("canonical_payload_hmac"));
        ensure!(!lowered.contains("payload_hmac_key_id"));
    }
    harness.cleanup().await
}

#[tokio::test]
async fn operation_resurrection_known_binding_cannot_restore_compacted_operation() -> Result<()> {
    let catalogue = load_catalogue()?;
    let (original, changed) = two_valid_selections(&catalogue)?;
    let harness = ResurrectionHarness::start("op_resurrection_binding").await?;
    let operation = authorize(&harness, OWNER, 2).await?;
    let known_binding = operation.account_binding_id.to_canonical_uuid_text();
    first_save(&harness, &operation, &original).await?;
    let (_, snapshot) = compact_eligible_operation(&harness, &operation).await?;
    ensure!(snapshot.account_binding_id == known_binding);

    let mutate_debug = format!("{:?}", operation.command(&original, None));
    ensure!(
        !mutate_debug.contains(&known_binding),
        "mutation command must not carry the stored AccountBindingId"
    );

    let original_retry = harness
        .runtime
        .mutate_language_profile()
        .mutate(operation.command(&original, None))
        .await;
    ensure!(
        original_retry == Err(MutateLanguageProfileError::OperationExpired),
        "exact payload after compaction must stay operation_expired, got {original_retry:?}"
    );
    let changed_retry = harness
        .runtime
        .mutate_language_profile()
        .mutate(operation.command(&changed, None))
        .await;
    ensure!(
        changed_retry == Err(MutateLanguageProfileError::OperationExpired),
        "changed payload after compaction must stay operation_expired, got {changed_retry:?}"
    );

    let resurrect = harness
        .runtime
        .authorize_profile_operation()
        .authorize(AuthorizeProfileOperationCommand::new(
            operation.owner,
            operation.operation_id,
            operation.session_id,
            operation.document_id,
            operation.correlation_id,
        ))
        .await;
    ensure!(
        resurrect == Err(AuthorizeProfileOperationError::OperationIdentifierReused),
        "compacted OperationId must never become new for the owner, got {resurrect:?}"
    );

    let binding_write = sqlx::query(
        "UPDATE language_profile.operation_nonreuse_tombstones
            SET account_binding_id = $1::uuid
          WHERE operation_id = $2::uuid",
    )
    .bind(&known_binding)
    .bind(uuid_text(&operation.operation_id.as_bytes()))
    .execute(&harness.admin)
    .await;
    ensure!(
        binding_write.is_err(),
        "tombstone schema must reject AccountBindingId writes"
    );
    let digest_write = sqlx::query(
        "UPDATE language_profile.operation_nonreuse_tombstones
            SET canonical_payload_hmac = $1,
                payload_hmac_key_id = $2
          WHERE operation_id = $3::uuid",
    )
    .bind(&snapshot.canonical_payload_hmac)
    .bind(&snapshot.payload_hmac_key_id)
    .bind(uuid_text(&operation.operation_id.as_bytes()))
    .execute(&harness.admin)
    .await;
    ensure!(
        digest_write.is_err(),
        "tombstone schema must reject digest and key ID writes"
    );

    let current = harness
        .runtime
        .read_language_profile()
        .read(OWNER)
        .await
        .context("read profile after failed resurrection")?;
    ensure!(current.version().get() == 1);
    ensure!(profile_selection(&current) == original);
    ensure!(current.account_binding_id() == operation.account_binding_id);
    ensure!(language_set_count(&harness.profile, OWNER).await? == 1);
    ensure!(operation_row_count(&harness.profile, operation.operation_id).await? == 0);
    ensure!(tombstone_row_count(&harness.profile, operation.operation_id).await? == 1);
    harness.cleanup().await
}

#[tokio::test]
async fn operation_resurrection_same_or_other_owner_gets_expired_or_non_enumerating_outcome()
-> Result<()> {
    let catalogue = load_catalogue()?;
    let (original, changed) = two_valid_selections(&catalogue)?;
    let harness = ResurrectionHarness::start("op_resurrection_owners").await?;
    let operation = authorize(&harness, OWNER, 3).await?;
    first_save(&harness, &operation, &original).await?;
    compact_eligible_operation(&harness, &operation).await?;

    let same_owner = harness
        .runtime
        .mutate_language_profile()
        .mutate(operation.command(&original, None))
        .await;
    ensure!(
        same_owner == Err(MutateLanguageProfileError::OperationExpired),
        "same owner must receive operation_expired after compaction, got {same_owner:?}"
    );
    let same_owner_changed = harness
        .runtime
        .mutate_language_profile()
        .mutate(operation.command(&changed, None))
        .await;
    ensure!(
        same_owner_changed == Err(MutateLanguageProfileError::OperationExpired),
        "same owner changed payload must remain operation_expired, got {same_owner_changed:?}"
    );

    let other_operation = AuthorizedOperation {
        owner: OTHER_OWNER,
        operation_id: operation.operation_id,
        document_id: operation.document_id,
        session_id: operation.session_id,
        correlation_id: operation.correlation_id,
        account_binding_id: operation.account_binding_id,
    };
    let other_owner = harness
        .runtime
        .mutate_language_profile()
        .mutate(other_operation.command(&original, None))
        .await;
    ensure!(
        other_owner == Err(MutateLanguageProfileError::ResourceNotFound),
        "other owner must receive non-enumerating resource_not_found, got {other_owner:?}"
    );

    let other_authorize = harness
        .runtime
        .authorize_profile_operation()
        .authorize(AuthorizeProfileOperationCommand::new(
            OTHER_OWNER,
            operation.operation_id,
            operation.session_id,
            operation.document_id,
            operation.correlation_id,
        ))
        .await;
    ensure!(
        other_authorize == Err(AuthorizeProfileOperationError::ResourceNotFound),
        "other owner authorization must stay non-enumerating, got {other_authorize:?}"
    );

    ensure!(language_set_count(&harness.profile, OWNER).await? == 1);
    ensure!(language_set_count(&harness.profile, OTHER_OWNER).await? == 0);
    harness.cleanup().await
}

#[tokio::test]
async fn operation_resurrection_compaction_retry_is_idempotent_and_omits_removed_fields()
-> Result<()> {
    let catalogue = load_catalogue()?;
    let (selection, _) = two_valid_selections(&catalogue)?;
    let harness = ResurrectionHarness::start("op_resurrection_retry").await?;
    let operation = authorize(&harness, OWNER, 4).await?;
    first_save(&harness, &operation, &selection).await?;
    let (first, snapshot) = compact_eligible_operation(&harness, &operation).await?;
    let first_tombstone = first.tombstone().context("first tombstone")?;

    let retry = harness
        .runtime
        .compact_operations()
        .compact(operation.compact_command())
        .await
        .context("idempotent compaction retry")?;
    ensure!(
        retry.outcome() == ProfileCompactionOutcome::AlreadyCompacted,
        "compaction retry must be already_compacted, got {:?}",
        retry.outcome()
    );
    let retry_tombstone = retry.tombstone().context("retry tombstone")?;
    ensure!(retry_tombstone == first_tombstone);
    assert_tombstone_omits_removed_fields(&snapshot, &retry_tombstone, &operation)?;

    ensure!(operation_row_count(&harness.profile, operation.operation_id).await? == 0);
    ensure!(tombstone_row_count(&harness.profile, operation.operation_id).await? == 1);
    ensure!(forbidden_tombstone_column_count(&harness.profile).await? == 0);
    let (_, _, stored_expiry) = tombstone_row(&harness.profile, operation.operation_id).await?;
    ensure!(stored_expiry == snapshot.expired_at_micros);

    let audits = compaction_audit_details(&harness.profile, operation.operation_id).await?;
    ensure!(
        audits.iter().any(|(outcome, _)| outcome == "compacted"),
        "first compaction must audit compacted"
    );
    ensure!(
        audits
            .iter()
            .any(|(outcome, _)| outcome == "already_compacted"),
        "retry must audit already_compacted"
    );
    for (_, details) in &audits {
        ensure!(!details.contains(&snapshot.account_binding_id));
        ensure!(!details.contains(&snapshot.payload_hmac_key_id));
    }
    harness.cleanup().await
}
