//! SQLx owner-scoped onboarding deletion adapter (FR-SEC-007, ADR-0002, ADR-0007, CL-001).
//!
//! Lookup authority is solely [`ProductUserId`]. This adapter is account-deletion only: it
//! never expires rows by time. Copied `screen_document_resolutions.account_binding_id` is
//! cleared by deleting the owner-owned resolution row. Draft and compatibility-unavailable
//! rows store no binding and are still deleted as owner personal data. Dependent owner
//! rows are removed first so `ON DELETE RESTRICT` cannot keep a resolution (and its
//! binding) alive. Binding is never a lookup predicate, never rewritten onto another
//! owner, never written into audit details, and never retained as a deleted-binding
//! registry. Existing owner audit links are row-locked before unlink. Audit facts stay
//! append-only aside from clearing `product_user_id`.

use async_trait::async_trait;
use shared_kernel::ProductUserId;
use sqlx::postgres::PgRow;
use sqlx::{PgConnection, PgPool, Postgres, Row, Transaction};

use crate::application::deletion_contribution::{
    DeletionCleanupOutcome, OnboardingDeletionRepository, OnboardingDeletionRepositoryError,
};

const LOCK_SESSIONS_SQL: &str = "
SELECT product_user_id::pg_catalog.text AS product_user_id
  FROM onboarding.onboarding_sessions
 WHERE product_user_id = $1::uuid
 FOR UPDATE";

const LOCK_RESOLUTIONS_SQL: &str = "
SELECT product_user_id::pg_catalog.text AS product_user_id
  FROM onboarding.screen_document_resolutions
 WHERE product_user_id = $1::uuid
 FOR UPDATE";

const LOCK_AUDIT_LINKS_SQL: &str = "
SELECT audit_id::pg_catalog.text AS audit_id
  FROM onboarding.onboarding_audit_records
 WHERE product_user_id = $1::uuid
 FOR UPDATE";

const COUNT_SESSIONS_SQL: &str = "
SELECT COUNT(*)::bigint AS session_count
  FROM onboarding.onboarding_sessions
 WHERE product_user_id = $1::uuid";

const COUNT_ASSIGNMENTS_SQL: &str = "
SELECT COUNT(*)::bigint AS assignment_count
  FROM onboarding.experiment_assignments
 WHERE product_user_id = $1::uuid";

const COUNT_RESOLUTIONS_SQL: &str = "
SELECT COUNT(*)::bigint AS resolution_count
  FROM onboarding.screen_document_resolutions
 WHERE product_user_id = $1::uuid";

const COUNT_EVENTS_SQL: &str = "
SELECT COUNT(*)::bigint AS event_count
  FROM onboarding.onboarding_event_ingestions
 WHERE product_user_id = $1::uuid";

const COUNT_PRODUCT_FACTS_SQL: &str = "
SELECT COUNT(*)::bigint AS product_fact_count
  FROM onboarding.onboarding_product_facts
 WHERE product_user_id = $1::uuid";

const COUNT_EXPOSURES_SQL: &str = "
SELECT COUNT(*)::bigint AS exposure_count
  FROM onboarding.counted_exposures
 WHERE product_user_id = $1::uuid";

const COUNT_COMPLETIONS_SQL: &str = "
SELECT COUNT(*)::bigint AS completion_count
  FROM onboarding.profile_completion_projections
 WHERE product_user_id = $1::uuid";

const COUNT_AUDIT_LINKS_SQL: &str = "
SELECT COUNT(*)::bigint AS audit_link_count
  FROM onboarding.onboarding_audit_records
 WHERE product_user_id = $1::uuid";

const DELETE_EXPOSURES_SQL: &str = "
DELETE FROM onboarding.counted_exposures
 WHERE product_user_id = $1::uuid";

const DELETE_PRODUCT_FACTS_SQL: &str = "
DELETE FROM onboarding.onboarding_product_facts
 WHERE product_user_id = $1::uuid";

const DELETE_COMPLETIONS_SQL: &str = "
DELETE FROM onboarding.profile_completion_projections
 WHERE product_user_id = $1::uuid";

const DELETE_EVENTS_SQL: &str = "
DELETE FROM onboarding.onboarding_event_ingestions
 WHERE product_user_id = $1::uuid";

const DELETE_RESOLUTIONS_SQL: &str = "
DELETE FROM onboarding.screen_document_resolutions
 WHERE product_user_id = $1::uuid";

const DELETE_SESSIONS_SQL: &str = "
DELETE FROM onboarding.onboarding_sessions
 WHERE product_user_id = $1::uuid";

const DELETE_ASSIGNMENTS_SQL: &str = "
DELETE FROM onboarding.experiment_assignments
 WHERE product_user_id = $1::uuid";

const UNLINK_AUDIT_SQL: &str = "
UPDATE onboarding.onboarding_audit_records
   SET product_user_id = NULL
 WHERE product_user_id = $1::uuid";

#[derive(Clone, Copy)]
struct OwnerDeletionInventory {
    sessions: i64,
    assignments: i64,
    resolutions: i64,
    events: i64,
    product_facts: i64,
    exposures: i64,
    completions: i64,
    audit_links: i64,
}

/// PostgreSQL implementation of the owner-scoped onboarding deletion port.
#[derive(Clone)]
pub(crate) struct SqlxOnboardingDeletionRepository {
    pool: PgPool,
}

impl SqlxOnboardingDeletionRepository {
    #[must_use]
    #[allow(
        dead_code,
        reason = "T262 composition and lewo_tests path-include construct this adapter"
    )]
    pub(crate) fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl OnboardingDeletionRepository for SqlxOnboardingDeletionRepository {
    async fn cleanup_and_deidentify(
        &self,
        product_user_id: ProductUserId,
    ) -> Result<DeletionCleanupOutcome, OnboardingDeletionRepositoryError> {
        let mut transaction = self.pool.begin().await.map_err(unavailable)?;
        let outcome = cleanup_in_transaction(&mut transaction, product_user_id).await?;
        transaction.commit().await.map_err(unavailable)?;
        Ok(outcome)
    }
}

async fn cleanup_in_transaction(
    transaction: &mut Transaction<'_, Postgres>,
    product_user_id: ProductUserId,
) -> Result<DeletionCleanupOutcome, OnboardingDeletionRepositoryError> {
    let owner_key = uuid_text(product_user_id.as_bytes());
    // Session/resolution lock order matches create-or-resume mutation. Those tables
    // and audit links already have column UPDATE grants, so FOR UPDATE is allowed.
    // Insert-or-delete tables have no UPDATE grant; DELETE takes the row lock.
    lock_owner_rows(transaction, &owner_key, product_user_id, LOCK_SESSIONS_SQL).await?;
    lock_owner_rows(
        transaction,
        &owner_key,
        product_user_id,
        LOCK_RESOLUTIONS_SQL,
    )
    .await?;
    lock_audit_links(transaction, &owner_key).await?;

    let inventory = OwnerDeletionInventory {
        sessions: count_named(transaction, &owner_key, COUNT_SESSIONS_SQL, "session_count").await?,
        assignments: count_named(
            transaction,
            &owner_key,
            COUNT_ASSIGNMENTS_SQL,
            "assignment_count",
        )
        .await?,
        resolutions: count_named(
            transaction,
            &owner_key,
            COUNT_RESOLUTIONS_SQL,
            "resolution_count",
        )
        .await?,
        events: count_named(transaction, &owner_key, COUNT_EVENTS_SQL, "event_count").await?,
        product_facts: count_named(
            transaction,
            &owner_key,
            COUNT_PRODUCT_FACTS_SQL,
            "product_fact_count",
        )
        .await?,
        exposures: count_named(
            transaction,
            &owner_key,
            COUNT_EXPOSURES_SQL,
            "exposure_count",
        )
        .await?,
        completions: count_named(
            transaction,
            &owner_key,
            COUNT_COMPLETIONS_SQL,
            "completion_count",
        )
        .await?,
        audit_links: count_named(
            transaction,
            &owner_key,
            COUNT_AUDIT_LINKS_SQL,
            "audit_link_count",
        )
        .await?,
    };
    let outcome = classify_cleanup(inventory)?;
    if !matches!(outcome, DeletionCleanupOutcome::Cleaned) {
        return Ok(outcome);
    }

    sqlx::query(DELETE_EXPOSURES_SQL)
        .bind(&owner_key)
        .execute(&mut **transaction)
        .await
        .map_err(unavailable)?;
    sqlx::query(DELETE_PRODUCT_FACTS_SQL)
        .bind(&owner_key)
        .execute(&mut **transaction)
        .await
        .map_err(unavailable)?;
    sqlx::query(DELETE_COMPLETIONS_SQL)
        .bind(&owner_key)
        .execute(&mut **transaction)
        .await
        .map_err(unavailable)?;
    sqlx::query(DELETE_EVENTS_SQL)
        .bind(&owner_key)
        .execute(&mut **transaction)
        .await
        .map_err(unavailable)?;
    sqlx::query(DELETE_RESOLUTIONS_SQL)
        .bind(&owner_key)
        .execute(&mut **transaction)
        .await
        .map_err(unavailable)?;
    sqlx::query(DELETE_SESSIONS_SQL)
        .bind(&owner_key)
        .execute(&mut **transaction)
        .await
        .map_err(unavailable)?;
    sqlx::query(DELETE_ASSIGNMENTS_SQL)
        .bind(&owner_key)
        .execute(&mut **transaction)
        .await
        .map_err(unavailable)?;
    sqlx::query(UNLINK_AUDIT_SQL)
        .bind(&owner_key)
        .execute(&mut **transaction)
        .await
        .map_err(unavailable)?;

    Ok(DeletionCleanupOutcome::Cleaned)
}

async fn lock_owner_rows(
    connection: &mut PgConnection,
    owner_key: &str,
    expected_owner: ProductUserId,
    sql: &'static str,
) -> Result<(), OnboardingDeletionRepositoryError> {
    let rows = sqlx::query(sql)
        .bind(owner_key)
        .fetch_all(connection)
        .await
        .map_err(unavailable)?;
    for row in &rows {
        let stored = parse_product_user_id(column::<String>(row, "product_user_id")?)?;
        if stored != expected_owner {
            return Err(OnboardingDeletionRepositoryError::CorruptStoredState);
        }
    }
    Ok(())
}

async fn lock_audit_links(
    connection: &mut PgConnection,
    owner_key: &str,
) -> Result<(), OnboardingDeletionRepositoryError> {
    sqlx::query(LOCK_AUDIT_LINKS_SQL)
        .bind(owner_key)
        .fetch_all(connection)
        .await
        .map_err(unavailable)?;
    Ok(())
}

async fn count_named(
    connection: &mut PgConnection,
    owner_key: &str,
    sql: &'static str,
    column_name: &str,
) -> Result<i64, OnboardingDeletionRepositoryError> {
    let row = sqlx::query(sql)
        .bind(owner_key)
        .fetch_one(connection)
        .await
        .map_err(unavailable)?;
    column(&row, column_name)
}

fn classify_cleanup(
    inventory: OwnerDeletionInventory,
) -> Result<DeletionCleanupOutcome, OnboardingDeletionRepositoryError> {
    if inventory.sessions < 0
        || inventory.assignments < 0
        || inventory.resolutions < 0
        || inventory.events < 0
        || inventory.product_facts < 0
        || inventory.exposures < 0
        || inventory.completions < 0
        || inventory.audit_links < 0
    {
        return Err(OnboardingDeletionRepositoryError::CorruptStoredState);
    }
    let personal_data_remains = inventory.sessions > 0
        || inventory.assignments > 0
        || inventory.resolutions > 0
        || inventory.events > 0
        || inventory.product_facts > 0
        || inventory.exposures > 0
        || inventory.completions > 0
        || inventory.audit_links > 0;
    if personal_data_remains {
        Ok(DeletionCleanupOutcome::Cleaned)
    } else {
        Ok(DeletionCleanupOutcome::NotApplicable)
    }
}

fn parse_product_user_id(
    value: String,
) -> Result<ProductUserId, OnboardingDeletionRepositoryError> {
    Ok(ProductUserId::from_bytes(parse_uuid(value)?))
}

fn parse_uuid(value: String) -> Result<[u8; 16], OnboardingDeletionRepositoryError> {
    parse_uuid_text(&value).ok_or(OnboardingDeletionRepositoryError::CorruptStoredState)
}

fn column<'r, T>(row: &'r PgRow, name: &str) -> Result<T, OnboardingDeletionRepositoryError>
where
    T: sqlx::Decode<'r, Postgres> + sqlx::Type<Postgres>,
{
    row.try_get(name)
        .map_err(|_| OnboardingDeletionRepositoryError::CorruptStoredState)
}

fn unavailable(_: sqlx::Error) -> OnboardingDeletionRepositoryError {
    OnboardingDeletionRepositoryError::Unavailable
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

fn parse_uuid_text(value: &str) -> Option<[u8; 16]> {
    if value.len() != 36
        || value.as_bytes().get(8) != Some(&b'-')
        || value.as_bytes().get(13) != Some(&b'-')
        || value.as_bytes().get(18) != Some(&b'-')
        || value.as_bytes().get(23) != Some(&b'-')
    {
        return None;
    }
    let compact: String = value
        .chars()
        .filter(|character| *character != '-')
        .collect();
    let mut bytes = [0_u8; 16];
    if compact.len() != 32 {
        return None;
    }
    for (index, chunk) in compact.as_bytes().chunks_exact(2).enumerate() {
        bytes[index] = u8::from_str_radix(std::str::from_utf8(chunk).ok()?, 16).ok()?;
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owner_lookup_sql() -> [&'static str; 11] {
        [
            LOCK_SESSIONS_SQL,
            LOCK_RESOLUTIONS_SQL,
            LOCK_AUDIT_LINKS_SQL,
            COUNT_SESSIONS_SQL,
            COUNT_ASSIGNMENTS_SQL,
            COUNT_RESOLUTIONS_SQL,
            COUNT_EVENTS_SQL,
            COUNT_PRODUCT_FACTS_SQL,
            COUNT_EXPOSURES_SQL,
            COUNT_COMPLETIONS_SQL,
            COUNT_AUDIT_LINKS_SQL,
        ]
    }

    fn sql_bundle() -> String {
        format!(
            "{LOCK_SESSIONS_SQL}{LOCK_RESOLUTIONS_SQL}{LOCK_AUDIT_LINKS_SQL}\
             {COUNT_SESSIONS_SQL}{COUNT_ASSIGNMENTS_SQL}{COUNT_RESOLUTIONS_SQL}{COUNT_EVENTS_SQL}\
             {COUNT_PRODUCT_FACTS_SQL}{COUNT_EXPOSURES_SQL}{COUNT_COMPLETIONS_SQL}{COUNT_AUDIT_LINKS_SQL}\
             {DELETE_EXPOSURES_SQL}{DELETE_PRODUCT_FACTS_SQL}{DELETE_COMPLETIONS_SQL}{DELETE_EVENTS_SQL}\
             {DELETE_RESOLUTIONS_SQL}{DELETE_SESSIONS_SQL}{DELETE_ASSIGNMENTS_SQL}{UNLINK_AUDIT_SQL}"
        )
    }

    #[test]
    fn repository_implements_the_owner_scoped_deletion_port() {
        fn assert_port<T: OnboardingDeletionRepository>() {}
        assert_port::<SqlxOnboardingDeletionRepository>();
    }

    #[test]
    fn owner_lookup_sql_uses_only_product_user_id() {
        for sql in owner_lookup_sql() {
            assert!(
                sql.contains("product_user_id = $1::uuid"),
                "owner lookup must bind ProductUserId only: {sql}"
            );
            assert!(
                !sql.contains("account_binding_id ="),
                "binding must not be an owner lookup predicate: {sql}"
            );
            assert!(!sql.contains("WHERE account_binding"));
            assert!(!sql.contains("AND account_binding"));
        }
        for sql in [
            DELETE_EXPOSURES_SQL,
            DELETE_PRODUCT_FACTS_SQL,
            DELETE_COMPLETIONS_SQL,
            DELETE_EVENTS_SQL,
            DELETE_RESOLUTIONS_SQL,
            DELETE_SESSIONS_SQL,
            DELETE_ASSIGNMENTS_SQL,
            UNLINK_AUDIT_SQL,
        ] {
            assert!(sql.contains("product_user_id = $1::uuid"));
            assert!(!sql.contains("account_binding_id ="));
        }
    }

    #[test]
    fn deletion_clears_resolution_binding_by_removing_owner_rows() {
        let sql = sql_bundle();
        assert!(sql.contains("DELETE FROM onboarding.screen_document_resolutions"));
        assert!(sql.contains("DELETE FROM onboarding.onboarding_sessions"));
        assert!(sql.contains("DELETE FROM onboarding.experiment_assignments"));
        assert!(sql.contains("DELETE FROM onboarding.onboarding_event_ingestions"));
        assert!(sql.contains("DELETE FROM onboarding.onboarding_product_facts"));
        assert!(sql.contains("DELETE FROM onboarding.counted_exposures"));
        assert!(sql.contains("DELETE FROM onboarding.profile_completion_projections"));
        assert!(sql.contains("SET product_user_id = NULL"));
        assert!(LOCK_AUDIT_LINKS_SQL.contains("FROM onboarding.onboarding_audit_records"));
        assert!(LOCK_AUDIT_LINKS_SQL.contains("FOR UPDATE"));
        assert!(LOCK_RESOLUTIONS_SQL.contains("FOR UPDATE"));
        assert!(LOCK_SESSIONS_SQL.contains("FOR UPDATE"));
        assert!(!sql.contains("DELETE FROM onboarding.onboarding_audit_records"));
        assert!(!sql.contains("INSERT INTO onboarding.onboarding_audit_records"));
        assert!(!sql.contains("DELETE FROM onboarding.experiment_configurations"));
        assert!(!sql.contains("DELETE FROM onboarding.experiment_analysis_snapshots"));
        assert!(!sql.contains("UPDATE onboarding.screen_document_resolutions"));
    }

    #[test]
    fn deletion_sql_never_selects_or_logs_binding_or_secrets() {
        let sql = sql_bundle().to_ascii_lowercase();
        for forbidden in [
            "account_binding_id",
            "account_binding",
            "canonical_payload_hmac",
            "payload_hmac_key_id",
            "hash_rule_version",
            "digest",
            "hmac",
            "secret",
            "bearer",
            "token",
            "password",
            "deleted-binding",
            "deleted_binding",
            "registry",
        ] {
            assert!(
                !sql.contains(forbidden),
                "deletion SQL must not mention {forbidden}"
            );
        }
    }

    #[test]
    fn deletion_sql_is_account_deletion_not_time_based_retention() {
        let sql = sql_bundle();
        assert!(!sql.contains("expires_at <"));
        assert!(!sql.contains("eligible_before"));
        assert!(!sql.contains("INTERVAL '90"));
        assert!(!sql.contains("INTERVAL '30"));
    }

    fn empty_inventory() -> OwnerDeletionInventory {
        OwnerDeletionInventory {
            sessions: 0,
            assignments: 0,
            resolutions: 0,
            events: 0,
            product_facts: 0,
            exposures: 0,
            completions: 0,
            audit_links: 0,
        }
    }

    #[test]
    fn classify_cleanup_is_idempotent_and_non_enumerating() {
        assert_eq!(
            classify_cleanup(empty_inventory()),
            Ok(DeletionCleanupOutcome::NotApplicable)
        );
        assert_eq!(
            classify_cleanup(OwnerDeletionInventory {
                resolutions: 1,
                ..empty_inventory()
            }),
            Ok(DeletionCleanupOutcome::Cleaned)
        );
        assert_eq!(
            classify_cleanup(OwnerDeletionInventory {
                sessions: 1,
                ..empty_inventory()
            }),
            Ok(DeletionCleanupOutcome::Cleaned)
        );
        assert_eq!(
            classify_cleanup(OwnerDeletionInventory {
                assignments: 1,
                ..empty_inventory()
            }),
            Ok(DeletionCleanupOutcome::Cleaned)
        );
        assert_eq!(
            classify_cleanup(OwnerDeletionInventory {
                events: 1,
                ..empty_inventory()
            }),
            Ok(DeletionCleanupOutcome::Cleaned)
        );
        assert_eq!(
            classify_cleanup(OwnerDeletionInventory {
                product_facts: 1,
                ..empty_inventory()
            }),
            Ok(DeletionCleanupOutcome::Cleaned)
        );
        assert_eq!(
            classify_cleanup(OwnerDeletionInventory {
                exposures: 1,
                ..empty_inventory()
            }),
            Ok(DeletionCleanupOutcome::Cleaned)
        );
        assert_eq!(
            classify_cleanup(OwnerDeletionInventory {
                completions: 1,
                ..empty_inventory()
            }),
            Ok(DeletionCleanupOutcome::Cleaned)
        );
        assert_eq!(
            classify_cleanup(OwnerDeletionInventory {
                audit_links: 2,
                ..empty_inventory()
            }),
            Ok(DeletionCleanupOutcome::Cleaned)
        );
        assert_eq!(
            classify_cleanup(OwnerDeletionInventory {
                sessions: 1,
                assignments: 1,
                resolutions: 1,
                events: 1,
                product_facts: 1,
                exposures: 1,
                completions: 1,
                audit_links: 1,
            }),
            Ok(DeletionCleanupOutcome::Cleaned)
        );
        assert_eq!(
            classify_cleanup(OwnerDeletionInventory {
                sessions: -1,
                ..empty_inventory()
            }),
            Err(OnboardingDeletionRepositoryError::CorruptStoredState)
        );
        assert_eq!(
            classify_cleanup(OwnerDeletionInventory {
                audit_links: -1,
                ..empty_inventory()
            }),
            Err(OnboardingDeletionRepositoryError::CorruptStoredState)
        );
    }

    #[test]
    fn unavailable_mapper_is_credential_safe_and_omits_binding() {
        assert_eq!(
            unavailable(sqlx::Error::Protocol(
                "postgres://user:secret@host/db account_binding_id=11111111-1111-4111-8111-111111111111"
                    .into()
            )),
            OnboardingDeletionRepositoryError::Unavailable
        );
        let rendered = OnboardingDeletionRepositoryError::Unavailable.to_string();
        assert!(!rendered.contains("secret"));
        assert!(!rendered.contains("postgres://"));
        assert!(!rendered.contains("account_binding"));
        assert!(!rendered.contains("11111111"));
        assert!(!rendered.contains("registry"));
    }
}
