//! T097 repository-level PostgreSQL regressions.
//!
//! The production module registration is intentionally deferred to T101. Including the
//! exact source file here compiles and exercises T097 without prematurely registering
//! neighboring repositories or crypto modules.

use std::sync::Arc;

use anyhow::{Context, Result};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use language_profile::domain::catalogue::{
    CatalogueInput, LanguageOptionInput, ValidatedCatalogue,
};
use language_profile::domain::language_set::{LanguageSet, LanguageSetVersion};
use shared_kernel::ProductUserId;
use sqlx::PgPool;
use test_support::{IsolatedDatabase, PostgresTestEnv};
use tokio::sync::Barrier;

// Satisfy the production source's `crate::domain` path while compiling the exact T097
// file as part of this integration-test crate.
mod domain {
    pub(crate) mod language_set {
        pub(crate) use language_profile::domain::language_set::LanguageSet;
    }
}

#[path = "../../language_profile/src/infrastructure/repositories/profile_repository.rs"]
#[allow(dead_code)] // T106 mutation session consumes lock/load/replay helpers.
mod profile_repository;

use profile_repository::{NewLanguageSetIds, SqlxProfileRepository, StoreLanguageSetOutcome};

fn uuid_bytes(seed: u8) -> [u8; 16] {
    let mut bytes = [seed; 16];
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    bytes
}

async fn migrate(db: &IsolatedDatabase) -> Result<()> {
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("run reviewed migrations")?;
    Ok(())
}

fn option(id: &str, tag: &str) -> LanguageOptionInput {
    LanguageOptionInput {
        language_option_id: id.to_owned(),
        language_subtag: tag.to_owned(),
        script_subtag: None,
        region_subtag: None,
        bcp47_tag: tag.to_owned(),
        direction: "ltr".to_owned(),
        native_supported: true,
        learning_supported: true,
        target_supported: true,
        requires_script_selection: false,
        localized_name_key: format!("language.{tag}"),
        autonym_nfc: tag.to_owned(),
    }
}

fn catalogue() -> ValidatedCatalogue {
    let input = CatalogueInput {
        schema_version: 1,
        catalogue_version: 1,
        content_digest: String::new(),
        options: vec![
            option("c1000000-0000-4000-8000-000000000001", "en"),
            option("c1000000-0000-4000-8000-000000000002", "fr"),
            option("c1000000-0000-4000-8000-000000000003", "de"),
            option("c1000000-0000-4000-8000-000000000004", "es"),
        ],
    }
    .with_recomputed_digest()
    .expect("catalogue digest");
    ValidatedCatalogue::try_from_input(input).expect("validated catalogue")
}

async fn seed_catalogue(pool: &PgPool, catalogue: &ValidatedCatalogue) -> Result<()> {
    sqlx::query(
        "INSERT INTO language_profile.language_catalogue_versions(
            catalogue_version, status, published_at, content_digest)
         VALUES ($1, 'draft', NULL, $2)",
    )
    .bind(catalogue.catalogue_version().as_i64())
    .bind(catalogue.digest().as_bytes().to_vec())
    .execute(pool)
    .await?;

    for option in catalogue.options() {
        sqlx::query(
            "INSERT INTO language_profile.language_option_revisions(
                catalogue_version, language_option_id, language_subtag, script_subtag,
                region_subtag, bcp47_tag, direction, native_supported,
                learning_supported, target_supported, requires_script_selection,
                localized_name_key, autonym_nfc)
             VALUES ($1, $2::uuid, $3, NULL, NULL, $4, 'ltr', true, true, true,
                     false, $5, $6)",
        )
        .bind(catalogue.catalogue_version().as_i64())
        .bind(option.language_option_id().canonical())
        .bind(option.language_subtag().as_str())
        .bind(option.bcp47_tag().as_str())
        .bind(option.localized_name_key())
        .bind(option.autonym_nfc())
        .execute(pool)
        .await?;
    }

    sqlx::query(
        "UPDATE language_profile.language_catalogue_versions
            SET status = 'active', published_at = clock_timestamp()
          WHERE catalogue_version = $1",
    )
    .bind(catalogue.catalogue_version().as_i64())
    .execute(pool)
    .await?;
    Ok(())
}

fn accepted_set(catalogue: &ValidatedCatalogue, version: u64, target_index: usize) -> LanguageSet {
    LanguageSet::try_accept(
        LanguageSetVersion::new(version).expect("positive version"),
        catalogue,
        catalogue.options()[0].language_option_id(),
        catalogue.options()[1].language_option_id(),
        [catalogue.options()[target_index].language_option_id()],
    )
    .expect("valid language set")
}

#[tokio::test]
async fn profile_postgres_repository_create_or_read_converges_without_rotation() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("profile_repo_binding_race")
        .await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    let repository = Arc::new(SqlxProfileRepository::new(pool.clone()));
    let owner = ProductUserId::from_bytes(uuid_bytes(0x31));
    let barrier = Arc::new(Barrier::new(16));

    let mut tasks = Vec::new();
    for _ in 0..16 {
        let repository = Arc::clone(&repository);
        let barrier = Arc::clone(&barrier);
        tasks.push(tokio::spawn(async move {
            barrier.wait().await;
            repository.create_or_read_head(owner).await
        }));
    }

    let mut binding = None;
    for task in tasks {
        let head = task.await??;
        assert_eq!(head.product_user_id(), owner);
        assert_eq!(head.active_version(), 0);
        assert_eq!(head.active_language_set_id(), None);
        if let Some(expected) = binding {
            assert_eq!(head.account_binding_id(), expected);
        } else {
            binding = Some(head.account_binding_id());
        }
    }

    let retry = repository.create_or_read_head(owner).await?;
    assert_eq!(retry.account_binding_id(), binding.expect("winner binding"));
    let row_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint
           FROM language_profile.language_profiles
          WHERE product_user_id = $1::uuid",
    )
    .bind("31313131-3131-4131-b131-313131313131")
    .fetch_one(&pool)
    .await?;
    assert_eq!(row_count, 1);

    let other = repository
        .create_or_read_head(ProductUserId::from_bytes(uuid_bytes(0x32)))
        .await?;
    assert_ne!(other.account_binding_id(), retry.account_binding_id());

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_repository_inserts_immutable_versions_and_skips_unchanged() -> Result<()>
{
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("profile_repo_immutable")
        .await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    let catalogue = catalogue();
    seed_catalogue(&pool, &catalogue).await?;
    let repository = SqlxProfileRepository::new(pool.clone());
    let owner = ProductUserId::from_bytes(uuid_bytes(0x41));
    let initial_head = repository.create_or_read_head(owner).await?;

    let first = accepted_set(&catalogue, 1, 2);
    let mut transaction = pool.begin().await?;
    let outcome = repository
        .store_immutable_language_set(
            &mut transaction,
            owner,
            NewLanguageSetIds::new(uuid_bytes(0x51), uuid_bytes(0x61)),
            &first,
        )
        .await?;
    let inserted_head = match outcome {
        StoreLanguageSetOutcome::Inserted(head) => head,
        StoreLanguageSetOutcome::Unchanged(_) => panic!("first set must insert"),
    };
    transaction.commit().await?;
    assert_eq!(inserted_head.active_version(), 1);
    assert_eq!(
        inserted_head.account_binding_id(),
        initial_head.account_binding_id()
    );

    let unchanged_candidate = accepted_set(&catalogue, 2, 2);
    let mut transaction = pool.begin().await?;
    let outcome = repository
        .store_immutable_language_set(
            &mut transaction,
            owner,
            NewLanguageSetIds::new(uuid_bytes(0x52), uuid_bytes(0x62)),
            &unchanged_candidate,
        )
        .await?;
    match outcome {
        StoreLanguageSetOutcome::Unchanged(head) => assert_eq!(head.active_version(), 1),
        StoreLanguageSetOutcome::Inserted(_) => panic!("unchanged selection must not insert"),
    }
    transaction.commit().await?;

    let changed = accepted_set(&catalogue, 2, 3);
    let mut transaction = pool.begin().await?;
    let outcome = repository
        .store_immutable_language_set(
            &mut transaction,
            owner,
            NewLanguageSetIds::new(uuid_bytes(0x53), uuid_bytes(0x63)),
            &changed,
        )
        .await?;
    match outcome {
        StoreLanguageSetOutcome::Inserted(head) => {
            assert_eq!(head.active_version(), 2);
            assert_eq!(head.account_binding_id(), initial_head.account_binding_id());
        }
        StoreLanguageSetOutcome::Unchanged(_) => panic!("changed selection must insert"),
    }
    transaction.commit().await?;

    let counts: (i64, i64, i64) = sqlx::query_as(
        "SELECT
            (SELECT COUNT(*)::bigint FROM language_profile.language_profiles),
            (SELECT COUNT(*)::bigint FROM language_profile.language_sets),
            (SELECT COUNT(*)::bigint FROM language_profile.language_set_targets)",
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(counts, (1, 2, 2));
    let versions: Vec<i64> = sqlx::query_scalar(
        "SELECT version
           FROM language_profile.language_sets
          ORDER BY version",
    )
    .fetch_all(&pool)
    .await?;
    assert_eq!(versions, vec![1, 2]);

    db.cleanup().await?;
    Ok(())
}
