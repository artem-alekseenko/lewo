//! T171 SQLx completion-projection repository regressions.
//!
//! Production composition registration remains T172. Including the exact source
//! file here compiles and exercises T171 without wiring neighboring delivery
//! application services.

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use shared_kernel::{ProductUserId, ServerInstant};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use test_support::{IsolatedDatabase, PostgresTestEnv};

mod domain {
    pub(crate) mod screen_document {
        pub(crate) use onboarding::domain::screen_document::*;
    }
}

#[path = "../../onboarding/src/infrastructure/repositories/completion_repository.rs"]
mod completion_repository;

use completion_repository::{
    CompletionProjectionRepositoryError, LanguageSetId, PersistCompletionProjection,
    PersistCompletionProjectionOutcome, ProfileCompletionSourceEventId,
    SqlxCompletionProjectionRepository,
};
use domain::screen_document::{OnboardingSessionId, OperationId, ScreenDocumentId};

fn uuid_bytes(seed: u8) -> [u8; 16] {
    let mut bytes = [seed; 16];
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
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

fn now_micros() -> i64 {
    i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock after epoch")
            .as_micros(),
    )
    .expect("current epoch micros fit i64")
}

async fn migrate(db: &IsolatedDatabase) -> Result<()> {
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("run reviewed migrations")?;
    Ok(())
}

async fn onboarding_runtime_role_pool(db: &IsolatedDatabase) -> Result<PgPool> {
    PgPoolOptions::new()
        .max_connections(5)
        .after_connect(|connection, _metadata| {
            Box::pin(async move {
                sqlx::query("SET ROLE lewo_onboarding")
                    .execute(&mut *connection)
                    .await?;
                Ok(())
            })
        })
        .connect(&db.database_url())
        .await
        .context("connect lewo_onboarding runtime-role pool")
}

struct CompletionFixture {
    owner: ProductUserId,
    language_set: LanguageSetId,
    source_event: ProfileCompletionSourceEventId,
    operation: OperationId,
    session: OnboardingSessionId,
    document: ScreenDocumentId,
    accepted_at: ServerInstant,
}

fn completion_fixture(seed: u8) -> CompletionFixture {
    CompletionFixture {
        owner: ProductUserId::from_bytes(uuid_bytes(seed)),
        language_set: LanguageSetId::from_bytes(uuid_bytes(seed.wrapping_add(1))),
        source_event: ProfileCompletionSourceEventId::from_bytes(uuid_bytes(seed.wrapping_add(2))),
        operation: OperationId::from_bytes(uuid_bytes(seed.wrapping_add(3))),
        session: OnboardingSessionId::from_bytes(uuid_bytes(seed.wrapping_add(4))),
        document: ScreenDocumentId::from_bytes(uuid_bytes(seed.wrapping_add(5))),
        accepted_at: ServerInstant::from_unix_micros(now_micros() - 1_000_000),
    }
}

fn persist_command(fixture: &CompletionFixture) -> PersistCompletionProjection {
    PersistCompletionProjection::new(
        fixture.language_set,
        fixture.source_event,
        fixture.owner,
        fixture.operation,
        fixture.session,
        fixture.document,
        fixture.accepted_at,
    )
}

fn assert_redacted_error(error: CompletionProjectionRepositoryError) {
    let rendered = format!("{error:?} {error}");
    let lower = rendered.to_ascii_lowercase();
    assert!(!lower.contains("postgres"));
    assert!(!lower.contains("password"));
}

fn adapter_source() -> Result<String> {
    Ok(std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../onboarding/src/infrastructure/repositories/completion_repository.rs"),
    )?)
}

#[test]
fn completion_repository_source_stays_append_only_and_language_set_keyed() -> Result<()> {
    let source = adapter_source()?.to_ascii_lowercase();
    assert!(
        source.contains("onboarding.profile_completion_projections"),
        "completion adapter must query the owning completion-projection table"
    );
    assert!(
        source.contains("on conflict (language_set_id)"),
        "completion adapter must deduplicate FirstLanguageSetAcceptedV1 by language_set_id"
    );
    assert!(
        source.contains("pg_catalog.clock_timestamp()"),
        "completion adapter must assign consumed_at from server time"
    );
    assert!(
        !source.contains("update onboarding.profile_completion_projections"),
        "completion adapter must not UPDATE stored completion projections"
    );
    assert!(
        !source.contains("language_profile."),
        "onboarding completion adapter must not read private language_profile tables"
    );
    assert!(
        !source.contains("onboarding.counted_exposures"),
        "completion adapter must not derive experiment outcomes from counted exposures"
    );
    Ok(())
}

#[tokio::test]
async fn completion_repository_returns_none_when_row_missing() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("completion_missing").await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    let repository = SqlxCompletionProjectionRepository::new(pool);
    let loaded = repository
        .load_by_language_set_id(LanguageSetId::from_bytes(uuid_bytes(0x11)))
        .await?;
    assert_eq!(loaded, None);

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn completion_repository_inserts_and_loads_projection() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("completion_insert").await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    let fixture = completion_fixture(0x21);
    let repository = SqlxCompletionProjectionRepository::new(pool.clone());
    let outcome = repository.persist(persist_command(&fixture)).await?;
    assert!(matches!(
        outcome,
        PersistCompletionProjectionOutcome::Inserted(_)
    ));
    let stored = outcome.stored_projection();
    assert_eq!(stored.language_set_id(), fixture.language_set);
    assert_eq!(stored.source_event_id(), fixture.source_event);
    assert_eq!(stored.product_user_id(), fixture.owner);
    assert_eq!(stored.operation_id(), fixture.operation);
    assert_eq!(stored.onboarding_session_id(), fixture.session);
    assert_eq!(stored.document_id(), fixture.document);
    assert_eq!(stored.accepted_at(), fixture.accepted_at);
    assert!(stored.consumed_at().as_unix_micros() >= stored.accepted_at().as_unix_micros());

    let loaded = repository
        .load_by_language_set_id(fixture.language_set)
        .await?
        .expect("stored projection");
    assert_eq!(loaded, *stored);
    let by_event = repository
        .load_by_source_event_id(fixture.source_event)
        .await?
        .expect("stored projection by source event");
    assert_eq!(by_event.language_set_id(), fixture.language_set);

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn completion_repository_duplicate_language_set_returns_existing_without_overwrite()
-> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("completion_retry").await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    let fixture = completion_fixture(0x31);
    let repository = SqlxCompletionProjectionRepository::new(pool.clone());
    let first = repository.persist(persist_command(&fixture)).await?;
    assert!(matches!(
        first,
        PersistCompletionProjectionOutcome::Inserted(_)
    ));
    let original_consumed = first.stored_projection().consumed_at();
    let original_event = first.stored_projection().source_event_id();

    let retry_command = PersistCompletionProjection::new(
        fixture.language_set,
        ProfileCompletionSourceEventId::from_bytes(uuid_bytes(0x99)),
        ProductUserId::from_bytes(uuid_bytes(0x32)),
        OperationId::from_bytes(uuid_bytes(0x33)),
        OnboardingSessionId::from_bytes(uuid_bytes(0x34)),
        ScreenDocumentId::from_bytes(uuid_bytes(0x35)),
        ServerInstant::from_unix_micros(fixture.accepted_at.as_unix_micros() - 5_000),
    );
    let retry = repository.persist(retry_command).await?;
    assert!(matches!(
        retry,
        PersistCompletionProjectionOutcome::AlreadyPresent(_)
    ));
    assert_eq!(retry.stored_projection().source_event_id(), original_event);
    assert_eq!(retry.stored_projection().consumed_at(), original_consumed);
    assert_eq!(retry.stored_projection().product_user_id(), fixture.owner);

    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM onboarding.profile_completion_projections
          WHERE language_set_id = $1::uuid",
    )
    .bind(uuid_text(&fixture.language_set.as_bytes()))
    .fetch_one(&pool)
    .await?;
    assert_eq!(count, 1);

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn completion_repository_rejects_source_event_reuse_with_different_language_set() -> Result<()>
{
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("completion_event").await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    let fixture = completion_fixture(0x41);
    let repository = SqlxCompletionProjectionRepository::new(pool);
    repository.persist(persist_command(&fixture)).await?;

    let conflict = PersistCompletionProjection::new(
        LanguageSetId::from_bytes(uuid_bytes(0x4a)),
        fixture.source_event,
        fixture.owner,
        fixture.operation,
        fixture.session,
        fixture.document,
        fixture.accepted_at,
    );
    let outcome = repository.persist(conflict).await;
    assert_eq!(outcome, Err(CompletionProjectionRepositoryError::Conflict));

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn completion_repository_persists_through_onboarding_runtime_role() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("completion_role").await?;
    migrate(&db).await?;
    let runtime = onboarding_runtime_role_pool(&db).await?;
    let current_user: String = sqlx::query_scalar("SELECT current_user")
        .fetch_one(&runtime)
        .await?;
    assert_eq!(current_user, "lewo_onboarding");
    let can_insert: bool = sqlx::query_scalar(
        "SELECT has_table_privilege(
            current_user,
            'onboarding.profile_completion_projections',
            'INSERT')",
    )
    .fetch_one(&runtime)
    .await?;
    assert!(can_insert);
    let can_update: bool = sqlx::query_scalar(
        "SELECT has_table_privilege(
            current_user,
            'onboarding.profile_completion_projections',
            'UPDATE')",
    )
    .fetch_one(&runtime)
    .await?;
    assert!(
        !can_update,
        "lewo_onboarding must not UPDATE completion projections"
    );

    let fixture = completion_fixture(0x51);
    let repository = SqlxCompletionProjectionRepository::new(runtime);
    let outcome = repository.persist(persist_command(&fixture)).await?;
    assert!(matches!(
        outcome,
        PersistCompletionProjectionOutcome::Inserted(_)
    ));

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn completion_repository_errors_are_credential_safe() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("completion_errors").await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    sqlx::query("DROP TABLE onboarding.profile_completion_projections CASCADE")
        .execute(&pool)
        .await
        .context("drop completion-projection table to force unavailable")?;
    let repository = SqlxCompletionProjectionRepository::new(pool);
    let loaded = repository
        .load_by_language_set_id(LanguageSetId::from_bytes(uuid_bytes(0x61)))
        .await;
    assert_eq!(
        loaded,
        Err(CompletionProjectionRepositoryError::Unavailable)
    );
    assert_redacted_error(CompletionProjectionRepositoryError::Unavailable);
    assert_redacted_error(CompletionProjectionRepositoryError::CorruptStoredState);
    assert_redacted_error(CompletionProjectionRepositoryError::Conflict);
    assert_redacted_error(CompletionProjectionRepositoryError::InvalidInput);

    db.cleanup().await?;
    Ok(())
}
