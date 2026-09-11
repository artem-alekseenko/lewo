//! SQLx owner-scoped language-profile deletion adapter (FR-SEC-007, ADR-0002, ADR-0007, CL-001).
//!
//! Lookup authority is solely [`ProductUserId`]. This adapter is account-deletion only: it
//! never expires rows by time. The profile-head `account_binding_id` is cleared by deleting
//! the head row. Copied `profile_operations.account_binding_id` is cleared by compacting
//! each full row into a binding-free `operation_nonreuse_tombstones` record. Tombstones are
//! retained as FR-OFF-011 non-reuse integrity state. Binding is never a lookup predicate,
//! never copied into a tombstone, never written into audit details, and never retained as
//! a deleted-binding registry. Existing owner audit links are row-locked before unlink.
//! Independent audit appends share-lock the live profile head, so they wait for this
//! transaction and cannot persist `product_user_id` after the head is deleted.

use async_trait::async_trait;
use shared_kernel::{ProductUserId, ServerInstant};
use sqlx::postgres::PgRow;
use sqlx::{PgConnection, PgPool, Postgres, Row, Transaction};

use crate::application::authorize_profile_operation::ProfileOperationId;
use crate::application::compact_operations::OperationTombstoneContribution;
use crate::application::deletion_contribution::{
    DeletionCleanupOutcome, LanguageProfileDeletionCleanup, LanguageProfileDeletionRepository,
    LanguageProfileDeletionRepositoryError,
};

const LOAD_PROFILE_HEAD_SQL: &str = "
SELECT product_user_id::pg_catalog.text AS product_user_id
  FROM language_profile.language_profiles
 WHERE product_user_id = $1::uuid
 LIMIT 2
 FOR UPDATE";

const LOAD_FULL_OPERATIONS_SQL: &str = "
SELECT operation_id::pg_catalog.text AS operation_id,
       product_user_id::pg_catalog.text AS product_user_id,
       (EXTRACT(EPOCH FROM expires_at) * 1000000)::bigint AS expires_at_micros
  FROM language_profile.profile_operations
 WHERE product_user_id = $1::uuid
 ORDER BY operation_id ASC
 FOR UPDATE";

const LOAD_TOMBSTONES_SQL: &str = "
SELECT operation_id::pg_catalog.text AS operation_id,
       product_user_id::pg_catalog.text AS product_user_id,
       (EXTRACT(EPOCH FROM expired_at) * 1000000)::bigint AS expired_at_micros
  FROM language_profile.operation_nonreuse_tombstones
 WHERE product_user_id = $1::uuid
 ORDER BY expired_at ASC, operation_id ASC";

const LOAD_TOMBSTONE_BY_OPERATION_SQL: &str = "
SELECT product_user_id::pg_catalog.text AS product_user_id,
       (EXTRACT(EPOCH FROM expired_at) * 1000000)::bigint AS expired_at_micros
  FROM language_profile.operation_nonreuse_tombstones
 WHERE operation_id = $1::uuid";

const COUNT_LANGUAGE_SETS_SQL: &str = "
SELECT COUNT(*)::bigint AS language_set_count
  FROM language_profile.language_sets
 WHERE product_user_id = $1::uuid";

const COUNT_OUTBOX_SQL: &str = "
SELECT COUNT(*)::bigint AS outbox_count
  FROM language_profile.profile_outbox
 WHERE product_user_id = $1::uuid";

const COUNT_AUDIT_LINKS_SQL: &str = "
SELECT COUNT(*)::bigint AS audit_link_count
  FROM language_profile.profile_audit_records
 WHERE product_user_id = $1::uuid";

const LOCK_AUDIT_LINKS_SQL: &str = "
SELECT audit_id::pg_catalog.text AS audit_id
  FROM language_profile.profile_audit_records
 WHERE product_user_id = $1::uuid
 FOR UPDATE";

const INSERT_TOMBSTONE_SQL: &str = "
INSERT INTO language_profile.operation_nonreuse_tombstones(
    operation_id, product_user_id, expired_at)
VALUES (
    $1::uuid, $2::uuid,
    TIMESTAMPTZ 'epoch' + $3 * INTERVAL '1 microsecond')
ON CONFLICT (operation_id) DO NOTHING";

const DELETE_ONE_OPERATION_SQL: &str = "
DELETE FROM language_profile.profile_operations
 WHERE operation_id = $1::uuid
   AND product_user_id = $2::uuid";

const CLEAR_HEAD_POINTER_SQL: &str = "
UPDATE language_profile.language_profiles
   SET active_language_set_id = NULL,
       active_version = 0
 WHERE product_user_id = $1::uuid";

const DELETE_LANGUAGE_SETS_SQL: &str = "
DELETE FROM language_profile.language_sets
 WHERE product_user_id = $1::uuid";

const DELETE_OUTBOX_SQL: &str = "
DELETE FROM language_profile.profile_outbox
 WHERE product_user_id = $1::uuid";

const UNLINK_AUDIT_SQL: &str = "
UPDATE language_profile.profile_audit_records
   SET product_user_id = NULL
 WHERE product_user_id = $1::uuid";

const DELETE_PROFILE_HEAD_SQL: &str = "
DELETE FROM language_profile.language_profiles
 WHERE product_user_id = $1::uuid";

struct StoredOperation {
    operation_id: [u8; 16],
    expires_at: ServerInstant,
}

struct StoredTombstone {
    operation_id: [u8; 16],
    product_user_id: ProductUserId,
    expired_at: ServerInstant,
}

/// PostgreSQL implementation of the owner-scoped language-profile deletion port.
#[derive(Clone)]
pub(crate) struct SqlxLanguageProfileDeletionRepository {
    pool: PgPool,
}

impl SqlxLanguageProfileDeletionRepository {
    #[must_use]
    pub(crate) fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl LanguageProfileDeletionRepository for SqlxLanguageProfileDeletionRepository {
    async fn cleanup_and_deidentify(
        &self,
        product_user_id: ProductUserId,
    ) -> Result<LanguageProfileDeletionCleanup, LanguageProfileDeletionRepositoryError> {
        let mut transaction = self.pool.begin().await.map_err(unavailable)?;
        let cleanup = cleanup_in_transaction(&mut transaction, product_user_id).await?;
        transaction.commit().await.map_err(unavailable)?;
        Ok(cleanup)
    }
}

async fn cleanup_in_transaction(
    transaction: &mut Transaction<'_, Postgres>,
    product_user_id: ProductUserId,
) -> Result<LanguageProfileDeletionCleanup, LanguageProfileDeletionRepositoryError> {
    let owner_key = uuid_text(product_user_id.as_bytes());
    // Operation-then-head lock order matches mutation (ADR-0002) so concurrent
    // authorization cannot deadlock with account deletion. The head lock is also
    // the gate for independent owner-linked audit inserts (`FOR SHARE` in the
    // audit adapter): they wait here, then persist unlinked once the head is gone.
    let _locked_operations = load_full_operations(transaction, &owner_key, product_user_id).await?;
    let profile_exists = load_profile_head(transaction, &owner_key, product_user_id).await?;
    lock_audit_links(transaction, &owner_key).await?;
    let operations = load_full_operations(transaction, &owner_key, product_user_id).await?;
    let tombstones = load_tombstones(transaction, &owner_key, product_user_id).await?;
    let language_set_count = count_language_sets(transaction, &owner_key).await?;
    let outbox_count = count_outbox(transaction, &owner_key).await?;
    let audit_links = count_audit_links(transaction, &owner_key).await?;
    let outcome = classify_cleanup(
        profile_exists,
        operations.len(),
        language_set_count,
        outbox_count,
        audit_links,
        tombstones.len(),
    )?;
    if !matches!(outcome, DeletionCleanupOutcome::Cleaned) {
        return Ok(LanguageProfileDeletionCleanup::new(
            outcome,
            contributions(tombstones),
        ));
    }

    for operation in &operations {
        compact_full_operation(transaction, product_user_id, operation).await?;
    }

    sqlx::query(CLEAR_HEAD_POINTER_SQL)
        .bind(&owner_key)
        .execute(&mut **transaction)
        .await
        .map_err(unavailable)?;
    sqlx::query(DELETE_LANGUAGE_SETS_SQL)
        .bind(&owner_key)
        .execute(&mut **transaction)
        .await
        .map_err(unavailable)?;
    sqlx::query(DELETE_OUTBOX_SQL)
        .bind(&owner_key)
        .execute(&mut **transaction)
        .await
        .map_err(unavailable)?;
    sqlx::query(UNLINK_AUDIT_SQL)
        .bind(&owner_key)
        .execute(&mut **transaction)
        .await
        .map_err(unavailable)?;
    sqlx::query(DELETE_PROFILE_HEAD_SQL)
        .bind(&owner_key)
        .execute(&mut **transaction)
        .await
        .map_err(unavailable)?;

    let retained = load_tombstones(transaction, &owner_key, product_user_id).await?;
    Ok(LanguageProfileDeletionCleanup::new(
        DeletionCleanupOutcome::Cleaned,
        contributions(retained),
    ))
}

async fn compact_full_operation(
    connection: &mut PgConnection,
    product_user_id: ProductUserId,
    operation: &StoredOperation,
) -> Result<(), LanguageProfileDeletionRepositoryError> {
    let owner_key = uuid_text(product_user_id.as_bytes());
    let operation_key = uuid_text(&operation.operation_id);
    let inserted = sqlx::query(INSERT_TOMBSTONE_SQL)
        .bind(&operation_key)
        .bind(&owner_key)
        .bind(operation.expires_at.as_unix_micros())
        .execute(&mut *connection)
        .await
        .map_err(unavailable)?
        .rows_affected();
    if inserted == 0 {
        let tombstone = load_tombstone_by_operation(connection, &operation_key)
            .await?
            .ok_or(LanguageProfileDeletionRepositoryError::CorruptStoredState)?;
        if tombstone.product_user_id != product_user_id
            || tombstone.expired_at != operation.expires_at
        {
            return Err(LanguageProfileDeletionRepositoryError::CorruptStoredState);
        }
    } else if inserted != 1 {
        return Err(LanguageProfileDeletionRepositoryError::CorruptStoredState);
    }

    let deleted = sqlx::query(DELETE_ONE_OPERATION_SQL)
        .bind(&operation_key)
        .bind(&owner_key)
        .execute(connection)
        .await
        .map_err(unavailable)?
        .rows_affected();
    if deleted != 1 {
        return Err(LanguageProfileDeletionRepositoryError::CorruptStoredState);
    }
    Ok(())
}

async fn load_profile_head(
    connection: &mut PgConnection,
    owner_key: &str,
    expected_owner: ProductUserId,
) -> Result<bool, LanguageProfileDeletionRepositoryError> {
    let rows = sqlx::query(LOAD_PROFILE_HEAD_SQL)
        .bind(owner_key)
        .fetch_all(connection)
        .await
        .map_err(unavailable)?;
    match rows.as_slice() {
        [] => Ok(false),
        [row] => {
            let stored = parse_product_user_id(column::<String>(row, "product_user_id")?)?;
            if stored != expected_owner {
                return Err(LanguageProfileDeletionRepositoryError::CorruptStoredState);
            }
            Ok(true)
        }
        _ => Err(LanguageProfileDeletionRepositoryError::CorruptStoredState),
    }
}

async fn load_full_operations(
    connection: &mut PgConnection,
    owner_key: &str,
    expected_owner: ProductUserId,
) -> Result<Vec<StoredOperation>, LanguageProfileDeletionRepositoryError> {
    let rows = sqlx::query(LOAD_FULL_OPERATIONS_SQL)
        .bind(owner_key)
        .fetch_all(connection)
        .await
        .map_err(unavailable)?;
    let mut operations = Vec::with_capacity(rows.len());
    for row in &rows {
        let product_user_id = parse_product_user_id(column::<String>(row, "product_user_id")?)?;
        if product_user_id != expected_owner {
            return Err(LanguageProfileDeletionRepositoryError::CorruptStoredState);
        }
        operations.push(StoredOperation {
            operation_id: parse_uuid(column::<String>(row, "operation_id")?)?,
            expires_at: ServerInstant::from_unix_micros(column(row, "expires_at_micros")?),
        });
    }
    Ok(operations)
}

async fn load_tombstones(
    connection: &mut PgConnection,
    owner_key: &str,
    expected_owner: ProductUserId,
) -> Result<Vec<StoredTombstone>, LanguageProfileDeletionRepositoryError> {
    let rows = sqlx::query(LOAD_TOMBSTONES_SQL)
        .bind(owner_key)
        .fetch_all(connection)
        .await
        .map_err(unavailable)?;
    let mut tombstones = Vec::with_capacity(rows.len());
    for row in &rows {
        tombstones.push(tombstone_from_row(row, expected_owner)?);
    }
    Ok(tombstones)
}

async fn load_tombstone_by_operation(
    connection: &mut PgConnection,
    operation_key: &str,
) -> Result<Option<StoredTombstone>, LanguageProfileDeletionRepositoryError> {
    let row = sqlx::query(LOAD_TOMBSTONE_BY_OPERATION_SQL)
        .bind(operation_key)
        .fetch_optional(connection)
        .await
        .map_err(unavailable)?;
    row.as_ref()
        .map(|row| {
            Ok(StoredTombstone {
                operation_id: parse_uuid(operation_key.to_owned())?,
                product_user_id: parse_product_user_id(column::<String>(row, "product_user_id")?)?,
                expired_at: ServerInstant::from_unix_micros(column(row, "expired_at_micros")?),
            })
        })
        .transpose()
}

async fn count_language_sets(
    connection: &mut PgConnection,
    owner_key: &str,
) -> Result<i64, LanguageProfileDeletionRepositoryError> {
    let row = sqlx::query(COUNT_LANGUAGE_SETS_SQL)
        .bind(owner_key)
        .fetch_one(connection)
        .await
        .map_err(unavailable)?;
    column(&row, "language_set_count")
}

async fn count_outbox(
    connection: &mut PgConnection,
    owner_key: &str,
) -> Result<i64, LanguageProfileDeletionRepositoryError> {
    let row = sqlx::query(COUNT_OUTBOX_SQL)
        .bind(owner_key)
        .fetch_one(connection)
        .await
        .map_err(unavailable)?;
    column(&row, "outbox_count")
}

async fn count_audit_links(
    connection: &mut PgConnection,
    owner_key: &str,
) -> Result<i64, LanguageProfileDeletionRepositoryError> {
    let row = sqlx::query(COUNT_AUDIT_LINKS_SQL)
        .bind(owner_key)
        .fetch_one(connection)
        .await
        .map_err(unavailable)?;
    column(&row, "audit_link_count")
}

async fn lock_audit_links(
    connection: &mut PgConnection,
    owner_key: &str,
) -> Result<(), LanguageProfileDeletionRepositoryError> {
    sqlx::query(LOCK_AUDIT_LINKS_SQL)
        .bind(owner_key)
        .fetch_all(connection)
        .await
        .map_err(unavailable)?;
    Ok(())
}

fn tombstone_from_row(
    row: &PgRow,
    expected_owner: ProductUserId,
) -> Result<StoredTombstone, LanguageProfileDeletionRepositoryError> {
    let product_user_id = parse_product_user_id(column::<String>(row, "product_user_id")?)?;
    if product_user_id != expected_owner {
        return Err(LanguageProfileDeletionRepositoryError::CorruptStoredState);
    }
    Ok(StoredTombstone {
        operation_id: parse_uuid(column::<String>(row, "operation_id")?)?,
        product_user_id,
        expired_at: ServerInstant::from_unix_micros(column(row, "expired_at_micros")?),
    })
}

fn contributions(tombstones: Vec<StoredTombstone>) -> Vec<OperationTombstoneContribution> {
    tombstones
        .into_iter()
        .map(|tombstone| {
            OperationTombstoneContribution::new(
                tombstone.product_user_id,
                ProfileOperationId::from_bytes(tombstone.operation_id),
                tombstone.expired_at,
            )
        })
        .collect()
}

fn classify_cleanup(
    profile_exists: bool,
    operation_count: usize,
    language_set_count: i64,
    outbox_count: i64,
    audit_links: i64,
    tombstone_count: usize,
) -> Result<DeletionCleanupOutcome, LanguageProfileDeletionRepositoryError> {
    if language_set_count < 0 || outbox_count < 0 || audit_links < 0 {
        return Err(LanguageProfileDeletionRepositoryError::CorruptStoredState);
    }
    let personal_data_remains = profile_exists
        || operation_count > 0
        || language_set_count > 0
        || outbox_count > 0
        || audit_links > 0;
    if personal_data_remains {
        return Ok(DeletionCleanupOutcome::Cleaned);
    }
    if tombstone_count == 0 {
        Ok(DeletionCleanupOutcome::NotApplicable)
    } else {
        Ok(DeletionCleanupOutcome::AlreadyCleaned)
    }
}

fn parse_product_user_id(
    value: String,
) -> Result<ProductUserId, LanguageProfileDeletionRepositoryError> {
    Ok(ProductUserId::from_bytes(parse_uuid(value)?))
}

fn parse_uuid(value: String) -> Result<[u8; 16], LanguageProfileDeletionRepositoryError> {
    parse_uuid_text(&value).ok_or(LanguageProfileDeletionRepositoryError::CorruptStoredState)
}

fn column<'r, T>(row: &'r PgRow, name: &str) -> Result<T, LanguageProfileDeletionRepositoryError>
where
    T: sqlx::Decode<'r, Postgres> + sqlx::Type<Postgres>,
{
    row.try_get(name)
        .map_err(|_| LanguageProfileDeletionRepositoryError::CorruptStoredState)
}

fn unavailable(_: sqlx::Error) -> LanguageProfileDeletionRepositoryError {
    LanguageProfileDeletionRepositoryError::Unavailable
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
    hex::decode_to_slice(compact, &mut bytes).ok()?;
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owner_lookup_sql() -> [&'static str; 10] {
        [
            LOAD_PROFILE_HEAD_SQL,
            LOAD_FULL_OPERATIONS_SQL,
            LOAD_TOMBSTONES_SQL,
            COUNT_LANGUAGE_SETS_SQL,
            COUNT_OUTBOX_SQL,
            COUNT_AUDIT_LINKS_SQL,
            LOCK_AUDIT_LINKS_SQL,
            DELETE_ONE_OPERATION_SQL,
            DELETE_LANGUAGE_SETS_SQL,
            DELETE_OUTBOX_SQL,
            // CLEAR/UNLINK/DELETE head also owner-scoped; listed in sql_bundle.
        ]
    }

    fn sql_bundle() -> String {
        format!(
            "{LOAD_PROFILE_HEAD_SQL}{LOAD_FULL_OPERATIONS_SQL}{LOAD_TOMBSTONES_SQL}\
             {LOAD_TOMBSTONE_BY_OPERATION_SQL}{COUNT_LANGUAGE_SETS_SQL}{COUNT_OUTBOX_SQL}\
             {COUNT_AUDIT_LINKS_SQL}{LOCK_AUDIT_LINKS_SQL}{INSERT_TOMBSTONE_SQL}\
             {DELETE_ONE_OPERATION_SQL}{CLEAR_HEAD_POINTER_SQL}{DELETE_LANGUAGE_SETS_SQL}\
             {DELETE_OUTBOX_SQL}{UNLINK_AUDIT_SQL}{DELETE_PROFILE_HEAD_SQL}"
        )
    }

    #[test]
    fn repository_implements_the_owner_scoped_deletion_port() {
        fn assert_port<T: LanguageProfileDeletionRepository>() {}
        assert_port::<SqlxLanguageProfileDeletionRepository>();
    }

    #[test]
    fn owner_lookup_sql_uses_only_product_user_id() {
        for sql in owner_lookup_sql() {
            assert!(
                sql.contains("product_user_id = $1::uuid")
                    || sql.contains("product_user_id = $2::uuid"),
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
            CLEAR_HEAD_POINTER_SQL,
            UNLINK_AUDIT_SQL,
            DELETE_PROFILE_HEAD_SQL,
        ] {
            assert!(sql.contains("product_user_id = $1::uuid"));
            assert!(!sql.contains("account_binding_id ="));
        }
    }

    #[test]
    fn deletion_clears_head_and_full_operation_binding_by_removing_rows() {
        let sql = sql_bundle();
        assert!(sql.contains("DELETE FROM language_profile.language_profiles"));
        assert!(sql.contains("DELETE FROM language_profile.profile_operations"));
        assert!(sql.contains("DELETE FROM language_profile.language_sets"));
        assert!(sql.contains("DELETE FROM language_profile.profile_outbox"));
        assert!(sql.contains("SET product_user_id = NULL"));
        assert!(LOCK_AUDIT_LINKS_SQL.contains("FROM language_profile.profile_audit_records"));
        assert!(LOCK_AUDIT_LINKS_SQL.contains("FOR UPDATE"));
        assert!(sql.contains("INSERT INTO language_profile.operation_nonreuse_tombstones"));
        assert!(!sql.contains("DELETE FROM language_profile.operation_nonreuse_tombstones"));
        assert!(!sql.contains("DELETE FROM language_profile.profile_audit_records"));
        assert!(!sql.contains("INSERT INTO language_profile.profile_audit_records"));
        assert!(!sql.contains("INSERT INTO language_profile.profile_outbox"));
    }

    #[test]
    fn tombstone_insert_is_binding_free() {
        assert!(INSERT_TOMBSTONE_SQL.contains("operation_id, product_user_id, expired_at"));
        assert!(!INSERT_TOMBSTONE_SQL.contains("account_binding"));
        assert!(!INSERT_TOMBSTONE_SQL.contains("canonical_payload_hmac"));
        assert!(!INSERT_TOMBSTONE_SQL.contains("payload_hmac_key_id"));
        assert!(!LOAD_TOMBSTONES_SQL.contains("account_binding"));
        assert!(!LOAD_TOMBSTONES_SQL.contains("binding"));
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

    #[test]
    fn classify_cleanup_is_idempotent_and_non_enumerating() {
        assert_eq!(
            classify_cleanup(false, 0, 0, 0, 0, 0),
            Ok(DeletionCleanupOutcome::NotApplicable)
        );
        assert_eq!(
            classify_cleanup(false, 0, 0, 0, 0, 1),
            Ok(DeletionCleanupOutcome::AlreadyCleaned)
        );
        assert_eq!(
            classify_cleanup(true, 0, 0, 0, 0, 0),
            Ok(DeletionCleanupOutcome::Cleaned)
        );
        assert_eq!(
            classify_cleanup(false, 1, 0, 0, 0, 0),
            Ok(DeletionCleanupOutcome::Cleaned)
        );
        assert_eq!(
            classify_cleanup(false, 0, 1, 0, 0, 0),
            Ok(DeletionCleanupOutcome::Cleaned)
        );
        assert_eq!(
            classify_cleanup(false, 0, 0, 1, 0, 0),
            Ok(DeletionCleanupOutcome::Cleaned)
        );
        assert_eq!(
            classify_cleanup(false, 0, 0, 0, 2, 0),
            Ok(DeletionCleanupOutcome::Cleaned)
        );
        assert_eq!(
            classify_cleanup(false, 0, 0, 0, 0, 0),
            Ok(DeletionCleanupOutcome::NotApplicable)
        );
        assert_eq!(
            classify_cleanup(true, 1, 1, 1, 1, 1),
            Ok(DeletionCleanupOutcome::Cleaned)
        );
        assert_eq!(
            classify_cleanup(false, 0, -1, 0, 0, 0),
            Err(LanguageProfileDeletionRepositoryError::CorruptStoredState)
        );
        assert_eq!(
            classify_cleanup(false, 0, 0, -1, 0, 0),
            Err(LanguageProfileDeletionRepositoryError::CorruptStoredState)
        );
        assert_eq!(
            classify_cleanup(false, 0, 0, 0, -1, 0),
            Err(LanguageProfileDeletionRepositoryError::CorruptStoredState)
        );
    }

    #[test]
    fn unavailable_mapper_is_credential_safe_and_omits_binding() {
        assert_eq!(
            unavailable(sqlx::Error::Protocol(
                "postgres://user:secret@host/db account_binding_id=11111111-1111-4111-8111-111111111111"
                    .into()
            )),
            LanguageProfileDeletionRepositoryError::Unavailable
        );
        let rendered = LanguageProfileDeletionRepositoryError::Unavailable.to_string();
        assert!(!rendered.contains("secret"));
        assert!(!rendered.contains("postgres://"));
        assert!(!rendered.contains("account_binding"));
        assert!(!rendered.contains("11111111"));
        assert!(!rendered.contains("registry"));
    }

    #[test]
    fn retained_tombstone_contribution_cannot_carry_binding() {
        let owner = ProductUserId::from_bytes(uuid_bytes(0x11));
        let contribution = OperationTombstoneContribution::new(
            owner,
            ProfileOperationId::from_bytes(uuid_bytes(0x61)),
            ServerInstant::from_unix_micros(1_700_000_000_000_000),
        );
        let rendered = format!("{contribution:?}");
        assert!(!rendered.to_ascii_lowercase().contains("account_binding"));
        assert!(!rendered.contains("AccountBindingId"));
        assert_eq!(contribution.product_user_id(), owner);
    }

    fn uuid_bytes(seed: u8) -> [u8; 16] {
        let mut bytes = [seed; 16];
        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        bytes
    }
}
