//! SQLx time-based language-profile retention adapter (CL-001, ADR-0002, ADR-0007, FR-OFF-011).
//!
//! This adapter expires rows by server time in bounded batches. Account deletion remains
//! on [`crate::infrastructure::repositories::deletion_repository`]; that adapter never
//! expires rows by time. Eligible full operations compact to binding-free
//! `operation_nonreuse_tombstones`, which drops copied `account_binding_id` with the full
//! row. Active operations before expiry are not selected. Query results are counts only
//! and never include binding. FR-OFF-011 tombstones are never deleted here.

use async_trait::async_trait;
use shared_kernel::ServerInstant;
use sqlx::{PgPool, Postgres, Row, Transaction};

use crate::application::ports::retention_repository::{
    LanguageProfileRetentionRepository, LanguageProfileRetentionRepositoryError,
    RetentionBatchOutcome,
};

/// Compact eligible full operations into binding-free non-reuse tombstones.
///
/// `$1` is authoritative `now` (operation expiry). `$2` is the full-operation retention
/// cutoff (`authorized_at`). `$3` is the bounded batch limit. The selected column list
/// is the tombstone contract only: binding, digest, payload, and correlation columns
/// are never read, returned, or copied.
const COMPACT_EXPIRED_FULL_OPERATIONS_SQL: &str = "
WITH eligible AS (
    SELECT operation_id, product_user_id, expires_at
      FROM language_profile.profile_operations
     WHERE expires_at <= TIMESTAMPTZ 'epoch' + $1 * INTERVAL '1 microsecond'
       AND authorized_at <= TIMESTAMPTZ 'epoch' + $2 * INTERVAL '1 microsecond'
     ORDER BY authorized_at ASC, operation_id ASC
     LIMIT $3
     FOR UPDATE SKIP LOCKED
),
mismatched AS (
    SELECT e.operation_id
      FROM eligible e
      INNER JOIN language_profile.operation_nonreuse_tombstones t
        ON t.operation_id = e.operation_id
     WHERE t.product_user_id IS DISTINCT FROM e.product_user_id
        OR t.expired_at IS DISTINCT FROM e.expires_at
),
inserted AS (
    INSERT INTO language_profile.operation_nonreuse_tombstones(
        operation_id, product_user_id, expired_at)
    SELECT e.operation_id, e.product_user_id, e.expires_at
      FROM eligible e
     WHERE NOT EXISTS (SELECT 1 FROM mismatched)
    ON CONFLICT (operation_id) DO NOTHING
),
deleted AS (
    DELETE FROM language_profile.profile_operations AS op
     USING eligible AS e
     WHERE op.operation_id = e.operation_id
       AND NOT EXISTS (SELECT 1 FROM mismatched)
    RETURNING op.operation_id
)
SELECT
    (SELECT COUNT(*)::bigint FROM mismatched) AS mismatch_count,
    (SELECT COUNT(*)::bigint FROM deleted) AS deleted_count";

/// Delete expired module-owned profile audit facts by `occurred_at` only.
///
/// Owner lookup is account-deletion's job. Retention MUST NOT select by
/// `product_user_id` or `account_binding_id`.
const DELETE_EXPIRED_AUDIT_RECORDS_SQL: &str = "
WITH expired AS (
    SELECT audit_id
      FROM language_profile.profile_audit_records
     WHERE occurred_at <= TIMESTAMPTZ 'epoch' + $1 * INTERVAL '1 microsecond'
     ORDER BY occurred_at ASC, audit_id ASC
     LIMIT $2
     FOR UPDATE SKIP LOCKED
)
DELETE FROM language_profile.profile_audit_records
 WHERE audit_id IN (SELECT audit_id FROM expired)";

/// PostgreSQL implementation of the time-based language-profile retention port.
#[derive(Clone)]
pub struct SqlxLanguageProfileRetentionRepository {
    pool: PgPool,
}

impl SqlxLanguageProfileRetentionRepository {
    #[must_use]
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl LanguageProfileRetentionRepository for SqlxLanguageProfileRetentionRepository {
    async fn compact_expired_full_operations(
        &self,
        now: ServerInstant,
        eligible_before: ServerInstant,
        batch_limit: u32,
    ) -> Result<RetentionBatchOutcome, LanguageProfileRetentionRepositoryError> {
        let limit = bind_batch_limit(batch_limit)?;
        let mut transaction = self.pool.begin().await.map_err(unavailable)?;
        let compacted =
            compact_expired_batch(&mut transaction, now, eligible_before, limit).await?;
        transaction.commit().await.map_err(unavailable)?;
        Ok(compacted)
    }

    async fn delete_expired_audit_records(
        &self,
        occurred_at_cutoff: ServerInstant,
        batch_limit: u32,
    ) -> Result<RetentionBatchOutcome, LanguageProfileRetentionRepositoryError> {
        delete_expired_audit_batch(&self.pool, occurred_at_cutoff, batch_limit).await
    }
}

async fn compact_expired_batch(
    transaction: &mut Transaction<'_, Postgres>,
    now: ServerInstant,
    eligible_before: ServerInstant,
    limit: i64,
) -> Result<RetentionBatchOutcome, LanguageProfileRetentionRepositoryError> {
    let row = sqlx::query(COMPACT_EXPIRED_FULL_OPERATIONS_SQL)
        .bind(now.as_unix_micros())
        .bind(eligible_before.as_unix_micros())
        .bind(limit)
        .fetch_one(&mut **transaction)
        .await
        .map_err(unavailable)?;
    let mismatch_count: i64 = row
        .try_get("mismatch_count")
        .map_err(|_| LanguageProfileRetentionRepositoryError::CorruptStoredState)?;
    let deleted_count: i64 = row
        .try_get("deleted_count")
        .map_err(|_| LanguageProfileRetentionRepositoryError::CorruptStoredState)?;
    if mismatch_count != 0 || deleted_count < 0 {
        return Err(LanguageProfileRetentionRepositoryError::CorruptStoredState);
    }
    Ok(RetentionBatchOutcome::new(
        u64::try_from(deleted_count)
            .map_err(|_| LanguageProfileRetentionRepositoryError::CorruptStoredState)?,
    ))
}

async fn delete_expired_audit_batch(
    pool: &PgPool,
    cutoff: ServerInstant,
    batch_limit: u32,
) -> Result<RetentionBatchOutcome, LanguageProfileRetentionRepositoryError> {
    let limit = bind_batch_limit(batch_limit)?;
    let deleted = sqlx::query(DELETE_EXPIRED_AUDIT_RECORDS_SQL)
        .bind(cutoff.as_unix_micros())
        .bind(limit)
        .execute(pool)
        .await
        .map_err(unavailable)?
        .rows_affected();
    Ok(RetentionBatchOutcome::new(deleted))
}

fn bind_batch_limit(batch_limit: u32) -> Result<i64, LanguageProfileRetentionRepositoryError> {
    if batch_limit == 0 {
        return Err(LanguageProfileRetentionRepositoryError::InvalidBatchLimit);
    }
    Ok(i64::from(batch_limit))
}

fn unavailable(_: sqlx::Error) -> LanguageProfileRetentionRepositoryError {
    LanguageProfileRetentionRepositoryError::Unavailable
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sql_bundle() -> String {
        format!("{COMPACT_EXPIRED_FULL_OPERATIONS_SQL}{DELETE_EXPIRED_AUDIT_RECORDS_SQL}")
    }

    fn sql_bundle_lower() -> String {
        sql_bundle().to_ascii_lowercase()
    }

    #[test]
    fn retention_repository_implements_the_time_based_cleanup_port() {
        fn assert_port<T: LanguageProfileRetentionRepository>() {}
        assert_port::<SqlxLanguageProfileRetentionRepository>();
    }

    #[test]
    fn retention_compact_sql_requires_expiry_and_cleanup_cutoff_without_binding() {
        assert!(COMPACT_EXPIRED_FULL_OPERATIONS_SQL.contains("expires_at <="));
        assert!(COMPACT_EXPIRED_FULL_OPERATIONS_SQL.contains("authorized_at <="));
        assert!(COMPACT_EXPIRED_FULL_OPERATIONS_SQL.contains("LIMIT $3"));
        assert!(COMPACT_EXPIRED_FULL_OPERATIONS_SQL.contains("FOR UPDATE SKIP LOCKED"));
        assert!(
            COMPACT_EXPIRED_FULL_OPERATIONS_SQL
                .contains("DELETE FROM language_profile.profile_operations")
        );
        assert!(
            COMPACT_EXPIRED_FULL_OPERATIONS_SQL
                .contains("INSERT INTO language_profile.operation_nonreuse_tombstones")
        );
        assert!(
            COMPACT_EXPIRED_FULL_OPERATIONS_SQL
                .contains("operation_id, product_user_id, expired_at")
        );
        assert!(
            COMPACT_EXPIRED_FULL_OPERATIONS_SQL
                .contains("SELECT operation_id, product_user_id, expires_at")
        );
        assert!(
            COMPACT_EXPIRED_FULL_OPERATIONS_SQL.contains("mismatch_count")
                && COMPACT_EXPIRED_FULL_OPERATIONS_SQL.contains("deleted_count")
        );
        assert!(!COMPACT_EXPIRED_FULL_OPERATIONS_SQL.contains("account_binding"));
        assert!(!COMPACT_EXPIRED_FULL_OPERATIONS_SQL.contains("canonical_payload_hmac"));
        assert!(!COMPACT_EXPIRED_FULL_OPERATIONS_SQL.contains("payload_hmac_key_id"));
        assert!(!COMPACT_EXPIRED_FULL_OPERATIONS_SQL.contains("onboarding_session"));
        assert!(!COMPACT_EXPIRED_FULL_OPERATIONS_SQL.contains("correlation"));
        assert!(!COMPACT_EXPIRED_FULL_OPERATIONS_SQL.contains("product_user_id ="));
        assert!(
            !COMPACT_EXPIRED_FULL_OPERATIONS_SQL
                .contains("DELETE FROM language_profile.operation_nonreuse_tombstones")
        );
    }

    #[test]
    fn retention_audit_sql_expires_by_occurred_at_never_owner_or_binding_lookup() {
        assert!(DELETE_EXPIRED_AUDIT_RECORDS_SQL.contains("occurred_at <="));
        assert!(DELETE_EXPIRED_AUDIT_RECORDS_SQL.contains("LIMIT $2"));
        assert!(DELETE_EXPIRED_AUDIT_RECORDS_SQL.contains("FOR UPDATE SKIP LOCKED"));
        assert!(
            DELETE_EXPIRED_AUDIT_RECORDS_SQL
                .contains("DELETE FROM language_profile.profile_audit_records")
        );
        assert!(!DELETE_EXPIRED_AUDIT_RECORDS_SQL.contains("product_user_id"));
        assert!(!DELETE_EXPIRED_AUDIT_RECORDS_SQL.contains("account_binding"));
        assert!(!DELETE_EXPIRED_AUDIT_RECORDS_SQL.contains("operation_id"));
        assert!(!DELETE_EXPIRED_AUDIT_RECORDS_SQL.contains("correlation"));
    }

    #[test]
    fn retention_sql_does_not_delete_live_profile_or_tombstones() {
        let sql = sql_bundle();
        assert!(!sql.contains("DELETE FROM language_profile.language_profiles"));
        assert!(!sql.contains("DELETE FROM language_profile.language_sets"));
        assert!(!sql.contains("DELETE FROM language_profile.profile_outbox"));
        assert!(!sql.contains("DELETE FROM language_profile.operation_nonreuse_tombstones"));
        assert!(!sql.contains("UPDATE language_profile.profile_audit_records"));
        for forbidden in ["bearer", "token", "secret", "password", "certificate"] {
            assert!(
                !sql.contains(forbidden),
                "retention SQL must not mention {forbidden}"
            );
        }
    }

    #[test]
    fn retention_queries_never_return_binding_in_telemetry_columns() {
        let sql = sql_bundle_lower();
        for forbidden in [
            "account_binding_id",
            "account_binding",
            "canonical_payload_hmac",
            "payload_hmac_key_id",
            "hash_rule_version",
            "digest",
            "hmac",
        ] {
            assert!(
                !sql.contains(forbidden),
                "retention SQL must not mention {forbidden}"
            );
        }
        assert!(COMPACT_EXPIRED_FULL_OPERATIONS_SQL.contains("AS mismatch_count"));
        assert!(COMPACT_EXPIRED_FULL_OPERATIONS_SQL.contains("AS deleted_count"));
        assert!(!COMPACT_EXPIRED_FULL_OPERATIONS_SQL.contains("RETURNING op.account_binding"));
        assert!(!COMPACT_EXPIRED_FULL_OPERATIONS_SQL.contains("RETURNING account_binding"));
    }

    #[test]
    fn retention_zero_batch_limit_fails_closed() {
        assert_eq!(
            bind_batch_limit(0),
            Err(LanguageProfileRetentionRepositoryError::InvalidBatchLimit)
        );
        assert_eq!(bind_batch_limit(1), Ok(1));
        assert_eq!(bind_batch_limit(256), Ok(256));
    }

    #[test]
    fn retention_outcome_exposes_only_deleted_count() {
        let empty = RetentionBatchOutcome::new(0);
        assert!(empty.is_empty());
        assert_eq!(empty.deleted_count(), 0);
        let batch = RetentionBatchOutcome::new(3);
        assert!(!batch.is_empty());
        assert_eq!(batch.deleted_count(), 3);
        let rendered = format!("{batch:?}");
        assert!(rendered.contains("3"));
        assert!(!rendered.contains("binding"));
        assert!(!rendered.contains("digest"));
        assert!(!rendered.contains("product_user"));
        assert!(!rendered.contains("operation_id"));
    }

    #[test]
    fn retention_unavailable_mapper_is_credential_safe_and_omits_binding() {
        assert_eq!(
            unavailable(sqlx::Error::Protocol(
                "postgres://user:secret@host/db account_binding_id=11111111-1111-4111-8111-111111111111"
                    .into()
            )),
            LanguageProfileRetentionRepositoryError::Unavailable
        );
        let rendered = LanguageProfileRetentionRepositoryError::Unavailable.to_string();
        assert!(!rendered.contains("secret"));
        assert!(!rendered.contains("postgres://"));
        assert!(!rendered.contains("account_binding"));
        assert!(!rendered.contains("11111111"));
        let corrupt = LanguageProfileRetentionRepositoryError::CorruptStoredState.to_string();
        assert!(!corrupt.contains("account_binding"));
        assert!(!corrupt.contains("product_user"));
    }
}
