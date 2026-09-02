//! Sequential LanguageSet PostgreSQL acceptance for AC-US2-001/002 (T112).
//!
//! Fixture family `profile/sequential-10000` (data-model Fixture Map; quickstart §5):
//! 10,000 sequential distinct valid changed saves produce exact versions `1..=10_000`
//! with one profile head and one active version; 100 unchanged saves add no row.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail, ensure};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use api_runtime::config::database::SchemaScopedPoolSet;
use api_runtime::config::settings::RuntimeSettings;
use language_profile::application::{
    AuthorizeProfileOperationCommand, MutateLanguageProfileCommand, MutateLanguageProfileResult,
    OnboardingSessionId, ProfileCorrelationId, ProfileOperationId, ScreenDocumentId,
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

const CHANGED_SAVES: usize = 10_000;
const UNCHANGED_SAVES: usize = 100;
const CATALOGUE_DIR: &str = "profile/role-invariants";
const OWNER: ProductUserId = ProductUserId::from_bytes(uuid_v4(0x0112, 0x00));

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

struct SequentialHarness {
    _environment: PostgresTestEnv,
    database: IsolatedDatabase,
    profile: PgPool,
    runtime: ProfileRuntime,
}

impl SequentialHarness {
    async fn start(prefix: &str) -> Result<Self> {
        let environment = PostgresTestEnv::start().await?;
        let database = environment.create_isolated_database(prefix).await?;
        run_reviewed_migrations(&MigrationConnection::new(database.database_url())).await?;
        let admin = database.connect_pool().await?;
        sqlx::raw_sql(sqlx::AssertSqlSafe(
            "CREATE ROLE profile_sequential_profile LOGIN PASSWORD 'synthetic_t112_password'
                IN ROLE lewo_language_profile;
             GRANT CONNECT ON DATABASE CURRENT_DATABASE_PLACEHOLDER TO profile_sequential_profile"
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
            .context("publish sequential-change catalogue")?;

        let mut profile_url = Url::parse(&database.database_url())?;
        let _ = profile_url.set_username("profile_sequential_profile");
        let _ = profile_url.set_password(Some("synthetic_t112_password"));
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
        "generated sequential selections must be distinct"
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

async fn authorize_and_mutate(
    harness: &SequentialHarness,
    index: u32,
    selection: &Selection,
    observed_version: Option<u32>,
) -> Result<MutateLanguageProfileResult> {
    let operation_id = ProfileOperationId::from_bytes(uuid_v4(index, 0x01));
    let document_id = ScreenDocumentId::from_bytes(uuid_v4(index, 0x02));
    let session_id = OnboardingSessionId::from_bytes(uuid_v4(index, 0x03));
    let correlation_id = ProfileCorrelationId::from_bytes(uuid_v4(index, 0x04));
    harness
        .runtime
        .authorize_profile_operation()
        .authorize(AuthorizeProfileOperationCommand::new(
            OWNER,
            operation_id,
            session_id,
            document_id,
            correlation_id,
        ))
        .await
        .with_context(|| format!("authorize operation {index}"))?;
    harness
        .runtime
        .mutate_language_profile()
        .mutate(MutateLanguageProfileCommand::new(
            OWNER,
            operation_id,
            session_id,
            document_id,
            correlation_id,
            observed_version,
            selection.native,
            selection.learning,
            selection.targets.clone(),
        ))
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

#[test]
fn profile_postgres_sequential_family_materializes_ten_thousand_distinct_valid_changes()
-> Result<()> {
    let catalogue = load_catalogue()?;
    let selections = distinct_changed_selections(&catalogue, CHANGED_SAVES)?;
    ensure!(
        selections.len() == CHANGED_SAVES,
        "expected {CHANGED_SAVES} distinct valid changes"
    );
    for window in selections.windows(2) {
        ensure!(
            window[0] != window[1],
            "consecutive changed saves must differ"
        );
    }
    Ok(())
}

#[tokio::test]
async fn profile_postgres_ten_thousand_sequential_distinct_changes_produce_versions_one_through_ten_thousand()
-> Result<()> {
    let catalogue = load_catalogue()?;
    let selections = distinct_changed_selections(&catalogue, CHANGED_SAVES)?;
    let harness = SequentialHarness::start("profile_seq_10000").await?;
    let mut previous: Option<Selection> = None;
    for (index, selection) in selections.iter().enumerate() {
        if let Some(prior) = previous.as_ref() {
            ensure!(
                prior != selection,
                "save {} must be a distinct change",
                index + 1
            );
        }
        let observed = if index == 0 {
            None
        } else {
            Some(u32::try_from(index).context("changed-save index fits u32")?)
        };
        let expected_version = u64::try_from(index + 1).context("expected version fits u64")?;
        let result = authorize_and_mutate(
            &harness,
            u32::try_from(index + 1).context("operation index fits u32")?,
            selection,
            observed,
        )
        .await?;
        match result {
            MutateLanguageProfileResult::Accepted {
                profile,
                created_first_language_set,
                ..
            } => {
                ensure!(
                    created_first_language_set == (index == 0),
                    "save {}: createdFirstLanguageSet={created_first_language_set}",
                    index + 1
                );
                ensure!(
                    profile.version().get() == expected_version,
                    "save {}: expected version {expected_version}, got {}",
                    index + 1,
                    profile.version().get()
                );
            }
            MutateLanguageProfileResult::Unchanged { profile, .. } => {
                bail!(
                    "save {}: expected accepted change, got unchanged version {}",
                    index + 1,
                    profile.version().get()
                );
            }
        }
        previous = Some(selection.clone());
    }

    let (heads, active_version, versions, active_pointers) =
        stored_versions(&harness.profile).await?;
    ensure!(heads == 1, "expected one profile head, got {heads}");
    ensure!(
        active_pointers == 1,
        "expected exactly one active LanguageSet pointer, got {active_pointers}"
    );
    ensure!(
        active_version == i64::try_from(CHANGED_SAVES).expect("10_000 fits i64"),
        "active version {active_version} != {CHANGED_SAVES}"
    );
    let expected: Vec<i64> = (1..=i64::try_from(CHANGED_SAVES).expect("10_000 fits i64")).collect();
    ensure!(
        versions == expected,
        "stored versions must be the exact contiguous sequence 1..={CHANGED_SAVES}"
    );
    let read = harness
        .runtime
        .read_language_profile()
        .read(OWNER)
        .await
        .context("read active profile after sequential changes")?;
    ensure!(
        read.version().get() == u64::try_from(CHANGED_SAVES).expect("10_000 fits u64"),
        "read path must expose active version {CHANGED_SAVES}"
    );
    harness.cleanup().await
}

#[tokio::test]
async fn profile_postgres_one_hundred_unchanged_saves_create_zero_new_versions() -> Result<()> {
    let catalogue = load_catalogue()?;
    let selections = distinct_changed_selections(&catalogue, 1)?;
    let selection = &selections[0];
    let harness = SequentialHarness::start("profile_seq_unchanged").await?;
    let first = authorize_and_mutate(&harness, 1, selection, None).await?;
    match first {
        MutateLanguageProfileResult::Accepted { profile, .. } => {
            ensure!(profile.version().get() == 1, "first save must be version 1");
        }
        MutateLanguageProfileResult::Unchanged { .. } => {
            bail!("first save must accept a new LanguageSet");
        }
    }
    let (_, _, versions_after_first, _) = stored_versions(&harness.profile).await?;
    ensure!(
        versions_after_first == vec![1],
        "first save must store exactly version 1"
    );

    for retry in 0..UNCHANGED_SAVES {
        let index = u32::try_from(retry + 2).context("unchanged save index fits u32")?;
        let result = authorize_and_mutate(&harness, index, selection, Some(1)).await?;
        match result {
            MutateLanguageProfileResult::Unchanged { profile, .. } => {
                ensure!(
                    profile.version().get() == 1,
                    "unchanged save {} rotated the active version",
                    retry + 1
                );
            }
            MutateLanguageProfileResult::Accepted { profile, .. } => {
                bail!(
                    "unchanged save {} created version {}",
                    retry + 1,
                    profile.version().get()
                );
            }
        }
    }

    let (heads, active_version, versions, active_pointers) =
        stored_versions(&harness.profile).await?;
    ensure!(heads == 1, "unchanged saves must not create another head");
    ensure!(
        active_pointers == 1,
        "unchanged saves must keep one active set"
    );
    ensure!(active_version == 1, "unchanged saves must keep version 1");
    ensure!(
        versions == vec![1],
        "100 unchanged saves must add zero LanguageSet rows, got {versions:?}"
    );
    harness.cleanup().await
}
