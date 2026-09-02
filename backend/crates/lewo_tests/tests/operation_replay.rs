//! Operation replay, reuse, binding-digest, and expiry acceptance (T114).
//!
//! Fixture family `operation/replay-and-resurrection` (data-model Fixture Map;
//! quickstart §5): exact canonical retries (including stored `AccountBindingId`)
//! return one logical result; changed-payload reuse of the same `OperationId` is
//! `operation_identifier_reused`; changing the stored binding changes the digest;
//! at/after the 7-day expiry every use is `operation_expired`; stored-operation vs
//! profile-head binding divergence fails closed as `account_access_unavailable`
//! (AC-US4-002, FR-OFF-003/004, FM-OFF-002/005, SC-004, ADR-0007). Compaction/resurrection
//! remains T115.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail, ensure};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use api_runtime::config::database::SchemaScopedPoolSet;
use api_runtime::config::settings::RuntimeSettings;
use language_profile::application::{
    ActiveLanguageProfile, AuthorizeProfileOperationCommand, MutateLanguageProfileCommand,
    MutateLanguageProfileError, MutateLanguageProfileResult, OnboardingSessionId,
    ProfileCorrelationId, ProfileOperationId, ScreenDocumentId,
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

const CONCURRENT_RETRIES: usize = 100;
const EXPIRY_USES: usize = 100;
const OPERATION_LIFETIME_MICROS: i64 = 7 * 24 * 60 * 60 * 1_000_000;
const CATALOGUE_DIR: &str = "profile/role-invariants";
const OWNER: ProductUserId = ProductUserId::from_bytes(uuid_v4(0x0114, 0x00));
const OTHER_OWNER: ProductUserId = ProductUserId::from_bytes(uuid_v4(0x0114, 0x0e));
const THIRD_OWNER: ProductUserId = ProductUserId::from_bytes(uuid_v4(0x0114, 0x0f));
/// Frozen PostgreSQL `clock_timestamp()` values for the isolated test database only.
/// Classification still reads unqualified `clock_timestamp()` after the row lock.
const FROZEN_EXACT_EXPIRY: &str = "2026-01-08 12:00:00+00";
const FROZEN_AFTER_EXPIRY: &str = "2026-01-08 12:00:00.000001+00";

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

struct ReplayHarness {
    _environment: PostgresTestEnv,
    database: IsolatedDatabase,
    admin: PgPool,
    profile: PgPool,
    runtime: ProfileRuntime,
}

impl ReplayHarness {
    async fn start(prefix: &str) -> Result<Self> {
        let environment = PostgresTestEnv::start().await?;
        let database = environment.create_isolated_database(prefix).await?;
        run_reviewed_migrations(&MigrationConnection::new(database.database_url())).await?;
        let admin = database.connect_pool().await?;
        sqlx::raw_sql(sqlx::AssertSqlSafe(
            "CREATE ROLE operation_replay_profile LOGIN PASSWORD 'synthetic_t114_password'
                IN ROLE lewo_language_profile;
             GRANT CONNECT ON DATABASE CURRENT_DATABASE_PLACEHOLDER TO operation_replay_profile"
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
            .context("publish operation-replay catalogue")?;

        let mut profile_url = Url::parse(&database.database_url())?;
        let _ = profile_url.set_username("operation_replay_profile");
        let _ = profile_url.set_password(Some("synthetic_t114_password"));
        let mut settings_source = runtime_settings_fixture();
        settings_source.insert(
            "LEWO_DATABASE_LANGUAGE_PROFILE_URL",
            profile_url.to_string(),
        );
        settings_source.insert("LEWO_DATABASE_MAX_CONNECTIONS", "128");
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
}

async fn authorize(
    harness: &ReplayHarness,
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
    harness: &ReplayHarness,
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

async fn stored_operation_row(
    pool: &PgPool,
    operation_id: ProfileOperationId,
) -> Result<(String, Vec<u8>, i64, String)> {
    let row: (String, Vec<u8>, i64, String) = sqlx::query_as(
        "SELECT account_binding_id::pg_catalog.text,
                canonical_payload_hmac,
                (EXTRACT(EPOCH FROM (expires_at - authorized_at)) * 1000000)::bigint,
                state
           FROM language_profile.profile_operations
          WHERE operation_id = $1::uuid",
    )
    .bind(uuid_text(&operation_id.as_bytes()))
    .fetch_one(pool)
    .await?;
    Ok(row)
}

async fn audit_reason_count(
    pool: &PgPool,
    operation_id: ProfileOperationId,
    reason: &str,
) -> Result<i64> {
    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint
           FROM language_profile.profile_audit_records
          WHERE operation_id = $1::uuid
            AND reason = $2",
    )
    .bind(uuid_text(&operation_id.as_bytes()))
    .bind(reason)
    .fetch_one(pool)
    .await?;
    Ok(count)
}

async fn audit_category_reason_count(
    pool: &PgPool,
    operation_id: ProfileOperationId,
    category: &str,
    reason: &str,
) -> Result<i64> {
    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint
           FROM language_profile.profile_audit_records
          WHERE operation_id = $1::uuid
            AND category = $2
            AND reason = $3",
    )
    .bind(uuid_text(&operation_id.as_bytes()))
    .bind(category)
    .bind(reason)
    .fetch_one(pool)
    .await?;
    Ok(count)
}

async fn freeze_profile_clock(admin: &PgPool, frozen_at: &'static str) -> Result<()> {
    let sql = match frozen_at {
        FROZEN_EXACT_EXPIRY => {
            "CREATE OR REPLACE FUNCTION language_profile.clock_timestamp()
             RETURNS pg_catalog.timestamptz
             LANGUAGE sql
             VOLATILE
             AS $$ SELECT TIMESTAMPTZ '2026-01-08 12:00:00+00' $$;
             GRANT EXECUTE ON FUNCTION language_profile.clock_timestamp()
                TO lewo_language_profile"
        }
        FROZEN_AFTER_EXPIRY => {
            "CREATE OR REPLACE FUNCTION language_profile.clock_timestamp()
             RETURNS pg_catalog.timestamptz
             LANGUAGE sql
             VOLATILE
             AS $$ SELECT TIMESTAMPTZ '2026-01-08 12:00:00.000001+00' $$;
             GRANT EXECUTE ON FUNCTION language_profile.clock_timestamp()
                TO lewo_language_profile"
        }
        _ => bail!("unsupported frozen clock {frozen_at}"),
    };
    sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
        .execute(admin)
        .await
        .with_context(|| format!("freeze language_profile.clock_timestamp to {frozen_at}"))?;
    let frozen: bool =
        sqlx::query_scalar("SELECT language_profile.clock_timestamp() = $1::timestamptz")
            .bind(frozen_at)
            .fetch_one(admin)
            .await
            .context("verify frozen language_profile.clock_timestamp")?;
    ensure!(
        frozen,
        "language_profile.clock_timestamp() must equal {frozen_at}"
    );
    Ok(())
}

async fn set_operation_expiry_horizon(
    admin: &PgPool,
    operation_id: ProfileOperationId,
    expires_at: &'static str,
) -> Result<()> {
    sqlx::query(
        "UPDATE language_profile.profile_operations
            SET authorized_at = $2::timestamptz - INTERVAL '7 days',
                expires_at = $2::timestamptz
          WHERE operation_id = $1::uuid",
    )
    .bind(uuid_text(&operation_id.as_bytes()))
    .bind(expires_at)
    .execute(admin)
    .await
    .context("set operation expiry horizon")?;
    Ok(())
}

async fn classification_clock_relation(
    profile: &PgPool,
    operation_id: ProfileOperationId,
) -> Result<i32> {
    let relation: i32 = sqlx::query_scalar(
        "SELECT CASE
            WHEN clock_timestamp() = expires_at THEN 0
            WHEN clock_timestamp() > expires_at THEN 1
            ELSE -1
         END
           FROM language_profile.profile_operations
          WHERE operation_id = $1::uuid",
    )
    .bind(uuid_text(&operation_id.as_bytes()))
    .fetch_one(profile)
    .await
    .context("observe classification clock versus expires_at")?;
    Ok(relation)
}

fn assert_accepted_replay(
    result: &MutateLanguageProfileResult,
    expected: &MutateLanguageProfileResult,
) -> Result<()> {
    match (result, expected) {
        (
            MutateLanguageProfileResult::Accepted {
                created_first_language_set,
                profile,
                ..
            },
            MutateLanguageProfileResult::Accepted {
                created_first_language_set: expected_first,
                profile: expected_profile,
                ..
            },
        ) => {
            ensure!(
                created_first_language_set == expected_first,
                "replay must preserve created_first_language_set"
            );
            ensure!(
                profile.version().get() == expected_profile.version().get(),
                "replay version diverged"
            );
            ensure!(
                profile.account_binding_id() == expected_profile.account_binding_id(),
                "replay must return the stored AccountBindingId"
            );
            ensure!(
                profile_selection(profile) == profile_selection(expected_profile),
                "replay must return the original logical LanguageSet"
            );
            Ok(())
        }
        _ => bail!("expected accepted replay, got {result:?} vs {expected:?}"),
    }
}

#[tokio::test]
async fn operation_replay_exact_canonical_payload_including_stored_binding() -> Result<()> {
    let catalogue = load_catalogue()?;
    let (selection, _) = two_valid_selections(&catalogue)?;
    let harness = ReplayHarness::start("op_replay_exact").await?;
    let operation = authorize(&harness, OWNER, 1).await?;
    let debug = format!("{:?}", operation.command(&selection, None));
    ensure!(
        !debug.to_ascii_lowercase().contains("accountbinding"),
        "mutation command Debug must not carry AccountBindingId"
    );

    let first = first_save(&harness, &operation, &selection).await?;
    let (stored_binding, hmac, lifetime_micros, state) =
        stored_operation_row(&harness.profile, operation.operation_id).await?;
    ensure!(
        state == "terminal",
        "first save must terminate the operation"
    );
    ensure!(
        stored_binding == operation.account_binding_id.to_canonical_uuid_text(),
        "operation row must copy the authorization-time binding"
    );
    ensure!(
        hmac.len() == 32,
        "canonical payload HMAC must be stored for replay"
    );
    ensure!(
        lifetime_micros == OPERATION_LIFETIME_MICROS,
        "operation lifetime must be the approved 7-day window, got {lifetime_micros}"
    );
    ensure!(language_set_count(&harness.profile, OWNER).await? == 1);

    let replay = harness
        .runtime
        .mutate_language_profile()
        .mutate(operation.command(&selection, None))
        .await
        .context("exact canonical retry")?;
    assert_accepted_replay(&replay, &first)?;
    ensure!(
        language_set_count(&harness.profile, OWNER).await? == 1,
        "exact replay must not create a second LanguageSet"
    );
    let (replay_binding, replay_hmac, _, _) =
        stored_operation_row(&harness.profile, operation.operation_id).await?;
    ensure!(replay_binding == stored_binding);
    ensure!(
        replay_hmac == hmac,
        "exact replay must not rewrite the digest"
    );
    harness.cleanup().await
}

#[tokio::test]
async fn operation_replay_changed_payload_reuses_same_operation_id() -> Result<()> {
    let catalogue = load_catalogue()?;
    let (original, changed) = two_valid_selections(&catalogue)?;
    let harness = ReplayHarness::start("op_replay_reused").await?;
    let operation = authorize(&harness, OWNER, 2).await?;
    let first = first_save(&harness, &operation, &original).await?;
    let MutateLanguageProfileResult::Accepted {
        profile: original_profile,
        ..
    } = &first
    else {
        bail!("first save must accept");
    };

    let reused = harness
        .runtime
        .mutate_language_profile()
        .mutate(operation.command(&changed, None))
        .await;
    ensure!(
        reused == Err(MutateLanguageProfileError::OperationIdentifierReused),
        "changed canonical payload must be operation_identifier_reused, got {reused:?}"
    );
    ensure!(language_set_count(&harness.profile, OWNER).await? == 1);
    let current = harness
        .runtime
        .read_language_profile()
        .read(OWNER)
        .await
        .context("read profile after reused identifier")?;
    ensure!(current.version().get() == 1);
    ensure!(profile_selection(&current) == profile_selection(original_profile));
    ensure!(
        audit_reason_count(
            &harness.profile,
            operation.operation_id,
            "operation_identifier_reused"
        )
        .await?
            >= 1
    );
    harness.cleanup().await
}

#[tokio::test]
async fn operation_replay_binding_change_alters_digest() -> Result<()> {
    let catalogue = load_catalogue()?;
    let (selection, _) = two_valid_selections(&catalogue)?;
    let harness = ReplayHarness::start("op_replay_binding").await?;
    let first_op = authorize(&harness, OWNER, 3).await?;
    let second_op = authorize(&harness, OTHER_OWNER, 4).await?;
    ensure!(
        first_op.account_binding_id != second_op.account_binding_id,
        "distinct owners must receive distinct AccountBindingId values"
    );
    first_save(&harness, &first_op, &selection).await?;
    first_save(&harness, &second_op, &selection).await?;
    let (_, first_hmac, _, _) =
        stored_operation_row(&harness.profile, first_op.operation_id).await?;
    let (_, second_hmac, _, _) =
        stored_operation_row(&harness.profile, second_op.operation_id).await?;
    ensure!(
        first_hmac != second_hmac,
        "identical language payload with a different stored binding must change the digest"
    );

    let original_binding = first_op.account_binding_id.to_canonical_uuid_text();
    let mutated_binding = AccountBindingId::generate().to_canonical_uuid_text();
    ensure!(mutated_binding != original_binding);
    sqlx::query(
        "UPDATE language_profile.profile_operations
            SET account_binding_id = $1::uuid
          WHERE operation_id = $2::uuid",
    )
    .bind(&mutated_binding)
    .bind(uuid_text(&first_op.operation_id.as_bytes()))
    .execute(&harness.admin)
    .await
    .context("rewrite stored operation binding")?;

    let replay = harness
        .runtime
        .mutate_language_profile()
        .mutate(first_op.command(&selection, None))
        .await;
    ensure!(
        replay == Err(MutateLanguageProfileError::AccountAccessUnavailable),
        "operation/head binding divergence must fail closed as account_access_unavailable, got {replay:?}"
    );
    ensure!(language_set_count(&harness.profile, OWNER).await? == 1);
    ensure!(
        audit_category_reason_count(
            &harness.profile,
            first_op.operation_id,
            "profile_integrity",
            "account_access_unavailable"
        )
        .await?
            >= 1,
        "binding divergence must record a non-disclosing integrity audit"
    );
    ensure!(
        audit_reason_count(
            &harness.profile,
            first_op.operation_id,
            "operation_identifier_reused"
        )
        .await?
            == 0,
        "binding divergence must not be classified as identifier reuse"
    );
    let (_, hmac_after, _, _) =
        stored_operation_row(&harness.profile, first_op.operation_id).await?;
    ensure!(
        hmac_after == first_hmac,
        "rejected reuse must leave the original digest bytes unchanged"
    );
    harness.cleanup().await
}

#[tokio::test]
async fn operation_replay_expiry_boundary_rejects_at_and_after_cutoff() -> Result<()> {
    let catalogue = load_catalogue()?;
    let (original, changed) = two_valid_selections(&catalogue)?;
    let harness = ReplayHarness::start("op_replay_expiry").await?;

    let at_expiry = authorize(&harness, OWNER, 10).await?;
    first_save(&harness, &at_expiry, &original).await?;
    let never_used = authorize(&harness, THIRD_OWNER, 12).await?;

    freeze_profile_clock(&harness.admin, FROZEN_EXACT_EXPIRY).await?;
    set_operation_expiry_horizon(&harness.admin, at_expiry.operation_id, FROZEN_EXACT_EXPIRY)
        .await?;
    set_operation_expiry_horizon(&harness.admin, never_used.operation_id, FROZEN_EXACT_EXPIRY)
        .await?;
    ensure!(
        classification_clock_relation(&harness.profile, at_expiry.operation_id).await? == 0,
        "profile-role clock_timestamp() must equal expires_at at the exact cutoff"
    );

    let known_at_expiry = harness
        .runtime
        .mutate_language_profile()
        .mutate(at_expiry.command(&original, None))
        .await;
    ensure!(
        known_at_expiry == Err(MutateLanguageProfileError::OperationExpired),
        "known payload at exact expiry (now == expires_at) must be operation_expired, got {known_at_expiry:?}"
    );
    let unknown_at_expiry = harness
        .runtime
        .mutate_language_profile()
        .mutate(at_expiry.command(&changed, None))
        .await;
    ensure!(
        unknown_at_expiry == Err(MutateLanguageProfileError::OperationExpired),
        "unknown payload at exact expiry (now == expires_at) must be operation_expired, got {unknown_at_expiry:?}"
    );
    let unused_expired = harness
        .runtime
        .mutate_language_profile()
        .mutate(never_used.command(&original, None))
        .await;
    ensure!(
        unused_expired == Err(MutateLanguageProfileError::OperationExpired),
        "expired first-use at exact expiry must not create a LanguageSet, got {unused_expired:?}"
    );

    freeze_profile_clock(&harness.admin, FROZEN_AFTER_EXPIRY).await?;
    ensure!(
        classification_clock_relation(&harness.profile, at_expiry.operation_id).await? == 1,
        "profile-role clock_timestamp() must be strictly after expires_at"
    );
    let known_after = harness
        .runtime
        .mutate_language_profile()
        .mutate(at_expiry.command(&original, None))
        .await;
    ensure!(
        known_after == Err(MutateLanguageProfileError::OperationExpired),
        "known payload after expiry (now > expires_at) must be operation_expired, got {known_after:?}"
    );
    let unknown_after = harness
        .runtime
        .mutate_language_profile()
        .mutate(at_expiry.command(&changed, None))
        .await;
    ensure!(
        unknown_after == Err(MutateLanguageProfileError::OperationExpired),
        "unknown payload after expiry (now > expires_at) must be operation_expired, got {unknown_after:?}"
    );

    for _ in 0..EXPIRY_USES {
        let again = harness
            .runtime
            .mutate_language_profile()
            .mutate(at_expiry.command(&original, None))
            .await;
        ensure!(again == Err(MutateLanguageProfileError::OperationExpired));
    }

    ensure!(
        language_set_count(&harness.profile, OWNER).await? == 1,
        "expiry must not create, change, or replay a LanguageSet"
    );
    ensure!(
        language_set_count(&harness.profile, THIRD_OWNER).await? == 0,
        "expired first-use must leave the unused owner without a LanguageSet"
    );
    ensure!(
        audit_reason_count(
            &harness.profile,
            at_expiry.operation_id,
            "operation_expired"
        )
        .await?
            >= 1
    );
    ensure!(
        audit_reason_count(
            &harness.profile,
            never_used.operation_id,
            "operation_expired"
        )
        .await?
            >= 1
    );
    harness.cleanup().await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn operation_replay_one_hundred_concurrent_exact_retries_before_expiry() -> Result<()> {
    let catalogue = load_catalogue()?;
    let (selection, _) = two_valid_selections(&catalogue)?;
    let harness = ReplayHarness::start("op_replay_100").await?;
    let operation = authorize(&harness, OWNER, 20).await?;
    let first = first_save(&harness, &operation, &selection).await?;
    let command = operation.command(&selection, None);
    let mutate = harness.runtime.mutate_language_profile();

    let mut joins = Vec::with_capacity(CONCURRENT_RETRIES);
    for _ in 0..CONCURRENT_RETRIES {
        let mutate = mutate.clone();
        let command = command.clone();
        joins.push(tokio::spawn(async move { mutate.mutate(command).await }));
    }

    let mut accepted = Vec::with_capacity(CONCURRENT_RETRIES);
    for handle in joins {
        let result = handle.await.context("join concurrent exact retry")??;
        assert_accepted_replay(&result, &first)?;
        match result {
            MutateLanguageProfileResult::Accepted { profile, .. } => {
                accepted.push(profile);
            }
            MutateLanguageProfileResult::Unchanged { profile, .. } => {
                bail!(
                    "concurrent exact retry must not be unchanged, version {}",
                    profile.version().get()
                )
            }
        }
    }
    ensure!(
        accepted.len() == CONCURRENT_RETRIES,
        "expected {CONCURRENT_RETRIES} logical results, got {}",
        accepted.len()
    );
    ensure!(
        language_set_count(&harness.profile, OWNER).await? == 1,
        "100 concurrent exact retries must create at most one LanguageSet version"
    );
    let current = harness
        .runtime
        .read_language_profile()
        .read(OWNER)
        .await
        .context("read profile after concurrent retries")?;
    ensure!(current.version().get() == 1);
    ensure!(profile_selection(&current) == selection);
    harness.cleanup().await
}
