//! SQLx time-based identity retention adapter (CL-001, ADR-0002).
//!
//! This adapter expires rows by server time in bounded batches. Account deletion remains
//! on [`crate::infrastructure::repositories::deletion_repository`]; that adapter never
//! expires rows by time. Tombstone eligibility uses `blocked_until` (re-arm may advance
//! that boundary after an old `created_at`). Authentication secrets and trust material
//! are never queried or logged. Query results are counts only.

use async_trait::async_trait;
use shared_kernel::ServerInstant;
use sqlx::PgPool;

use crate::application::ports::retention_repository::{
    IdentityRetentionRepository, IdentityRetentionRepositoryError, RetentionBatchOutcome,
};

/// Delete expired non-rebinding tombstones whose `blocked_until` is at or before `$1`.
///
/// `created_at` is intentionally absent: a re-armed row stays protected until the
/// current `blocked_until` expires (T074).
const DELETE_EXPIRED_TOMBSTONES_SQL: &str = "
WITH expired AS (
    SELECT identity_digest
      FROM identity_access.deleted_identity_tombstones
     WHERE blocked_until <= TIMESTAMPTZ 'epoch' + $1 * INTERVAL '1 microsecond'
     ORDER BY blocked_until ASC, identity_digest ASC
     LIMIT $2
     FOR UPDATE SKIP LOCKED
)
DELETE FROM identity_access.deleted_identity_tombstones
 WHERE identity_digest IN (SELECT identity_digest FROM expired)";

/// Delete expired module-owned identity audit facts by `occurred_at` only.
///
/// Owner lookup is account-deletion's job. Retention MUST NOT select by
/// `product_user_id`.
const DELETE_EXPIRED_AUDIT_RECORDS_SQL: &str = "
WITH expired AS (
    SELECT audit_id
      FROM identity_access.identity_audit_records
     WHERE occurred_at <= TIMESTAMPTZ 'epoch' + $1 * INTERVAL '1 microsecond'
     ORDER BY occurred_at ASC, audit_id ASC
     LIMIT $2
     FOR UPDATE SKIP LOCKED
)
DELETE FROM identity_access.identity_audit_records
 WHERE audit_id IN (SELECT audit_id FROM expired)";

/// PostgreSQL implementation of the time-based identity retention port.
#[derive(Clone)]
pub struct SqlxIdentityRetentionRepository {
    pool: PgPool,
}

impl SqlxIdentityRetentionRepository {
    #[must_use]
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl IdentityRetentionRepository for SqlxIdentityRetentionRepository {
    async fn delete_expired_tombstones(
        &self,
        now: ServerInstant,
        batch_limit: u32,
    ) -> Result<RetentionBatchOutcome, IdentityRetentionRepositoryError> {
        delete_expired_batch(&self.pool, DELETE_EXPIRED_TOMBSTONES_SQL, now, batch_limit).await
    }

    async fn delete_expired_audit_records(
        &self,
        occurred_at_cutoff: ServerInstant,
        batch_limit: u32,
    ) -> Result<RetentionBatchOutcome, IdentityRetentionRepositoryError> {
        delete_expired_batch(
            &self.pool,
            DELETE_EXPIRED_AUDIT_RECORDS_SQL,
            occurred_at_cutoff,
            batch_limit,
        )
        .await
    }
}

async fn delete_expired_batch(
    pool: &PgPool,
    sql: &'static str,
    cutoff: ServerInstant,
    batch_limit: u32,
) -> Result<RetentionBatchOutcome, IdentityRetentionRepositoryError> {
    let limit = bind_batch_limit(batch_limit)?;
    let deleted = sqlx::query(sql)
        .bind(cutoff.as_unix_micros())
        .bind(limit)
        .execute(pool)
        .await
        .map_err(unavailable)?
        .rows_affected();
    Ok(RetentionBatchOutcome::new(deleted))
}

fn bind_batch_limit(batch_limit: u32) -> Result<i64, IdentityRetentionRepositoryError> {
    if batch_limit == 0 {
        return Err(IdentityRetentionRepositoryError::InvalidBatchLimit);
    }
    Ok(i64::from(batch_limit))
}

fn unavailable(_: sqlx::Error) -> IdentityRetentionRepositoryError {
    IdentityRetentionRepositoryError::Unavailable
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sql_bundle() -> String {
        format!("{DELETE_EXPIRED_TOMBSTONES_SQL}{DELETE_EXPIRED_AUDIT_RECORDS_SQL}")
    }

    #[test]
    fn retention_tombstone_sql_expires_by_blocked_until_never_created_at() {
        assert!(DELETE_EXPIRED_TOMBSTONES_SQL.contains("blocked_until <="));
        assert!(DELETE_EXPIRED_TOMBSTONES_SQL.contains("LIMIT $2"));
        assert!(DELETE_EXPIRED_TOMBSTONES_SQL.contains("FOR UPDATE SKIP LOCKED"));
        assert!(
            DELETE_EXPIRED_TOMBSTONES_SQL
                .contains("DELETE FROM identity_access.deleted_identity_tombstones")
        );
        assert!(!DELETE_EXPIRED_TOMBSTONES_SQL.contains("created_at"));
        assert!(!DELETE_EXPIRED_TOMBSTONES_SQL.contains("product_user_id"));
        assert!(!DELETE_EXPIRED_TOMBSTONES_SQL.contains("account_binding"));
    }

    #[test]
    fn retention_audit_sql_expires_by_occurred_at_never_owner_lookup() {
        assert!(DELETE_EXPIRED_AUDIT_RECORDS_SQL.contains("occurred_at <="));
        assert!(DELETE_EXPIRED_AUDIT_RECORDS_SQL.contains("LIMIT $2"));
        assert!(DELETE_EXPIRED_AUDIT_RECORDS_SQL.contains("FOR UPDATE SKIP LOCKED"));
        assert!(
            DELETE_EXPIRED_AUDIT_RECORDS_SQL
                .contains("DELETE FROM identity_access.identity_audit_records")
        );
        assert!(!DELETE_EXPIRED_AUDIT_RECORDS_SQL.contains("product_user_id"));
        assert!(!DELETE_EXPIRED_AUDIT_RECORDS_SQL.contains("account_binding"));
        assert!(!DELETE_EXPIRED_AUDIT_RECORDS_SQL.contains("issuer"));
        assert!(!DELETE_EXPIRED_AUDIT_RECORDS_SQL.contains("subject"));
    }

    #[test]
    fn retention_sql_does_not_delete_account_principal_rows() {
        let sql = sql_bundle();
        assert!(!sql.contains("DELETE FROM identity_access.product_users"));
        assert!(!sql.contains("DELETE FROM identity_access.policy_principals"));
        assert!(!sql.contains("DELETE FROM identity_access.external_identity_mappings"));
        assert!(!sql.contains("DELETE FROM identity_access.account_policy_states"));
        for forbidden in ["bearer", "token", "secret", "password", "certificate"] {
            assert!(
                !sql.contains(forbidden),
                "retention SQL must not mention {forbidden}"
            );
        }
    }

    #[test]
    fn retention_zero_batch_limit_fails_closed() {
        assert_eq!(
            bind_batch_limit(0),
            Err(IdentityRetentionRepositoryError::InvalidBatchLimit)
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
        assert!(!rendered.contains("digest"));
        assert!(!rendered.contains("subject"));
        assert!(!rendered.contains("product_user"));
    }

    #[test]
    fn retention_unavailable_mapper_is_credential_safe() {
        assert_eq!(
            unavailable(sqlx::Error::Protocol(
                "postgres://user:secret@host/db".into()
            )),
            IdentityRetentionRepositoryError::Unavailable
        );
        let rendered = IdentityRetentionRepositoryError::Unavailable.to_string();
        assert!(!rendered.contains("secret"));
        assert!(!rendered.contains("postgres://"));
        assert!(!rendered.contains("subject"));
    }
}
