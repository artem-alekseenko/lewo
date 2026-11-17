//! T119 session/document-attempt repository and state/binding regressions.
//!
//! Production module registration remains T125. Including the exact source file here
//! compiles and exercises T119 without registering neighboring onboarding adapters.

use std::path::Path;

use anyhow::{Context, Result};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use shared_kernel::{AccountBindingId, ProductUserId};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use test_support::{IsolatedDatabase, PostgresTestEnv};

#[path = "../../onboarding/src/infrastructure/repositories/session_document_repository.rs"]
mod session_document_repository;

use session_document_repository::{
    CompatibilityFailure, IssuedFinalization, NewDraftResolution, NewOnboardingSession,
    ResolutionState, SessionDocumentRepositoryError, SqlxSessionDocumentRepository,
};

fn uuid_bytes(seed: u8) -> [u8; 16] {
    let mut bytes = [seed; 16];
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    bytes
}

fn digest(seed: u8) -> [u8; 32] {
    [seed; 32]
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

fn binding(seed: u8) -> AccountBindingId {
    AccountBindingId::try_from_persisted_uuid_bytes(uuid_bytes(seed)).expect("v4 binding")
}

async fn open_session(
    repository: &SqlxSessionDocumentRepository,
    seed: u8,
) -> Result<([u8; 16], ProductUserId, [u8; 16])> {
    let session_id = uuid_bytes(seed);
    let owner = ProductUserId::from_bytes(uuid_bytes(seed.wrapping_add(1)));
    let correlation = uuid_bytes(seed.wrapping_add(2));
    repository
        .insert_open_session(NewOnboardingSession::new(session_id, owner, correlation))
        .await?;
    Ok((session_id, owner, correlation))
}

async fn insert_draft(
    repository: &SqlxSessionDocumentRepository,
    session_id: [u8; 16],
    owner: ProductUserId,
    correlation: [u8; 16],
    document_seed: u8,
    operation_seed: u8,
) -> Result<[u8; 16]> {
    let document_id = uuid_bytes(document_seed);
    repository
        .insert_draft_resolution(NewDraftResolution::new(
            document_id,
            session_id,
            owner,
            uuid_bytes(operation_seed),
            correlation,
            digest(0x11),
            "v1",
        ))
        .await?;
    Ok(document_id)
}

fn issued(document_id: [u8; 16], account_binding_id: AccountBindingId) -> IssuedFinalization {
    IssuedFinalization::new(
        document_id,
        account_binding_id,
        "1",
        1,
        1,
        "en",
        "ltr",
        "{}",
        digest(0x22),
    )
    .expect("valid issued finalization")
}

#[test]
fn session_document_repository_source_does_not_read_language_profile() -> Result<()> {
    let source = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../onboarding/src/infrastructure/repositories/session_document_repository.rs"),
    )?;
    assert!(
        !source.to_ascii_lowercase().contains("language_profile."),
        "onboarding repository must not read private language_profile tables"
    );
    Ok(())
}

#[tokio::test]
async fn session_document_repository_inserts_draft_without_binding() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("onboarding_repo_draft")
        .await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    let repository = SqlxSessionDocumentRepository::new(pool.clone());
    let (session_id, owner, correlation) = open_session(&repository, 0x31).await?;
    let document_id = insert_draft(&repository, session_id, owner, correlation, 0x41, 0x51).await?;

    let stored = repository
        .load_by_document_id(document_id)
        .await?
        .expect("draft row");
    assert_eq!(stored.document_id(), &document_id);
    assert_eq!(stored.onboarding_session_id(), &session_id);
    assert_eq!(stored.operation_id(), &uuid_bytes(0x51));
    assert_eq!(stored.correlation_id(), &correlation);
    assert_eq!(stored.resolution_state(), ResolutionState::Draft);
    assert_eq!(stored.account_binding_id(), None);
    assert_eq!(stored.product_user_id(), owner);
    assert_eq!(stored.capabilities_digest(), &digest(0x11));
    assert_eq!(stored.capability_rule_version(), "v1");

    let null_bindings: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint
           FROM onboarding.screen_document_resolutions
          WHERE document_id = $1::uuid
            AND account_binding_id IS NULL
            AND resolution_state = 'draft'",
    )
    .bind(format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        document_id[0],
        document_id[1],
        document_id[2],
        document_id[3],
        document_id[4],
        document_id[5],
        document_id[6],
        document_id[7],
        document_id[8],
        document_id[9],
        document_id[10],
        document_id[11],
        document_id[12],
        document_id[13],
        document_id[14],
        document_id[15]
    ))
    .fetch_one(&pool)
    .await?;
    assert_eq!(null_bindings, 1);

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn session_document_repository_create_draft_attempt_generates_ids_without_binding()
-> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("onboarding_repo_create_draft")
        .await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    let repository = SqlxSessionDocumentRepository::new(pool);
    let owner = ProductUserId::from_bytes(uuid_bytes(0x61));
    let operation_id = uuid_bytes(0x71);
    let stored = repository
        .create_draft_attempt(owner, operation_id, digest(0x33), "v1")
        .await?;

    assert_eq!(stored.product_user_id(), owner);
    assert_eq!(stored.operation_id(), &operation_id);
    assert_eq!(stored.resolution_state(), ResolutionState::Draft);
    assert_eq!(stored.account_binding_id(), None);
    assert_eq!(stored.capabilities_digest(), &digest(0x33));
    assert_eq!(stored.capability_rule_version(), "v1");
    assert_ne!(stored.document_id(), stored.onboarding_session_id());
    assert_ne!(stored.document_id(), stored.correlation_id());
    assert_ne!(stored.onboarding_session_id(), stored.correlation_id());

    let retry = repository
        .create_draft_attempt(owner, operation_id, digest(0x33), "v1")
        .await;
    assert_eq!(retry, Err(SessionDocumentRepositoryError::Conflict));

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn session_document_repository_finalizes_issued_with_binding_atomically() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("onboarding_repo_issued")
        .await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    let repository = SqlxSessionDocumentRepository::new(pool.clone());
    let (session_id, owner, correlation) = open_session(&repository, 0x32).await?;
    let document_id = insert_draft(&repository, session_id, owner, correlation, 0x42, 0x52).await?;
    let account_binding = binding(0x61);

    let stored = repository
        .finalize_issued(issued(document_id, account_binding))
        .await?;
    assert_eq!(stored.resolution_state(), ResolutionState::Issued);
    assert_eq!(stored.account_binding_id(), Some(account_binding));

    let retry = repository
        .finalize_issued(issued(document_id, binding(0x62)))
        .await;
    assert_eq!(retry, Err(SessionDocumentRepositoryError::Conflict));

    let reloaded = repository
        .load_by_operation_id(uuid_bytes(0x52))
        .await?
        .expect("issued by operation");
    assert_eq!(reloaded.account_binding_id(), Some(account_binding));
    assert_eq!(reloaded.resolution_state(), ResolutionState::Issued);
    assert_eq!(reloaded.schema_version(), Some("1"));
    assert_eq!(reloaded.document_version(), Some(1));
    assert_eq!(reloaded.catalogue_version(), Some(1));
    assert_eq!(reloaded.presentation_locale(), Some("en"));
    assert_eq!(reloaded.direction(), Some("ltr"));
    assert_eq!(reloaded.document_digest(), Some(&digest(0x22)));
    assert_eq!(reloaded.required_component_manifest(), Some("{}"));

    let rendered = format!("{stored:?}");
    assert!(!rendered.contains(&account_binding.to_canonical_uuid_text()));
    assert!(rendered.contains("REDACTED"));

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn session_document_repository_issued_cache_window_is_at_most_24_hours() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("onboarding_repo_window")
        .await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    let repository = SqlxSessionDocumentRepository::new(pool.clone());
    let (session_id, owner, correlation) = open_session(&repository, 0x36).await?;
    let document_id = insert_draft(&repository, session_id, owner, correlation, 0x46, 0x56).await?;

    let stored = repository
        .finalize_issued(issued(document_id, binding(0x64)))
        .await
        .context("finalize_issued must succeed from one database timestamp")?;
    assert_eq!(stored.resolution_state(), ResolutionState::Issued);
    assert_eq!(stored.account_binding_id(), Some(binding(0x64)));

    let cache_window_within_24_hours: bool = sqlx::query_scalar(
        "SELECT issued_at IS NOT NULL
            AND expires_at IS NOT NULL
            AND expires_at > issued_at
            AND expires_at <= issued_at + INTERVAL '24 hours'
           FROM onboarding.screen_document_resolutions
          WHERE document_id = $1::uuid
            AND resolution_state = 'issued'",
    )
    .bind(uuid_text(&document_id))
    .fetch_one(&pool)
    .await
    .context("read issued cache window")?;
    assert!(
        cache_window_within_24_hours,
        "issued cache window must be positive and no longer than 24 hours"
    );

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn session_document_repository_finalizes_issued_through_onboarding_runtime_role() -> Result<()>
{
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("onboarding_repo_runtime_role")
        .await?;
    migrate(&db).await?;
    let owner_pool = db.connect_pool().await?;
    let versions: Vec<i64> = sqlx::query_scalar(
        "SELECT version FROM public._sqlx_migrations WHERE version IN (3003, 4004) ORDER BY 1",
    )
    .fetch_all(&owner_pool)
    .await?;
    assert_eq!(versions, vec![3003, 4004]);
    let owner_repository = SqlxSessionDocumentRepository::new(owner_pool);
    let (session_id, owner, correlation) = open_session(&owner_repository, 0x35).await?;
    let document_id = insert_draft(
        &owner_repository,
        session_id,
        owner,
        correlation,
        0x45,
        0x55,
    )
    .await?;
    let account_binding = binding(0x63);

    let runtime_pool = onboarding_runtime_role_pool(&db).await?;
    let current_user: String = sqlx::query_scalar("SELECT current_user")
        .fetch_one(&runtime_pool)
        .await?;
    assert_eq!(current_user, "lewo_onboarding");
    let can_update_binding: bool = sqlx::query_scalar(
        "SELECT has_column_privilege(
            current_user,
            'onboarding.screen_document_resolutions',
            'account_binding_id',
            'UPDATE')",
    )
    .fetch_one(&runtime_pool)
    .await?;
    assert!(
        can_update_binding,
        "lewo_onboarding must UPDATE account_binding_id after migration 4004"
    );

    let runtime_repository = SqlxSessionDocumentRepository::new(runtime_pool);
    let stored = runtime_repository
        .finalize_issued(issued(document_id, account_binding))
        .await
        .with_context(|| "finalize_issued under lewo_onboarding")?;
    assert_eq!(stored.resolution_state(), ResolutionState::Issued);
    assert_eq!(stored.account_binding_id(), Some(account_binding));

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn session_document_repository_compatibility_failure_never_stores_binding() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("onboarding_repo_compat")
        .await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    let repository = SqlxSessionDocumentRepository::new(pool);
    let (session_id, owner, correlation) = open_session(&repository, 0x33).await?;
    let document_id = insert_draft(&repository, session_id, owner, correlation, 0x43, 0x53).await?;

    let stored = repository
        .record_compatibility_unavailable(CompatibilityFailure::new(
            document_id,
            "unsupported_capabilities",
        )?)
        .await?;
    assert_eq!(
        stored.resolution_state(),
        ResolutionState::CompatibilityUnavailable
    );
    assert_eq!(stored.account_binding_id(), None);

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn session_document_repository_rejects_invalid_state_binding_combinations() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("onboarding_repo_invalid")
        .await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    let repository = SqlxSessionDocumentRepository::new(pool.clone());
    let (session_id, owner, correlation) = open_session(&repository, 0x34).await?;
    let document_id = insert_draft(&repository, session_id, owner, correlation, 0x44, 0x54).await?;
    let session_text = uuid_text(&session_id);
    let owner_text = uuid_text(owner.as_bytes());
    let correlation_text = uuid_text(&correlation);
    let document_text = uuid_text(&document_id);
    let binding_text = binding(0x71).to_canonical_uuid_text();

    assert!(
        admin_exec_err(
            &pool,
            &format!(
                "UPDATE onboarding.screen_document_resolutions
                    SET account_binding_id = '{binding_text}'
                  WHERE document_id = '{document_text}'"
            ),
        )
        .await
    );
    assert!(
        admin_exec_err(
            &pool,
            &format!(
                "INSERT INTO onboarding.screen_document_resolutions(
                    document_id, onboarding_session_id, product_user_id, operation_id,
                    correlation_id, capabilities_digest, capability_rule_version,
                    resolution_state, account_binding_id, created_at)
                 VALUES (
                    '{}', '{session_text}', '{owner_text}', '{}', '{correlation_text}',
                    decode(repeat('11', 32), 'hex'), 'v1', 'draft', '{binding_text}', now())",
                uuid_text(&uuid_bytes(0x81)),
                uuid_text(&uuid_bytes(0x91)),
            ),
        )
        .await
    );
    assert!(
        admin_exec_err(
            &pool,
            &format!(
                "INSERT INTO onboarding.screen_document_resolutions(
                    document_id, onboarding_session_id, product_user_id, operation_id,
                    correlation_id, capabilities_digest, capability_rule_version,
                    resolution_state, account_binding_id, schema_version, document_version,
                    catalogue_version, presentation_locale, direction,
                    required_component_manifest, document_digest, created_at, issued_at,
                    expires_at)
                 VALUES (
                    '{}', '{session_text}', '{owner_text}', '{}', '{correlation_text}',
                    decode(repeat('11', 32), 'hex'), 'v1', 'issued', NULL,
                    '1', 1, 1, 'en', 'ltr', '{{}}'::jsonb, decode(repeat('22', 32), 'hex'),
                    now(), now(), now() + interval '1 hour')",
                uuid_text(&uuid_bytes(0x82)),
                uuid_text(&uuid_bytes(0x92)),
            ),
        )
        .await
    );
    assert!(
        admin_exec_err(
            &pool,
            &format!(
                "INSERT INTO onboarding.screen_document_resolutions(
                    document_id, onboarding_session_id, product_user_id, operation_id,
                    correlation_id, capabilities_digest, capability_rule_version,
                    resolution_state, failure_reason, account_binding_id, created_at)
                 VALUES (
                    '{}', '{session_text}', '{owner_text}', '{}', '{correlation_text}',
                    decode(repeat('11', 32), 'hex'), 'v1', 'compatibility_unavailable',
                    'unsupported_capabilities', '{binding_text}', now())",
                uuid_text(&uuid_bytes(0x83)),
                uuid_text(&uuid_bytes(0x93)),
            ),
        )
        .await
    );

    db.cleanup().await?;
    Ok(())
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
        bytes[15]
    )
}

async fn admin_exec_err(pool: &PgPool, sql: &str) -> bool {
    sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned()))
        .execute(pool)
        .await
        .is_err()
}
