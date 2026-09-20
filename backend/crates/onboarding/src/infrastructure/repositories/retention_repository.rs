//! SQLx time-based onboarding retention adapter (CL-001, ADR-0002).
//!
//! This adapter expires rows by server time in bounded batches. Account deletion
//! remains on [`crate::infrastructure::repositories::deletion_repository`]; that
//! adapter never expires rows by time. Copied `screen_document_resolutions.account_binding_id`
//! disappears only when the resolution row is deleted. Query results are counts only
//! and never include binding. Feature and experiment configuration are never deleted.
//!
//! Batches are `DELETE … WHERE pk IN (SELECT pk … LIMIT $2)`. That is executable by
//! `lewo_onboarding` with SELECT+DELETE (RV-SEC-004). Row-level update locks are
//! forbidden here: most retained tables have no UPDATE grant, and PostgreSQL lock
//! clauses require one. Concurrent overlapping deletes serialize on the DELETE row
//! lock and are idempotent.

use async_trait::async_trait;
use shared_kernel::ServerInstant;
use sqlx::PgPool;

use crate::application::ports::retention_repository::{
    OnboardingRetentionRepository, OnboardingRetentionRepositoryError, RetentionBatchOutcome,
};

/// Delete expired counted exposures by `received_at` only.
const DELETE_EXPIRED_COUNTED_EXPOSURES_SQL: &str = "
WITH expired AS (
    SELECT counted_exposure_id
      FROM onboarding.counted_exposures
     WHERE received_at <= TIMESTAMPTZ 'epoch' + $1 * INTERVAL '1 microsecond'
     ORDER BY received_at ASC, counted_exposure_id ASC
     LIMIT $2
)
DELETE FROM onboarding.counted_exposures
 WHERE counted_exposure_id IN (SELECT counted_exposure_id FROM expired)";

/// Delete expired product facts by `received_at` only.
const DELETE_EXPIRED_PRODUCT_FACTS_SQL: &str = "
WITH expired AS (
    SELECT fact_id
      FROM onboarding.onboarding_product_facts
     WHERE received_at <= TIMESTAMPTZ 'epoch' + $1 * INTERVAL '1 microsecond'
     ORDER BY received_at ASC, fact_id ASC
     LIMIT $2
)
DELETE FROM onboarding.onboarding_product_facts
 WHERE fact_id IN (SELECT fact_id FROM expired)";

/// Delete expired event ingestions by server `created_at` only.
const DELETE_EXPIRED_EVENT_INGESTIONS_SQL: &str = "
WITH expired AS (
    SELECT event_id
      FROM onboarding.onboarding_event_ingestions
     WHERE created_at <= TIMESTAMPTZ 'epoch' + $1 * INTERVAL '1 microsecond'
     ORDER BY created_at ASC, event_id ASC
     LIMIT $2
)
DELETE FROM onboarding.onboarding_event_ingestions
 WHERE event_id IN (SELECT event_id FROM expired)";

/// Delete expired completion projections by `accepted_at` only.
const DELETE_EXPIRED_COMPLETION_PROJECTIONS_SQL: &str = "
WITH expired AS (
    SELECT language_set_id
      FROM onboarding.profile_completion_projections
     WHERE accepted_at <= TIMESTAMPTZ 'epoch' + $1 * INTERVAL '1 microsecond'
     ORDER BY accepted_at ASC, language_set_id ASC
     LIMIT $2
)
DELETE FROM onboarding.profile_completion_projections
 WHERE language_set_id IN (SELECT language_set_id FROM expired)";

/// Delete expired document metadata by `created_at` only.
///
/// Issued cache expiry is not the retention predicate. Binding is never selected.
/// Event ingestions that still reference the document keep the row.
const DELETE_EXPIRED_SCREEN_DOCUMENT_RESOLUTIONS_SQL: &str = "
WITH expired AS (
    SELECT document_id
      FROM onboarding.screen_document_resolutions AS resolution
     WHERE created_at <= TIMESTAMPTZ 'epoch' + $1 * INTERVAL '1 microsecond'
       AND NOT EXISTS (
            SELECT 1
              FROM onboarding.onboarding_event_ingestions AS ingestion
             WHERE ingestion.document_id = resolution.document_id
       )
     ORDER BY created_at ASC, document_id ASC
     LIMIT $2
)
DELETE FROM onboarding.screen_document_resolutions
 WHERE document_id IN (SELECT document_id FROM expired)";

/// Delete expired assignments by `assigned_at` only when no dependents remain.
const DELETE_EXPIRED_ASSIGNMENTS_SQL: &str = "
WITH expired AS (
    SELECT assignment_id
      FROM onboarding.experiment_assignments AS assignment
     WHERE assigned_at <= TIMESTAMPTZ 'epoch' + $1 * INTERVAL '1 microsecond'
       AND NOT EXISTS (
            SELECT 1
              FROM onboarding.screen_document_resolutions AS resolution
             WHERE resolution.assignment_id = assignment.assignment_id
       )
       AND NOT EXISTS (
            SELECT 1
              FROM onboarding.onboarding_event_ingestions AS ingestion
             WHERE ingestion.assignment_id = assignment.assignment_id
       )
       AND NOT EXISTS (
            SELECT 1
              FROM onboarding.counted_exposures AS exposure
             WHERE exposure.assignment_id = assignment.assignment_id
       )
     ORDER BY assigned_at ASC, assignment_id ASC
     LIMIT $2
)
DELETE FROM onboarding.experiment_assignments
 WHERE assignment_id IN (SELECT assignment_id FROM expired)";

/// Delete expired sessions by `created_at` only when no dependents remain.
const DELETE_EXPIRED_SESSIONS_SQL: &str = "
WITH expired AS (
    SELECT onboarding_session_id
      FROM onboarding.onboarding_sessions AS onboarding_session
     WHERE created_at <= TIMESTAMPTZ 'epoch' + $1 * INTERVAL '1 microsecond'
       AND NOT EXISTS (
            SELECT 1
              FROM onboarding.screen_document_resolutions AS resolution
             WHERE resolution.onboarding_session_id = onboarding_session.onboarding_session_id
       )
       AND NOT EXISTS (
            SELECT 1
              FROM onboarding.onboarding_event_ingestions AS ingestion
             WHERE ingestion.onboarding_session_id = onboarding_session.onboarding_session_id
       )
       AND NOT EXISTS (
            SELECT 1
              FROM onboarding.onboarding_product_facts AS fact
             WHERE fact.onboarding_session_id = onboarding_session.onboarding_session_id
       )
       AND NOT EXISTS (
            SELECT 1
              FROM onboarding.counted_exposures AS exposure
             WHERE exposure.onboarding_session_id = onboarding_session.onboarding_session_id
       )
       AND NOT EXISTS (
            SELECT 1
              FROM onboarding.profile_completion_projections AS completion
             WHERE completion.onboarding_session_id = onboarding_session.onboarding_session_id
       )
     ORDER BY created_at ASC, onboarding_session_id ASC
     LIMIT $2
)
DELETE FROM onboarding.onboarding_sessions
 WHERE onboarding_session_id IN (SELECT onboarding_session_id FROM expired)";

/// Delete expired analysis snapshots by `expires_at` only.
const DELETE_EXPIRED_ANALYSIS_SNAPSHOTS_SQL: &str = "
WITH expired AS (
    SELECT analysis_snapshot_id
      FROM onboarding.experiment_analysis_snapshots
     WHERE expires_at <= TIMESTAMPTZ 'epoch' + $1 * INTERVAL '1 microsecond'
     ORDER BY expires_at ASC, analysis_snapshot_id ASC
     LIMIT $2
)
DELETE FROM onboarding.experiment_analysis_snapshots
 WHERE analysis_snapshot_id IN (SELECT analysis_snapshot_id FROM expired)";

/// Delete expired module-owned onboarding audit facts by `occurred_at` only.
///
/// Owner lookup is account-deletion's job. Retention MUST NOT select by
/// `product_user_id` or `account_binding_id`.
const DELETE_EXPIRED_AUDIT_RECORDS_SQL: &str = "
WITH expired AS (
    SELECT audit_id
      FROM onboarding.onboarding_audit_records
     WHERE occurred_at <= TIMESTAMPTZ 'epoch' + $1 * INTERVAL '1 microsecond'
     ORDER BY occurred_at ASC, audit_id ASC
     LIMIT $2
)
DELETE FROM onboarding.onboarding_audit_records
 WHERE audit_id IN (SELECT audit_id FROM expired)";

/// PostgreSQL implementation of the time-based onboarding retention port.
#[derive(Clone)]
pub struct SqlxOnboardingRetentionRepository {
    pool: PgPool,
}

impl SqlxOnboardingRetentionRepository {
    #[must_use]
    #[allow(
        dead_code,
        reason = "T266 crate registration; cleanup services construct this adapter"
    )]
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl OnboardingRetentionRepository for SqlxOnboardingRetentionRepository {
    async fn delete_expired_counted_exposures(
        &self,
        received_at_cutoff: ServerInstant,
        batch_limit: u32,
    ) -> Result<RetentionBatchOutcome, OnboardingRetentionRepositoryError> {
        delete_expired_batch(
            &self.pool,
            DELETE_EXPIRED_COUNTED_EXPOSURES_SQL,
            received_at_cutoff,
            batch_limit,
        )
        .await
    }

    async fn delete_expired_product_facts(
        &self,
        received_at_cutoff: ServerInstant,
        batch_limit: u32,
    ) -> Result<RetentionBatchOutcome, OnboardingRetentionRepositoryError> {
        delete_expired_batch(
            &self.pool,
            DELETE_EXPIRED_PRODUCT_FACTS_SQL,
            received_at_cutoff,
            batch_limit,
        )
        .await
    }

    async fn delete_expired_event_ingestions(
        &self,
        created_at_cutoff: ServerInstant,
        batch_limit: u32,
    ) -> Result<RetentionBatchOutcome, OnboardingRetentionRepositoryError> {
        delete_expired_batch(
            &self.pool,
            DELETE_EXPIRED_EVENT_INGESTIONS_SQL,
            created_at_cutoff,
            batch_limit,
        )
        .await
    }

    async fn delete_expired_completion_projections(
        &self,
        accepted_at_cutoff: ServerInstant,
        batch_limit: u32,
    ) -> Result<RetentionBatchOutcome, OnboardingRetentionRepositoryError> {
        delete_expired_batch(
            &self.pool,
            DELETE_EXPIRED_COMPLETION_PROJECTIONS_SQL,
            accepted_at_cutoff,
            batch_limit,
        )
        .await
    }

    async fn delete_expired_screen_document_resolutions(
        &self,
        created_at_cutoff: ServerInstant,
        batch_limit: u32,
    ) -> Result<RetentionBatchOutcome, OnboardingRetentionRepositoryError> {
        delete_expired_batch(
            &self.pool,
            DELETE_EXPIRED_SCREEN_DOCUMENT_RESOLUTIONS_SQL,
            created_at_cutoff,
            batch_limit,
        )
        .await
    }

    async fn delete_expired_assignments(
        &self,
        assigned_at_cutoff: ServerInstant,
        batch_limit: u32,
    ) -> Result<RetentionBatchOutcome, OnboardingRetentionRepositoryError> {
        delete_expired_batch(
            &self.pool,
            DELETE_EXPIRED_ASSIGNMENTS_SQL,
            assigned_at_cutoff,
            batch_limit,
        )
        .await
    }

    async fn delete_expired_sessions(
        &self,
        created_at_cutoff: ServerInstant,
        batch_limit: u32,
    ) -> Result<RetentionBatchOutcome, OnboardingRetentionRepositoryError> {
        delete_expired_batch(
            &self.pool,
            DELETE_EXPIRED_SESSIONS_SQL,
            created_at_cutoff,
            batch_limit,
        )
        .await
    }

    async fn delete_expired_analysis_snapshots(
        &self,
        now: ServerInstant,
        batch_limit: u32,
    ) -> Result<RetentionBatchOutcome, OnboardingRetentionRepositoryError> {
        delete_expired_batch(
            &self.pool,
            DELETE_EXPIRED_ANALYSIS_SNAPSHOTS_SQL,
            now,
            batch_limit,
        )
        .await
    }

    async fn delete_expired_audit_records(
        &self,
        occurred_at_cutoff: ServerInstant,
        batch_limit: u32,
    ) -> Result<RetentionBatchOutcome, OnboardingRetentionRepositoryError> {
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
) -> Result<RetentionBatchOutcome, OnboardingRetentionRepositoryError> {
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

fn bind_batch_limit(batch_limit: u32) -> Result<i64, OnboardingRetentionRepositoryError> {
    if batch_limit == 0 {
        return Err(OnboardingRetentionRepositoryError::InvalidBatchLimit);
    }
    Ok(i64::from(batch_limit))
}

fn unavailable(_: sqlx::Error) -> OnboardingRetentionRepositoryError {
    OnboardingRetentionRepositoryError::Unavailable
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sql_bundle() -> String {
        format!(
            "{DELETE_EXPIRED_COUNTED_EXPOSURES_SQL}\
             {DELETE_EXPIRED_PRODUCT_FACTS_SQL}\
             {DELETE_EXPIRED_EVENT_INGESTIONS_SQL}\
             {DELETE_EXPIRED_COMPLETION_PROJECTIONS_SQL}\
             {DELETE_EXPIRED_SCREEN_DOCUMENT_RESOLUTIONS_SQL}\
             {DELETE_EXPIRED_ASSIGNMENTS_SQL}\
             {DELETE_EXPIRED_SESSIONS_SQL}\
             {DELETE_EXPIRED_ANALYSIS_SNAPSHOTS_SQL}\
             {DELETE_EXPIRED_AUDIT_RECORDS_SQL}"
        )
    }

    fn sql_bundle_lower() -> String {
        sql_bundle().to_ascii_lowercase()
    }

    fn time_based_sql() -> [&'static str; 9] {
        [
            DELETE_EXPIRED_COUNTED_EXPOSURES_SQL,
            DELETE_EXPIRED_PRODUCT_FACTS_SQL,
            DELETE_EXPIRED_EVENT_INGESTIONS_SQL,
            DELETE_EXPIRED_COMPLETION_PROJECTIONS_SQL,
            DELETE_EXPIRED_SCREEN_DOCUMENT_RESOLUTIONS_SQL,
            DELETE_EXPIRED_ASSIGNMENTS_SQL,
            DELETE_EXPIRED_SESSIONS_SQL,
            DELETE_EXPIRED_ANALYSIS_SNAPSHOTS_SQL,
            DELETE_EXPIRED_AUDIT_RECORDS_SQL,
        ]
    }

    #[test]
    fn retention_repository_implements_the_time_based_cleanup_port() {
        fn assert_port<T: OnboardingRetentionRepository>() {}
        assert_port::<SqlxOnboardingRetentionRepository>();
    }

    #[test]
    fn retention_every_cleanup_delete_is_time_bounded_without_update_locks() {
        for sql in time_based_sql() {
            assert!(sql.contains("TIMESTAMPTZ 'epoch' + $1 * INTERVAL '1 microsecond'"));
            assert!(sql.contains("LIMIT $2"));
            assert!(sql.contains("DELETE FROM onboarding."));
            assert!(!sql.contains("FOR UPDATE"));
            assert!(!sql.contains("SKIP LOCKED"));
            assert!(!sql.contains("product_user_id"));
            assert!(!sql.contains("account_binding"));
        }
    }

    #[test]
    fn retention_analytics_sql_expires_by_server_time_columns() {
        assert!(DELETE_EXPIRED_COUNTED_EXPOSURES_SQL.contains("received_at <="));
        assert!(
            DELETE_EXPIRED_COUNTED_EXPOSURES_SQL
                .contains("DELETE FROM onboarding.counted_exposures")
        );
        assert!(DELETE_EXPIRED_PRODUCT_FACTS_SQL.contains("received_at <="));
        assert!(
            DELETE_EXPIRED_PRODUCT_FACTS_SQL
                .contains("DELETE FROM onboarding.onboarding_product_facts")
        );
        assert!(DELETE_EXPIRED_EVENT_INGESTIONS_SQL.contains("created_at <="));
        assert!(
            DELETE_EXPIRED_EVENT_INGESTIONS_SQL
                .contains("DELETE FROM onboarding.onboarding_event_ingestions")
        );
        assert!(DELETE_EXPIRED_COMPLETION_PROJECTIONS_SQL.contains("accepted_at <="));
        assert!(
            DELETE_EXPIRED_COMPLETION_PROJECTIONS_SQL
                .contains("DELETE FROM onboarding.profile_completion_projections")
        );
        assert!(DELETE_EXPIRED_ASSIGNMENTS_SQL.contains("assigned_at <="));
        assert!(
            DELETE_EXPIRED_ASSIGNMENTS_SQL
                .contains("DELETE FROM onboarding.experiment_assignments")
        );
        assert!(DELETE_EXPIRED_SESSIONS_SQL.contains("created_at <="));
        assert!(DELETE_EXPIRED_SESSIONS_SQL.contains("DELETE FROM onboarding.onboarding_sessions"));
    }

    #[test]
    fn retention_document_sql_expires_by_created_at_never_cache_expiry_or_binding() {
        assert!(DELETE_EXPIRED_SCREEN_DOCUMENT_RESOLUTIONS_SQL.contains("created_at <="));
        assert!(
            DELETE_EXPIRED_SCREEN_DOCUMENT_RESOLUTIONS_SQL
                .contains("DELETE FROM onboarding.screen_document_resolutions")
        );
        assert!(DELETE_EXPIRED_SCREEN_DOCUMENT_RESOLUTIONS_SQL.contains("NOT EXISTS"));
        assert!(!DELETE_EXPIRED_SCREEN_DOCUMENT_RESOLUTIONS_SQL.contains("expires_at"));
        assert!(!DELETE_EXPIRED_SCREEN_DOCUMENT_RESOLUTIONS_SQL.contains("account_binding"));
        assert!(!DELETE_EXPIRED_SCREEN_DOCUMENT_RESOLUTIONS_SQL.contains("UPDATE onboarding."));
        assert!(!DELETE_EXPIRED_SCREEN_DOCUMENT_RESOLUTIONS_SQL.contains("SET "));
    }

    #[test]
    fn retention_snapshot_sql_expires_by_expires_at_never_owner_lookup() {
        assert!(DELETE_EXPIRED_ANALYSIS_SNAPSHOTS_SQL.contains("expires_at <="));
        assert!(
            DELETE_EXPIRED_ANALYSIS_SNAPSHOTS_SQL
                .contains("DELETE FROM onboarding.experiment_analysis_snapshots")
        );
        assert!(!DELETE_EXPIRED_ANALYSIS_SNAPSHOTS_SQL.contains("product_user_id"));
        assert!(!DELETE_EXPIRED_ANALYSIS_SNAPSHOTS_SQL.contains("account_binding"));
    }

    #[test]
    fn retention_audit_sql_expires_by_occurred_at_never_owner_or_binding_lookup() {
        assert!(DELETE_EXPIRED_AUDIT_RECORDS_SQL.contains("occurred_at <="));
        assert!(DELETE_EXPIRED_AUDIT_RECORDS_SQL.contains("LIMIT $2"));
        assert!(!DELETE_EXPIRED_AUDIT_RECORDS_SQL.contains("FOR UPDATE"));
        assert!(
            DELETE_EXPIRED_AUDIT_RECORDS_SQL
                .contains("DELETE FROM onboarding.onboarding_audit_records")
        );
        assert!(!DELETE_EXPIRED_AUDIT_RECORDS_SQL.contains("product_user_id"));
        assert!(!DELETE_EXPIRED_AUDIT_RECORDS_SQL.contains("account_binding"));
        assert!(!DELETE_EXPIRED_AUDIT_RECORDS_SQL.contains("SET product_user_id"));
    }

    #[test]
    fn retention_sql_does_not_delete_configuration_or_rewrite_binding() {
        let sql = sql_bundle();
        assert!(!sql.contains("DELETE FROM onboarding.onboarding_feature_configurations"));
        assert!(!sql.contains("DELETE FROM onboarding.experiment_configurations"));
        assert!(!sql.contains("UPDATE onboarding.screen_document_resolutions"));
        assert!(!sql.contains("SET account_binding"));
        assert!(!sql.contains("product_user_id ="));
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
        assert!(!sql.contains("returning"));
    }

    #[test]
    fn retention_parent_row_sql_waits_for_dependents() {
        assert!(DELETE_EXPIRED_SCREEN_DOCUMENT_RESOLUTIONS_SQL.contains("NOT EXISTS"));
        assert!(DELETE_EXPIRED_ASSIGNMENTS_SQL.contains("NOT EXISTS"));
        assert!(DELETE_EXPIRED_SESSIONS_SQL.contains("NOT EXISTS"));
    }

    #[test]
    fn retention_zero_batch_limit_fails_closed() {
        assert_eq!(
            bind_batch_limit(0),
            Err(OnboardingRetentionRepositoryError::InvalidBatchLimit)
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
        assert!(!rendered.contains("session"));
        assert!(!rendered.contains("document"));
    }

    #[test]
    fn retention_unavailable_mapper_is_credential_safe_and_omits_binding() {
        assert_eq!(
            unavailable(sqlx::Error::Protocol(
                "postgres://user:secret@host/db account_binding_id=11111111-1111-4111-8111-111111111111"
                    .into()
            )),
            OnboardingRetentionRepositoryError::Unavailable
        );
        let rendered = OnboardingRetentionRepositoryError::Unavailable.to_string();
        assert!(!rendered.contains("secret"));
        assert!(!rendered.contains("postgres://"));
        assert!(!rendered.contains("account_binding"));
        assert!(!rendered.contains("11111111"));
        let corrupt = OnboardingRetentionRepositoryError::CorruptStoredState.to_string();
        assert!(!corrupt.contains("account_binding"));
        assert!(!corrupt.contains("product_user"));
    }
}
