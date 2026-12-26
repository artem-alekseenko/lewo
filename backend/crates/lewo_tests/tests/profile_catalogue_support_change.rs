//! Catalogue support-change PostgreSQL acceptance for AC-US2-004 / FR-LS-012 (T117).
//!
//! Fixture family `catalogue/support-change` (data-model Fixture Map): a stored
//! `LanguageSet` version remains immutable when current support annotations change.
//! Reads project current catalogue support; a new save must replace or remove the
//! unsupported option without rewriting the prior version row.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail, ensure};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use api_runtime::config::database::SchemaScopedPoolSet;
use api_runtime::config::settings::RuntimeSettings;
use language_profile::application::import_catalogue::ImportCatalogueResult;
use language_profile::application::ports::catalogue_repository::CataloguePublicationResult;
use language_profile::application::{
    AuthorizeProfileOperationCommand, CurrentSupportStatus, MutateLanguageProfileCommand,
    MutateLanguageProfileError, MutateLanguageProfileResult, OnboardingSessionId,
    ProfileCorrelationId, ProfileMutationRejection, ProfileOperationId, ScreenDocumentId,
};
use language_profile::domain::catalogue::{
    CatalogueInput, LanguageOptionId, LanguageOptionInput, ValidatedCatalogue,
};
use language_profile::domain::language_set::{LanguageSet, LanguageSetVersion};
use language_profile::interface::catalogue_runtime::CatalogueRuntime;
use language_profile::interface::catalogue_source::{approved_source_bytes, parse_source_bytes};
use language_profile::interface::profile_runtime::ProfileRuntime;
use serde::Deserialize;
use shared_kernel::{ProductUserId, ServerClock, ServerInstant};
use sqlx::PgPool;
use test_support::{
    FixtureLoader, IsolatedDatabase, PostgresTestEnv, lewo_test_fixtures_root,
    runtime_settings_fixture,
};
use url::Url;

const FAMILY_DIR: &str = "catalogue/support-change";
const BOOTSTRAP_V1: &[u8] = include_bytes!("../fixtures/catalogue/bootstrap-v1.json");
const OWNER: ProductUserId = ProductUserId::from_bytes(uuid_v4(0x0117, 0x00));

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FamilyManifest {
    catalogue_v1: String,
    catalogue_v2: String,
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
struct ExpectedAfterSupportChange {
    version: u64,
    accepted_catalog_version: u64,
    native_support_status: String,
    learning_support_status: String,
    target_support_statuses: Vec<String>,
    unsupported_target_localized_name_key: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CasesFixture {
    stored_selection: RoleSelection,
    still_unsupported_change: RoleSelection,
    replacement_selection: RoleSelection,
    expected_after_support_change: ExpectedAfterSupportChange,
}

struct Family {
    v1: ValidatedCatalogue,
    v2: ValidatedCatalogue,
    cases: CasesFixture,
}

impl Family {
    fn load() -> Result<Self> {
        let loader = FixtureLoader::from_repo_root()?;
        let root = lewo_test_fixtures_root();
        let manifest: FamilyManifest = loader
            .read_json(root, &format!("{FAMILY_DIR}/manifest.json"))
            .context("read support-change manifest")?;
        let v1 = load_catalogue(&loader, root, &manifest.catalogue_v1)?;
        let v2 = load_catalogue(&loader, root, &manifest.catalogue_v2)?;
        let cases: CasesFixture = loader
            .read_json(root, &format!("{FAMILY_DIR}/{}", manifest.cases))
            .context("read support-change cases")?;
        Ok(Self { v1, v2, cases })
    }
}

fn load_catalogue(
    loader: &FixtureLoader,
    root: &str,
    file_name: &str,
) -> Result<ValidatedCatalogue> {
    let fixture: CatalogueFixture = loader
        .read_json(root, &format!("{FAMILY_DIR}/{file_name}"))
        .with_context(|| format!("read {file_name}"))?;
    let input = CatalogueInput {
        schema_version: fixture.schema_version,
        catalogue_version: fixture.catalogue_version,
        content_digest: String::new(),
        options: fixture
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

struct SupportChangeHarness {
    _environment: PostgresTestEnv,
    database: IsolatedDatabase,
    admin: PgPool,
    profile: PgPool,
    runtime: ProfileRuntime,
}

impl SupportChangeHarness {
    async fn start(prefix: &str, initial: &ValidatedCatalogue) -> Result<Self> {
        let environment = PostgresTestEnv::start().await?;
        let database = environment.create_isolated_database(prefix).await?;
        run_reviewed_migrations(&MigrationConnection::new(database.database_url())).await?;
        let admin = database.connect_pool().await?;
        sqlx::raw_sql(sqlx::AssertSqlSafe(
            "CREATE ROLE profile_support_change_profile LOGIN PASSWORD 'synthetic_t117_password'
                IN ROLE lewo_language_profile;
             GRANT CONNECT ON DATABASE CURRENT_DATABASE_PLACEHOLDER TO profile_support_change_profile"
                .replace(
                    "CURRENT_DATABASE_PLACEHOLDER",
                    &format!("\"{}\"", database.name()),
                ),
        ))
        .execute(&admin)
        .await?;

        CatalogueRuntime::new(admin.clone())
            .repository()
            .publish(initial)
            .await
            .context("publish the initial catalogue")?;

        let mut profile_url = Url::parse(&database.database_url())?;
        let _ = profile_url.set_username("profile_support_change_profile");
        let _ = profile_url.set_password(Some("synthetic_t117_password"));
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
        Ok(Self {
            _environment: environment,
            database,
            admin,
            profile,
            runtime,
        })
    }

    async fn publish_v2(&self, family: &Family) -> Result<()> {
        let result = CatalogueRuntime::new(self.admin.clone())
            .repository()
            .publish(&family.v2)
            .await
            .context("publish support-change catalogue v2")?;
        ensure!(
            result == CataloguePublicationResult::Published,
            "catalogue v2 must become the active snapshot, got {result:?}"
        );
        Ok(())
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

fn owner_uuid_text() -> String {
    uuid_text(OWNER.as_bytes())
}

fn parse_option_id(value: &str) -> Result<LanguageOptionId> {
    LanguageOptionId::parse(value).map_err(|error| anyhow::anyhow!("{error}"))
}

fn parse_support_status(value: &str) -> Result<CurrentSupportStatus> {
    match value {
        "supported" => Ok(CurrentSupportStatus::Supported),
        "unsupported_for_new_selection" => Ok(CurrentSupportStatus::UnsupportedForNewSelection),
        other => bail!("unknown support status {other}"),
    }
}

fn selection_ids(
    selection: &RoleSelection,
) -> Result<(LanguageOptionId, LanguageOptionId, Vec<LanguageOptionId>)> {
    Ok((
        parse_option_id(&selection.native_option_id)?,
        parse_option_id(&selection.learning_option_id)?,
        selection
            .target_option_ids
            .iter()
            .map(|value| parse_option_id(value))
            .collect::<Result<Vec<_>>>()?,
    ))
}

async fn authorize_and_mutate(
    harness: &SupportChangeHarness,
    index: u32,
    selection: &RoleSelection,
    observed_version: Option<u32>,
) -> Result<std::result::Result<MutateLanguageProfileResult, MutateLanguageProfileError>> {
    let (native, learning, targets) = selection_ids(selection)?;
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
    Ok(harness
        .runtime
        .mutate_language_profile()
        .mutate(MutateLanguageProfileCommand::new(
            OWNER,
            operation_id,
            session_id,
            document_id,
            correlation_id,
            observed_version,
            native,
            learning,
            targets,
        ))
        .await)
}

async fn first_accepted_save(
    harness: &SupportChangeHarness,
    selection: &RoleSelection,
) -> Result<language_profile::application::ActiveLanguageProfile> {
    match authorize_and_mutate(harness, 1, selection, None).await? {
        Ok(MutateLanguageProfileResult::Accepted {
            profile,
            created_first_language_set,
            ..
        }) => {
            ensure!(
                created_first_language_set,
                "first save must create LanguageSet version 1"
            );
            ensure!(profile.version().get() == 1, "first save must be version 1");
            Ok(profile)
        }
        Ok(MutateLanguageProfileResult::Unchanged { profile, .. }) => {
            bail!(
                "first save must be accepted, got unchanged version {}",
                profile.version().get()
            )
        }
        Err(error) => bail!("first save failed: {error:?}"),
    }
}

async fn language_set_bytes(pool: &PgPool, language_set_id: &str) -> Result<String> {
    Ok(sqlx::query_scalar(
        "SELECT pg_catalog.row_to_json(row_value)::text
           FROM (
               SELECT language_set_id, product_user_id, version, native_option_id,
                      learning_option_id, catalogue_version, normalization_rule_version,
                      accepted_operation_id, created_at
                 FROM language_profile.language_sets
                WHERE language_set_id = $1::uuid
           ) AS row_value",
    )
    .bind(language_set_id)
    .fetch_one(pool)
    .await?)
}

async fn language_set_target_bytes(pool: &PgPool, language_set_id: &str) -> Result<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT pg_catalog.row_to_json(row_value)::text
           FROM (
               SELECT language_set_id, target_option_id
                 FROM language_profile.language_set_targets
                WHERE language_set_id = $1::uuid
                ORDER BY target_option_id
           ) AS row_value",
    )
    .bind(language_set_id)
    .fetch_all(pool)
    .await?)
}

async fn stored_option_bytes(pool: &PgPool, version: i64, id: LanguageOptionId) -> Result<String> {
    Ok(sqlx::query_scalar(
        "SELECT pg_catalog.row_to_json(row_value)::text
           FROM (
               SELECT catalogue_version, language_option_id, language_subtag, script_subtag,
                      region_subtag, bcp47_tag, direction, native_supported,
                      learning_supported, target_supported, requires_script_selection,
                      localized_name_key, autonym_nfc
                 FROM language_profile.language_option_revisions
                WHERE catalogue_version = $1 AND language_option_id = $2::uuid
           ) AS row_value",
    )
    .bind(version)
    .bind(id.canonical())
    .fetch_one(pool)
    .await?)
}

async fn active_head(pool: &PgPool) -> Result<(i64, String)> {
    let owner = owner_uuid_text();
    let active_version: i64 = sqlx::query_scalar(
        "SELECT active_version
           FROM language_profile.language_profiles
          WHERE product_user_id = $1::uuid",
    )
    .bind(&owner)
    .fetch_one(pool)
    .await?;
    let active_set: String = sqlx::query_scalar(
        "SELECT active_language_set_id::text
           FROM language_profile.language_profiles
          WHERE product_user_id = $1::uuid",
    )
    .bind(&owner)
    .fetch_one(pool)
    .await?;
    Ok((active_version, active_set))
}

fn language_set_id_text(profile: &language_profile::application::ActiveLanguageProfile) -> String {
    uuid_text(&profile.language_set_id().as_bytes())
}

#[test]
fn profile_postgres_support_change_fixtures_keep_stable_option_identity() -> Result<()> {
    let family = Family::load()?;
    ensure!(family.v1.catalogue_version().get() == 1);
    ensure!(family.v2.catalogue_version().get() == 2);
    ensure!(
        family.v1.options().len() == family.v2.options().len(),
        "support-change fixtures must evolve the same option set"
    );
    for (before, after) in family.v1.options().iter().zip(family.v2.options()) {
        ensure!(before.language_option_id() == after.language_option_id());
        ensure!(before.identity() == after.identity());
    }

    let (native, learning, targets) = selection_ids(&family.cases.stored_selection)?;
    let stored = LanguageSet::try_accept(
        LanguageSetVersion::FIRST,
        &family.v1,
        native,
        learning,
        targets.iter().copied(),
    )
    .context("stored selection must be valid against catalogue v1")?;
    ensure!(stored.version().get() == 1);
    ensure!(stored.catalogue_version().get() == 1);

    let stored_target = stored.target_option_ids()[0];
    let v1_target = family
        .v1
        .options()
        .iter()
        .find(|option| option.language_option_id() == stored_target)
        .context("v1 stored target")?;
    let v2_target = family
        .v2
        .options()
        .iter()
        .find(|option| option.language_option_id() == stored_target)
        .context("v2 stored target")?;
    ensure!(v1_target.role_support().target());
    ensure!(!v2_target.role_support().target());
    ensure!(
        LanguageSet::try_accept(
            LanguageSetVersion::FIRST,
            &family.v2,
            native,
            learning,
            targets.iter().copied(),
        )
        .is_err(),
        "stored selection must be invalid for new saves against catalogue v2"
    );
    let (changed_native, changed_learning, changed_targets) =
        selection_ids(&family.cases.still_unsupported_change)?;
    ensure!(
        LanguageSet::try_accept(
            LanguageSetVersion::FIRST.next()?,
            &family.v2,
            changed_native,
            changed_learning,
            changed_targets.iter().copied(),
        )
        .is_err(),
        "a changed save that keeps the unsupported option must be rejected by v2"
    );

    let (rep_native, rep_learning, rep_targets) =
        selection_ids(&family.cases.replacement_selection)?;
    LanguageSet::try_accept(
        LanguageSetVersion::FIRST.next()?,
        &family.v2,
        rep_native,
        rep_learning,
        rep_targets.iter().copied(),
    )
    .context("replacement selection must be valid against catalogue v2")?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_catalogue_support_change_does_not_rewrite_stored_language_set()
-> Result<()> {
    let family = Family::load()?;
    let harness = SupportChangeHarness::start("profile_support_change_read", &family.v1).await?;
    let profile = first_accepted_save(&harness, &family.cases.stored_selection).await?;
    let language_set_id = language_set_id_text(&profile);
    let set_before = language_set_bytes(&harness.profile, &language_set_id).await?;
    let targets_before = language_set_target_bytes(&harness.profile, &language_set_id).await?;
    let (native, _, targets) = selection_ids(&family.cases.stored_selection)?;
    let stored_target = targets[0];
    let option_v1_before = stored_option_bytes(&harness.admin, 1, stored_target).await?;
    let (active_version_before, active_set_before) = active_head(&harness.profile).await?;
    ensure!(active_version_before == 1);
    ensure!(active_set_before == language_set_id);

    harness.publish_v2(&family).await?;

    ensure!(language_set_bytes(&harness.profile, &language_set_id).await? == set_before);
    ensure!(language_set_target_bytes(&harness.profile, &language_set_id).await? == targets_before);
    ensure!(stored_option_bytes(&harness.admin, 1, stored_target).await? == option_v1_before);
    let (active_version_after, active_set_after) = active_head(&harness.profile).await?;
    ensure!(
        active_version_after == 1,
        "catalogue support change must not advance the stored LanguageSet version"
    );
    ensure!(active_set_after == language_set_id);

    let read = harness
        .runtime
        .read_language_profile()
        .read(OWNER)
        .await
        .context("read profile after catalogue support change")?;
    let expected = &family.cases.expected_after_support_change;
    ensure!(read.version().get() == expected.version);
    ensure!(read.accepted_catalogue_version().get() == expected.accepted_catalog_version);
    ensure!(read.language_set_id() == profile.language_set_id());
    ensure!(read.native_language().option_id() == native);
    ensure!(
        read.native_language().support_status()
            == parse_support_status(&expected.native_support_status)?
    );
    ensure!(
        read.learning_language().support_status()
            == parse_support_status(&expected.learning_support_status)?
    );
    ensure!(read.target_languages().len() == expected.target_support_statuses.len());
    ensure!(read.target_languages()[0].option_id() == stored_target);
    ensure!(
        read.target_languages()[0].support_status()
            == parse_support_status(&expected.target_support_statuses[0])?
    );
    ensure!(
        read.target_languages()[0].localized_name_key()
            == expected.unsupported_target_localized_name_key,
        "read must project current catalogue metadata without rewriting stored IDs"
    );
    harness.cleanup().await
}

#[tokio::test]
async fn profile_postgres_new_save_replaces_unsupported_option_without_rewriting_prior_version()
-> Result<()> {
    let family = Family::load()?;
    let harness = SupportChangeHarness::start("profile_support_change_mutate", &family.v1).await?;
    let first = first_accepted_save(&harness, &family.cases.stored_selection).await?;
    let language_set_id = language_set_id_text(&first);
    let set_before = language_set_bytes(&harness.profile, &language_set_id).await?;
    let targets_before = language_set_target_bytes(&harness.profile, &language_set_id).await?;
    harness.publish_v2(&family).await?;

    match authorize_and_mutate(&harness, 2, &family.cases.stored_selection, Some(1)).await? {
        Ok(MutateLanguageProfileResult::Unchanged { profile, .. }) => {
            ensure!(profile.version().get() == 1);
            ensure!(profile.language_set_id() == first.language_set_id());
            ensure!(
                profile.target_languages()[0].support_status()
                    == CurrentSupportStatus::UnsupportedForNewSelection
            );
        }
        other => bail!("same selection after support change must be unchanged, got {other:?}"),
    }
    ensure!(
        language_set_bytes(&harness.profile, &language_set_id).await? == set_before,
        "unchanged save must not rewrite version 1"
    );
    ensure!(language_set_target_bytes(&harness.profile, &language_set_id).await? == targets_before);

    match authorize_and_mutate(&harness, 3, &family.cases.still_unsupported_change, Some(1)).await?
    {
        Err(MutateLanguageProfileError::ValidationFailed(
            ProfileMutationRejection::UnsupportedLanguage,
        )) => {}
        other => {
            bail!(
                "a changed save that keeps the unsupported option must be rejected, got {other:?}"
            )
        }
    }
    ensure!(
        language_set_bytes(&harness.profile, &language_set_id).await? == set_before,
        "rejected new save must not rewrite version 1"
    );
    ensure!(language_set_target_bytes(&harness.profile, &language_set_id).await? == targets_before);

    match authorize_and_mutate(&harness, 4, &family.cases.replacement_selection, Some(1)).await? {
        Ok(MutateLanguageProfileResult::Accepted {
            profile,
            created_first_language_set,
            ..
        }) => {
            ensure!(
                !created_first_language_set,
                "replacement save must not recreate the first LanguageSet"
            );
            ensure!(profile.version().get() == 2);
            let (rep_native, _, rep_targets) = selection_ids(&family.cases.replacement_selection)?;
            ensure!(profile.native_language().option_id() == rep_native);
            ensure!(profile.target_languages()[0].option_id() == rep_targets[0]);
            ensure!(
                profile.target_languages()[0].support_status() == CurrentSupportStatus::Supported
            );
        }
        Ok(MutateLanguageProfileResult::Unchanged { profile, .. }) => {
            bail!(
                "replacement save must create version 2, got unchanged {}",
                profile.version().get()
            )
        }
        Err(error) => bail!("replacement save failed: {error:?}"),
    }

    ensure!(
        language_set_bytes(&harness.profile, &language_set_id).await? == set_before,
        "replacement save must leave version 1 row bytes unchanged"
    );
    ensure!(language_set_target_bytes(&harness.profile, &language_set_id).await? == targets_before);
    let (active_version, active_set) = active_head(&harness.profile).await?;
    ensure!(active_version == 2);
    ensure!(active_set != language_set_id);
    let prior = harness
        .runtime
        .read_language_set_version()
        .read(OWNER, first.language_set_id())
        .await
        .context("read the replaced LanguageSet version")?;
    ensure!(prior.language_set_id == first.language_set_id());
    ensure!(prior.version.get() == 1);
    ensure!(prior.bcp47_tags[0] == first.native_language().bcp47_tag());
    let versions: Vec<i64> = sqlx::query_scalar(
        "SELECT version
           FROM language_profile.language_sets
          WHERE product_user_id = $1::uuid
          ORDER BY version",
    )
    .bind(owner_uuid_text())
    .fetch_all(&harness.profile)
    .await?;
    ensure!(
        versions == vec![1, 2],
        "stored versions must remain 1 then 2"
    );
    harness.cleanup().await
}

fn catalogue_from_source(bytes: &[u8]) -> Result<ValidatedCatalogue> {
    let input = parse_source_bytes(bytes).map_err(|error| anyhow::anyhow!("{error}"))?;
    ValidatedCatalogue::try_from_input(input).context("validate catalogue source")
}

fn option_id_by_tag(catalogue: &ValidatedCatalogue, tag: &str) -> Result<String> {
    catalogue
        .options()
        .iter()
        .find(|option| option.bcp47_tag().as_str() == tag)
        .map(|option| option.language_option_id().canonical())
        .with_context(|| format!("option {tag} in the catalogue"))
}

/// The owner's language-set rows, target rows and profile heads that point at an active set.
///
/// Authorizing an operation already creates the owner's profile head with version 0 and no
/// active set, so a refused save leaves that head in place and must not activate a set.
async fn stored_profile_rows(pool: &PgPool) -> Result<(i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT
             (SELECT COUNT(*)::bigint FROM language_profile.language_sets
               WHERE product_user_id = $1::uuid),
             (SELECT COUNT(*)::bigint FROM language_profile.language_set_targets t
                JOIN language_profile.language_sets s USING (language_set_id)
               WHERE s.product_user_id = $1::uuid),
             (SELECT COUNT(*)::bigint FROM language_profile.language_profiles
               WHERE product_user_id = $1::uuid
                 AND (active_version <> 0 OR active_language_set_id IS NOT NULL))",
    )
    .bind(owner_uuid_text())
    .fetch_one(pool)
    .await?)
}

/// FR-003, AC-US1-003, FM-003: after the embedded catalogue replaces version 1 of the
/// fixture, every identifier that version 2 dropped is refused in every role.
#[tokio::test]
async fn profile_postgres_removed_options_are_refused_after_embedded_catalogue() -> Result<()> {
    let bootstrap = catalogue_from_source(BOOTSTRAP_V1)?;
    let embedded = catalogue_from_source(approved_source_bytes())?;
    let harness = SupportChangeHarness::start("profile_removed_options", &bootstrap).await?;
    let result = CatalogueRuntime::new(harness.admin.clone())
        .import_approved()
        .await
        .context("publish the embedded catalogue")?;
    ensure!(
        matches!(
            result,
            ImportCatalogueResult::Published { catalogue_version }
                if catalogue_version.get() == 2
        ),
        "the embedded catalogue must become version 2, got {result:?}"
    );

    let removed: Vec<String> = bootstrap
        .options()
        .iter()
        .filter(|option| {
            !embedded
                .options()
                .iter()
                .any(|kept| kept.language_option_id() == option.language_option_id())
        })
        .map(|option| option.language_option_id().canonical())
        .collect();
    ensure!(
        removed.len() == 9,
        "version 2 must drop nine identifiers, got {}",
        removed.len()
    );

    let en = option_id_by_tag(&embedded, "en")?;
    let ru = option_id_by_tag(&embedded, "ru")?;
    let sr_latn = option_id_by_tag(&embedded, "sr-Latn")?;
    let mut index = 0x0300;
    for id in &removed {
        let attempts = [
            ("native", id.clone(), ru.clone(), vec![sr_latn.clone()]),
            ("learning", en.clone(), id.clone(), vec![sr_latn.clone()]),
            ("target", en.clone(), ru.clone(), vec![id.clone()]),
        ];
        for (role, native, learning, targets) in attempts {
            index += 1;
            let selection = RoleSelection {
                native_option_id: native,
                learning_option_id: learning,
                target_option_ids: targets,
            };
            match authorize_and_mutate(&harness, index, &selection, None).await? {
                Err(MutateLanguageProfileError::ValidationFailed(
                    ProfileMutationRejection::UnsupportedLanguage,
                )) => {}
                other => bail!("removed option {id} as {role} must be refused, got {other:?}"),
            }
            ensure!(
                stored_profile_rows(&harness.admin).await? == (0, 0, 0),
                "refused option {id} as {role} must store nothing"
            );
        }
    }

    let accepted = RoleSelection {
        native_option_id: en,
        learning_option_id: ru,
        target_option_ids: vec![sr_latn],
    };
    match authorize_and_mutate(&harness, index + 1, &accepted, None).await? {
        Ok(MutateLanguageProfileResult::Accepted { profile, .. }) => {
            ensure!(profile.version().get() == 1);
            ensure!(profile.accepted_catalogue_version().get() == 2);
        }
        other => bail!("en, ru and sr-Latn must be accepted, got {other:?}"),
    }
    ensure!(stored_profile_rows(&harness.admin).await? == (1, 1, 1));
    harness.cleanup().await
}
