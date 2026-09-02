//! Two-client LanguageSet race acceptance for AC-US2-003 (T113).
//!
//! Fixture family `profile/two-client-race-1000` (data-model Fixture Map):
//! 1,000 races from one shared observed base version. Each race submits two
//! distinct valid changes concurrently through operation-then-head locking.
//! Exactly one distinct mutation commits; the other is
//! `language_set_version_conflict`. Stored sets remain domain-valid (RISK-004).

use std::collections::HashSet;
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
use language_profile::domain::language_set::{
    LanguageSet, LanguageSetVersion, MAX_TARGET_LANGUAGES,
};
use language_profile::interface::catalogue_runtime::CatalogueRuntime;
use language_profile::interface::profile_runtime::ProfileRuntime;
use serde::Deserialize;
use shared_kernel::{ProductUserId, ServerClock, ServerInstant};
use sqlx::PgPool;
use test_support::{
    FixtureLoader, IsolatedDatabase, PostgresTestEnv, lewo_test_fixtures_root,
    runtime_settings_fixture,
};
use url::Url;

const RACE_COUNT: usize = 1_000;
const CATALOGUE_DIR: &str = "profile/role-invariants";
const OWNER: ProductUserId = ProductUserId::from_bytes(uuid_v4(0x0113, 0x00));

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

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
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

struct RaceHarness {
    _environment: PostgresTestEnv,
    database: IsolatedDatabase,
    profile: PgPool,
    runtime: ProfileRuntime,
}

impl RaceHarness {
    async fn start(prefix: &str) -> Result<Self> {
        let environment = PostgresTestEnv::start().await?;
        let database = environment.create_isolated_database(prefix).await?;
        run_reviewed_migrations(&MigrationConnection::new(database.database_url())).await?;
        let admin = database.connect_pool().await?;
        sqlx::raw_sql(sqlx::AssertSqlSafe(
            "CREATE ROLE profile_race_profile LOGIN PASSWORD 'synthetic_t113_password'
                IN ROLE lewo_language_profile;
             GRANT CONNECT ON DATABASE CURRENT_DATABASE_PLACEHOLDER TO profile_race_profile"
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
            .context("publish two-client-race catalogue")?;

        let mut profile_url = Url::parse(&database.database_url())?;
        let _ = profile_url.set_username("profile_race_profile");
        let _ = profile_url.set_password(Some("synthetic_t113_password"));
        let mut settings_source = runtime_settings_fixture();
        settings_source.insert(
            "LEWO_DATABASE_LANGUAGE_PROFILE_URL",
            profile_url.to_string(),
        );
        let settings = RuntimeSettings::load(&settings_source)?;
        let pools = SchemaScopedPoolSet::from_settings(&settings)?;
        let profile = pools.language_profile.pool().clone();
        sqlx::query("SELECT 1").execute(&profile).await?;

        let runtime = ProfileRuntime::new(profile.clone(), vec![0x5a; 32], Arc::new(WallClock))
            .context("construct profile runtime")?;
        admin.close().await;
        Ok(Self {
            _environment: environment,
            database,
            profile,
            runtime,
        })
    }

    async fn cleanup(self) -> Result<()> {
        self.profile.close().await;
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

fn owner_uuid_text() -> String {
    uuid_text(OWNER.as_bytes())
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

fn distinct_changed_selections(
    catalogue: &ValidatedCatalogue,
    count: usize,
) -> Result<Vec<Selection>> {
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
        !learnings.is_empty() && !target_pool.is_empty(),
        "catalogue must include learning- and target-capable options besides native"
    );

    let mut selections = Vec::with_capacity(count);
    'outer: for learning in learnings {
        for cardinality in 1..=MAX_TARGET_LANGUAGES {
            let mut combo = Vec::with_capacity(cardinality);
            if !visit_combinations(&target_pool, cardinality, 0, &mut combo, &mut |targets| {
                match LanguageSet::try_accept(
                    LanguageSetVersion::FIRST,
                    catalogue,
                    native,
                    learning,
                    targets.iter().copied(),
                ) {
                    Ok(accepted) => {
                        selections.push(Selection {
                            native: accepted.native_option_id(),
                            learning: accepted.learning_option_id(),
                            targets: accepted.target_option_ids().to_vec(),
                        });
                        selections.len() < count
                    }
                    Err(_) => true,
                }
            }) {
                break 'outer;
            }
        }
    }
    ensure!(
        selections.len() == count,
        "catalogue produced {} distinct valid LanguageSets; need {count}",
        selections.len()
    );
    let unique: HashSet<&Selection> = selections.iter().collect();
    ensure!(
        unique.len() == selections.len(),
        "generated race selections must be distinct"
    );
    Ok(selections)
}

/// Returns `false` when a visitor requested stop.
fn visit_combinations<T: Copy>(
    items: &[T],
    cardinality: usize,
    start: usize,
    current: &mut Vec<T>,
    visit: &mut dyn FnMut(&[T]) -> bool,
) -> bool {
    if current.len() == cardinality {
        return visit(current);
    }
    let remaining = cardinality - current.len();
    if items.len().saturating_sub(start) < remaining {
        return true;
    }
    let last_start = items.len() - remaining;
    for index in start..=last_start {
        current.push(items[index]);
        if !visit_combinations(items, cardinality, index + 1, current, visit) {
            return false;
        }
        current.pop();
    }
    true
}

fn racers_from_base<'a>(
    pool: &'a [Selection],
    current: &Selection,
) -> Result<(&'a Selection, &'a Selection)> {
    let mut racers = pool.iter().filter(|selection| *selection != current);
    let first = racers
        .next()
        .context("need two distinct valid changes besides the current base")?;
    let second = racers
        .next()
        .context("need two distinct valid changes besides the current base")?;
    ensure!(
        first != second,
        "raced mutations must be distinct from each other"
    );
    Ok((first, second))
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

fn assert_role_invariants(
    catalogue: &ValidatedCatalogue,
    selection: &Selection,
    version: u64,
) -> Result<()> {
    ensure!(
        !selection.targets.contains(&selection.native),
        "RISK-004: native must not appear among stored targets"
    );
    let unique_targets: HashSet<_> = selection.targets.iter().copied().collect();
    ensure!(
        unique_targets.len() == selection.targets.len(),
        "RISK-004: stored targets must not contain duplicates"
    );
    ensure!(
        (1..=MAX_TARGET_LANGUAGES).contains(&selection.targets.len()),
        "RISK-004: stored target cardinality must be 1..=5"
    );
    LanguageSet::try_accept(
        LanguageSetVersion::new(version).context("stored version must be positive")?,
        catalogue,
        selection.native,
        selection.learning,
        selection.targets.iter().copied(),
    )
    .context("RISK-004: stored LanguageSet must remain domain-valid")?;
    Ok(())
}

struct AuthorizedOperation {
    operation_id: ProfileOperationId,
    document_id: ScreenDocumentId,
    session_id: OnboardingSessionId,
    correlation_id: ProfileCorrelationId,
}

impl AuthorizedOperation {
    fn command(
        &self,
        selection: &Selection,
        observed_version: Option<u32>,
    ) -> MutateLanguageProfileCommand {
        MutateLanguageProfileCommand::new(
            OWNER,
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

async fn authorize(harness: &RaceHarness, index: u32) -> Result<AuthorizedOperation> {
    let operation = AuthorizedOperation {
        operation_id: ProfileOperationId::from_bytes(uuid_v4(index, 0x01)),
        document_id: ScreenDocumentId::from_bytes(uuid_v4(index, 0x02)),
        session_id: OnboardingSessionId::from_bytes(uuid_v4(index, 0x03)),
        correlation_id: ProfileCorrelationId::from_bytes(uuid_v4(index, 0x04)),
    };
    harness
        .runtime
        .authorize_profile_operation()
        .authorize(AuthorizeProfileOperationCommand::new(
            OWNER,
            operation.operation_id,
            operation.session_id,
            operation.document_id,
            operation.correlation_id,
        ))
        .await
        .with_context(|| format!("authorize operation {index}"))?;
    Ok(operation)
}

async fn authorize_and_mutate(
    harness: &RaceHarness,
    index: u32,
    selection: &Selection,
    observed_version: Option<u32>,
) -> Result<MutateLanguageProfileResult> {
    let operation = authorize(harness, index).await?;
    harness
        .runtime
        .mutate_language_profile()
        .mutate(operation.command(selection, observed_version))
        .await
        .with_context(|| format!("mutate operation {index}"))
}

async fn stored_versions(profile: &PgPool) -> Result<(i64, i64, Vec<i64>, i64)> {
    let owner = owner_uuid_text();
    let heads: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint
           FROM language_profile.language_profiles
          WHERE product_user_id = $1::uuid",
    )
    .bind(&owner)
    .fetch_one(profile)
    .await?;
    let active_version: i64 = sqlx::query_scalar(
        "SELECT active_version
           FROM language_profile.language_profiles
          WHERE product_user_id = $1::uuid",
    )
    .bind(&owner)
    .fetch_one(profile)
    .await?;
    let versions: Vec<i64> = sqlx::query_scalar(
        "SELECT version
           FROM language_profile.language_sets
          WHERE product_user_id = $1::uuid
          ORDER BY version",
    )
    .bind(&owner)
    .fetch_all(profile)
    .await?;
    let active_pointers: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint
           FROM language_profile.language_profiles p
           JOIN language_profile.language_sets s
             ON s.language_set_id = p.active_language_set_id
            AND s.product_user_id = p.product_user_id
          WHERE p.product_user_id = $1::uuid",
    )
    .bind(&owner)
    .fetch_one(profile)
    .await?;
    Ok((heads, active_version, versions, active_pointers))
}

async fn operation_conflict_row(
    profile: &PgPool,
    operation_id: ProfileOperationId,
) -> Result<(String, String)> {
    let row: (String, String) = sqlx::query_as(
        "SELECT result_kind, error_code
           FROM language_profile.profile_operations
          WHERE operation_id = $1::uuid",
    )
    .bind(uuid_text(&operation_id.as_bytes()))
    .fetch_one(profile)
    .await?;
    Ok(row)
}

fn classify_racer(
    result: Result<MutateLanguageProfileResult, MutateLanguageProfileError>,
    selection: &Selection,
    expected_version: u64,
) -> Result<bool> {
    match result {
        Ok(MutateLanguageProfileResult::Accepted {
            profile,
            created_first_language_set,
            ..
        }) => {
            ensure!(
                !created_first_language_set,
                "raced change must not recreate the first LanguageSet"
            );
            ensure!(
                profile.version().get() == expected_version,
                "winner version {} != {expected_version}",
                profile.version().get()
            );
            ensure!(
                profile_selection(&profile) == *selection,
                "winner must persist exactly its submitted selection (no silent merge)"
            );
            Ok(true)
        }
        Ok(MutateLanguageProfileResult::Unchanged { profile, .. }) => {
            bail!(
                "raced distinct change returned unchanged version {}",
                profile.version().get()
            );
        }
        Err(MutateLanguageProfileError::LanguageSetVersionConflict { current_version }) => {
            let expected_current = u32::try_from(expected_version).context("version fits u32")?;
            ensure!(
                current_version == Some(expected_current),
                "conflict current_version {current_version:?} != Some({expected_current})"
            );
            Ok(false)
        }
        Err(error) => bail!("unexpected raced mutation error: {error:?}"),
    }
}

#[test]
fn profile_concurrency_family_materializes_two_distinct_valid_changes_from_one_base() -> Result<()>
{
    let catalogue = load_catalogue()?;
    let pool = distinct_changed_selections(&catalogue, 3)?;
    let base = &pool[0];
    let (first, second) = racers_from_base(&pool, base)?;
    ensure!(first != base && second != base);
    ensure!(first != second);
    assert_role_invariants(&catalogue, first, 1)?;
    assert_role_invariants(&catalogue, second, 1)?;
    Ok(())
}

#[tokio::test]
async fn profile_concurrency_one_thousand_two_client_races_from_one_base_yield_one_accept_and_one_language_set_version_conflict()
-> Result<()> {
    let catalogue = load_catalogue()?;
    let pool = distinct_changed_selections(&catalogue, 3)?;
    let harness = RaceHarness::start("profile_race_1000").await?;

    let first_save = authorize_and_mutate(&harness, 0, &pool[0], None).await?;
    let MutateLanguageProfileResult::Accepted { profile, .. } = first_save else {
        bail!("base save must accept version 1");
    };
    ensure!(profile.version().get() == 1, "base save must be version 1");
    let mut current = profile_selection(&profile);
    assert_role_invariants(&catalogue, &current, 1)?;

    for race in 0..RACE_COUNT {
        let observed = u32::try_from(race + 1).context("observed version fits u32")?;
        let expected_version = u64::from(observed) + 1;
        let (left_selection, right_selection) = racers_from_base(&pool, &current)?;
        let left_index = u32::try_from(1 + race * 2).context("left operation index")?;
        let right_index = left_index + 1;
        let left_ids = authorize(&harness, left_index).await?;
        let right_ids = authorize(&harness, right_index).await?;
        let left_command = left_ids.command(left_selection, Some(observed));
        let right_command = right_ids.command(right_selection, Some(observed));

        let mutate_left = harness.runtime.mutate_language_profile();
        let mutate_right = mutate_left.clone();
        let (left_result, right_result) = tokio::join!(
            mutate_left.mutate(left_command),
            mutate_right.mutate(right_command),
        );

        let left_won = classify_racer(left_result, left_selection, expected_version)?;
        let right_won = classify_racer(right_result, right_selection, expected_version)?;
        ensure!(
            left_won != right_won,
            "race {}: expected exactly one accept and one language_set_version_conflict",
            race + 1
        );

        let (winner_selection, loser_operation) = if left_won {
            (left_selection, right_ids.operation_id)
        } else {
            (right_selection, left_ids.operation_id)
        };
        let (result_kind, error_code) =
            operation_conflict_row(&harness.profile, loser_operation).await?;
        ensure!(
            result_kind == "conflict" && error_code == "language_set_version_conflict",
            "race {}: loser must persist language_set_version_conflict, got {result_kind}/{error_code}",
            race + 1
        );

        let read = harness
            .runtime
            .read_language_profile()
            .read(OWNER)
            .await
            .context("read active profile after race")?;
        ensure!(
            read.version().get() == expected_version,
            "race {}: active version {} != {expected_version}",
            race + 1,
            read.version().get()
        );
        current = profile_selection(&read);
        ensure!(
            current == *winner_selection,
            "race {}: active set must equal the single winning client (no last-write-wins mix)",
            race + 1
        );
        assert_role_invariants(&catalogue, &current, expected_version)?;
    }

    let (heads, active_version, versions, active_pointers) =
        stored_versions(&harness.profile).await?;
    ensure!(heads == 1, "expected one profile head, got {heads}");
    ensure!(
        active_pointers == 1,
        "expected exactly one active LanguageSet pointer, got {active_pointers}"
    );
    let expected_active = i64::try_from(RACE_COUNT + 1).expect("1001 fits i64");
    ensure!(
        active_version == expected_active,
        "active version {active_version} != {expected_active}"
    );
    let expected: Vec<i64> = (1..=expected_active).collect();
    ensure!(
        versions == expected,
        "stored versions must be contiguous 1..={expected_active} with no loser row"
    );
    harness.cleanup().await
}
