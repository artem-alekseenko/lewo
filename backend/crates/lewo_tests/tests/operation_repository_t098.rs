//! T098 operation-repository PostgreSQL regressions.
//!
//! Production module registration remains T101. This test compiles the exact T096/T098
//! source files without registering neighboring infrastructure early.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use language_profile::domain::catalogue::LanguageOptionId;
use serde_json::json;
use shared_kernel::{AccountBindingId, ProductUserId, ServerClock, ServerInstant};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use test_support::{IsolatedDatabase, PostgresTestEnv};

mod domain {
    pub(crate) mod catalogue {
        pub(crate) use language_profile::domain::catalogue::LanguageOptionId;
    }
}

#[path = "../../language_profile/src/infrastructure/crypto/operation_digest.rs"]
#[allow(dead_code)] // Exact T096 source is only partially exercised by this T098 target.
pub(crate) mod operation_digest;

mod infrastructure {
    pub(crate) mod crypto {
        pub(crate) use crate::operation_digest;
    }
}

#[path = "../../language_profile/src/infrastructure/repositories/operation_repository.rs"]
#[allow(dead_code)] // T103/T106/T107 consume the remaining result constructors later.
mod operation_repository;

use operation_digest::{
    ActiveOperationDigestKey, DigestKeyMaterial, DigestKeyPurpose,
    OPERATION_DIGEST_ENCODING_VERSION, OperationDigest, OperationDigestKeyRing,
};
use operation_repository::{
    OperationAuthorizationOutcome, OperationAuthorizationRequest, OperationCompactionOutcome,
    OperationRepositoryError, OperationSubmissionDecision, OperationSubmissionRequest,
    SqlxOperationRepository, TerminalOperationResult, TerminalOperationResultKind,
};

const DAY_MICROS: i64 = 24 * 60 * 60 * 1_000_000;

#[derive(Clone)]
struct FixedClock(ServerInstant);

impl ServerClock for FixedClock {
    fn now(&self) -> ServerInstant {
        self.0
    }
}

fn uuid_bytes(seed: u8) -> [u8; 16] {
    let mut bytes = [seed; 16];
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    bytes
}

fn uuid_text(bytes: &[u8; 16]) -> String {
    let encoded = hex::encode(bytes);
    format!(
        "{}-{}-{}-{}-{}",
        &encoded[0..8],
        &encoded[8..12],
        &encoded[12..16],
        &encoded[16..20],
        &encoded[20..32]
    )
}

fn option(seed: u8) -> LanguageOptionId {
    LanguageOptionId::parse(&uuid_text(&uuid_bytes(seed))).expect("synthetic option")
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

fn operation_digest(now: i64) -> OperationDigest {
    let material = DigestKeyMaterial::new(
        DigestKeyPurpose::profile_operation(),
        OPERATION_DIGEST_ENCODING_VERSION,
        vec![0x5a; 32],
    )
    .expect("test digest material");
    let active = ActiveOperationDigestKey::new(
        material,
        ServerInstant::from_unix_micros(now - DAY_MICROS),
        ServerInstant::from_unix_micros(now + 8 * DAY_MICROS),
        ServerInstant::from_unix_micros(now + 9 * DAY_MICROS),
    )
    .expect("active digest key");
    OperationDigest::new(
        OperationDigestKeyRing::new(active, Vec::new()).expect("test key ring"),
        Arc::new(FixedClock(ServerInstant::from_unix_micros(now))),
    )
}

async fn migrate(db: &IsolatedDatabase) -> Result<()> {
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("run reviewed migrations")?;
    Ok(())
}

async fn runtime_role_pool(db: &IsolatedDatabase) -> Result<PgPool> {
    PgPoolOptions::new()
        .max_connections(5)
        .after_connect(|connection, _metadata| {
            Box::pin(async move {
                sqlx::query("SET ROLE lewo_language_profile")
                    .execute(&mut *connection)
                    .await?;
                Ok(())
            })
        })
        .connect(&db.database_url())
        .await
        .context("connect lewo_language_profile runtime-role pool")
}

async fn seed_head(pool: &PgPool, owner: ProductUserId, binding: AccountBindingId) -> Result<()> {
    sqlx::query(
        "INSERT INTO language_profile.language_profiles(
            product_user_id, account_binding_id, active_language_set_id,
            active_version, updated_at)
         VALUES ($1::uuid, $2::uuid, NULL, 0, clock_timestamp())",
    )
    .bind(uuid_text(owner.as_bytes()))
    .bind(binding.to_canonical_uuid_text())
    .execute(pool)
    .await?;
    Ok(())
}

fn authorization(seed: u8) -> OperationAuthorizationRequest {
    OperationAuthorizationRequest::new(
        uuid_bytes(seed),
        uuid_bytes(seed.wrapping_add(1)),
        uuid_bytes(seed.wrapping_add(2)),
        uuid_bytes(seed.wrapping_add(3)),
    )
}

fn submission(
    authorization: OperationAuthorizationRequest,
    target: u8,
) -> OperationSubmissionRequest {
    OperationSubmissionRequest::new(
        authorization,
        None,
        option(0xa1),
        option(0xb1),
        [option(target)],
    )
}

#[tokio::test]
async fn operation_postgres_authorization_copies_locked_binding_and_replays_digest_result()
-> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("operation_repo_replay")
        .await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    let owner = ProductUserId::from_bytes(uuid_bytes(0x21));
    let other_owner = ProductUserId::from_bytes(uuid_bytes(0x22));
    let binding = AccountBindingId::try_from_persisted_uuid_bytes(uuid_bytes(0x31))
        .expect("synthetic binding");
    let other_binding = AccountBindingId::try_from_persisted_uuid_bytes(uuid_bytes(0x32))
        .expect("synthetic binding");
    seed_head(&pool, owner, binding).await?;
    seed_head(&pool, other_owner, other_binding).await?;
    let digest_now = now_micros();
    let repository = SqlxOperationRepository::new(pool.clone(), operation_digest(digest_now));
    let request = authorization(0x41);

    let created = repository.authorize(owner, &request).await?;
    assert!(matches!(created, OperationAuthorizationOutcome::Created(_)));
    let created_operation = created.operation();
    assert_eq!(created_operation.product_user_id(), owner);
    assert_eq!(created_operation.account_binding_id(), binding);
    assert_eq!(created_operation.operation_id(), request.operation_id());

    let retry = repository.authorize(owner, &request).await?;
    assert!(matches!(retry, OperationAuthorizationOutcome::Existing(_)));
    assert_eq!(retry.operation().account_binding_id(), binding);
    assert_eq!(
        retry.operation().expires_at(),
        created_operation.expires_at()
    );

    let changed_context = OperationAuthorizationRequest::new(
        *request.operation_id(),
        uuid_bytes(0x42),
        uuid_bytes(0x99),
        uuid_bytes(0x44),
    );
    assert_eq!(
        repository.authorize(owner, &changed_context).await,
        Err(OperationRepositoryError::Conflict)
    );
    assert_eq!(
        repository.authorize(other_owner, &request).await,
        Err(OperationRepositoryError::NotFound)
    );

    let stored: (String, i64) = sqlx::query_as(
        "SELECT account_binding_id::pg_catalog.text,
                (EXTRACT(EPOCH FROM (expires_at - authorized_at)) * 1000000)::bigint
           FROM language_profile.profile_operations
          WHERE operation_id = $1::uuid",
    )
    .bind(uuid_text(request.operation_id()))
    .fetch_one(&pool)
    .await?;
    assert_eq!(stored.0, binding.to_canonical_uuid_text());
    assert_eq!(stored.1, 7 * DAY_MICROS);

    let first_payload = submission(request, 0xc1);
    let mut transaction = pool.begin().await?;
    let fresh = match repository
        .classify_submission(&mut transaction, owner, &first_payload)
        .await?
    {
        OperationSubmissionDecision::Fresh(fresh) => fresh,
        other => panic!("first submission must be fresh, got {other:?}"),
    };
    assert_eq!(fresh.operation().account_binding_id(), binding);
    let terminal = TerminalOperationResult::validation_failed(
        "profile_validation_failed",
        json!({"code": "unsupported_language", "field": "targetLanguageOptionIds"}),
        1,
    )?;
    let stored_result = repository
        .store_result(&mut transaction, &fresh, &terminal)
        .await?;
    assert_eq!(
        stored_result.kind(),
        TerminalOperationResultKind::ValidationFailed
    );
    transaction.commit().await?;

    let mut transaction = pool.begin().await?;
    match repository
        .classify_submission(&mut transaction, owner, &first_payload)
        .await?
    {
        OperationSubmissionDecision::Replay {
            operation_binding,
            result,
        } => {
            assert_eq!(operation_binding, binding);
            assert_eq!(result.kind(), TerminalOperationResultKind::ValidationFailed);
            assert_eq!(result.error_code(), Some("profile_validation_failed"));
        }
        other => panic!("exact retry must replay, got {other:?}"),
    }
    transaction.commit().await?;

    let changed_payload = submission(request, 0xc2);
    let mut transaction = pool.begin().await?;
    assert!(matches!(
        repository
            .classify_submission(&mut transaction, owner, &changed_payload)
            .await?,
        OperationSubmissionDecision::IdentifierReused
    ));
    transaction.commit().await?;

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn operation_postgres_compaction_is_atomic_idempotent_and_binding_free() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("operation_repo_compact")
        .await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    let owner = ProductUserId::from_bytes(uuid_bytes(0x51));
    let other_owner = ProductUserId::from_bytes(uuid_bytes(0x52));
    let binding = AccountBindingId::try_from_persisted_uuid_bytes(uuid_bytes(0x61))
        .expect("synthetic binding");
    let other_binding = AccountBindingId::try_from_persisted_uuid_bytes(uuid_bytes(0x62))
        .expect("synthetic binding");
    seed_head(&pool, owner, binding).await?;
    seed_head(&pool, other_owner, other_binding).await?;
    let digest_now = now_micros();
    let repository = SqlxOperationRepository::new(pool.clone(), operation_digest(digest_now));
    let request = authorization(0x71);
    repository.authorize(owner, &request).await?;

    sqlx::query(
        "UPDATE language_profile.profile_operations
            SET authorized_at = clock_timestamp() - INTERVAL '100 days',
                expires_at = clock_timestamp() - INTERVAL '93 days'
          WHERE operation_id = $1::uuid",
    )
    .bind(uuid_text(request.operation_id()))
    .execute(&pool)
    .await?;

    let cutoff = ServerInstant::from_unix_micros(digest_now - 90 * DAY_MICROS);
    let mut transaction = pool.begin().await?;
    sqlx::query("SET LOCAL ROLE lewo_language_profile")
        .execute(&mut *transaction)
        .await?;
    assert!(matches!(
        repository
            .compact_to_tombstone(&mut transaction, owner, request.operation_id(), cutoff)
            .await?,
        OperationCompactionOutcome::Compacted { .. }
    ));
    transaction.commit().await?;

    let counts: (i64, i64) = sqlx::query_as(
        "SELECT
            (SELECT COUNT(*)::bigint FROM language_profile.profile_operations
              WHERE operation_id = $1::uuid),
            (SELECT COUNT(*)::bigint FROM language_profile.operation_nonreuse_tombstones
              WHERE operation_id = $1::uuid)",
    )
    .bind(uuid_text(request.operation_id()))
    .fetch_one(&pool)
    .await?;
    assert_eq!(counts, (0, 1));

    let forbidden_columns: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint
           FROM information_schema.columns
          WHERE table_schema = 'language_profile'
            AND table_name = 'operation_nonreuse_tombstones'
            AND column_name IN (
                'account_binding_id', 'canonical_payload_hmac', 'payload_hmac_key_id',
                'result_details', 'onboarding_session_id', 'document_id', 'correlation_id')",
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(forbidden_columns, 0);

    let runtime_pool = runtime_role_pool(&db).await?;
    let runtime_repository =
        SqlxOperationRepository::new(runtime_pool.clone(), operation_digest(digest_now));

    assert!(matches!(
        runtime_repository
            .compact_in_owned_transaction(owner, request.operation_id(), cutoff)
            .await?,
        OperationCompactionOutcome::AlreadyCompacted { .. }
    ));

    let mut transaction = runtime_pool.begin().await?;
    assert!(matches!(
        runtime_repository
            .compact_to_tombstone(&mut transaction, owner, request.operation_id(), cutoff)
            .await?,
        OperationCompactionOutcome::AlreadyCompacted { .. }
    ));
    transaction.commit().await?;

    assert_eq!(
        runtime_repository.authorize(owner, &request).await,
        Err(OperationRepositoryError::Conflict)
    );
    assert_eq!(
        runtime_repository.authorize(other_owner, &request).await,
        Err(OperationRepositoryError::NotFound)
    );

    let payload = submission(request, 0xc1);
    let mut transaction = runtime_pool.begin().await?;
    assert!(matches!(
        runtime_repository
            .classify_submission(&mut transaction, owner, &payload)
            .await?,
        OperationSubmissionDecision::Expired
    ));
    transaction.commit().await?;

    let mut transaction = runtime_pool.begin().await?;
    assert_eq!(
        runtime_repository
            .classify_submission(&mut transaction, other_owner, &payload)
            .await
            .err(),
        Some(OperationRepositoryError::NotFound)
    );
    transaction.commit().await?;

    db.cleanup().await?;
    Ok(())
}
