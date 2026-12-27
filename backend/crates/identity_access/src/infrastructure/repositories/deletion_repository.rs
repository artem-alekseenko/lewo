//! SQLx owner-scoped identity deletion adapter (FR-SEC-007, CL-001, ADR-0002).
//!
//! Lookup authority is solely [`ProductUserId`]. This adapter is account-deletion
//! only: it never expires rows by time. Deleted-identity tombstones are retained
//! as binding-free anti-rebinding integrity state. Authentication secrets and
//! trust material are never queried or logged.

use std::time::Duration;

use async_trait::async_trait;
use shared_kernel::{ProductUserId, ServerInstant};
use sqlx::postgres::PgRow;
use sqlx::{PgConnection, PgPool, Postgres, Row, Transaction};

use crate::application::deletion_contribution::{
    DeletionCleanupOutcome, IdentityDeletionRepository, IdentityDeletionRepositoryError,
    ImmediateAccessDenial,
};
use crate::application::ports::ExternalIdentity;
use crate::domain::eligibility::{AdultEligibilityDecision, ProductAccessDecision};
use crate::domain::product_user::PolicyLifecycle;
use crate::infrastructure::crypto::deleted_identity_digest::{
    DeletedIdentityDigest, DeletedIdentityDigestError,
};

use super::{parse_uuid_text, uuid_text};

/// Prefix written over `policy_principals.issuer` after irreversible de-identification.
///
/// The replacement is unique per principal, is not a verified IdP issuer, and is
/// never used as owner lookup authority.
const DEIDENTIFIED_ISSUER_PREFIX: &str = "lewo.deleted-identity:";
const DEIDENTIFIED_SUBJECT: &str = "deidentified";

/// Existence probe only. `product_users` is insert-only for the capability role
/// (roles migration 4001), so this query cannot take `FOR UPDATE`. Mapping rows are locked via
/// `account_policy_states`, which already has UPDATE.
const LOAD_PRODUCT_USER_SQL: &str = "
SELECT product_user_id::pg_catalog.text AS product_user_id
  FROM identity_access.product_users
 WHERE product_user_id = $1::uuid
 LIMIT 2";

const LOAD_OWNER_MAPPINGS_SQL: &str = "
SELECT m.mapping_id::pg_catalog.text AS mapping_id,
       p.policy_principal_id::pg_catalog.text AS policy_principal_id,
       p.issuer,
       p.subject,
       s.lifecycle_status
  FROM identity_access.external_identity_mappings m
  INNER JOIN identity_access.policy_principals p
          ON p.policy_principal_id = m.policy_principal_id
  INNER JOIN identity_access.account_policy_states s
          ON s.policy_principal_id = m.policy_principal_id
 WHERE m.product_user_id = $1::uuid
 ORDER BY p.policy_principal_id, m.mapping_id
 FOR UPDATE OF s";

const COUNT_MAPPINGS_SQL: &str = "
SELECT COUNT(*)::bigint AS mapping_count
  FROM identity_access.external_identity_mappings
 WHERE product_user_id = $1::uuid";

const COUNT_AUDIT_LINKS_SQL: &str = "
SELECT COUNT(*)::bigint AS audit_link_count
  FROM identity_access.identity_audit_records
 WHERE product_user_id = $1::uuid";

const BEGIN_DELETION_SQL: &str = "
UPDATE identity_access.account_policy_states
   SET lifecycle_status = $2,
       product_access = $3,
       updated_at = TIMESTAMPTZ 'epoch' + $4 * INTERVAL '1 microsecond'
 WHERE policy_principal_id = $1::uuid
   AND lifecycle_status IN ('active', 'disabled')";

const RETAIN_TOMBSTONE_SQL: &str = "
INSERT INTO identity_access.deleted_identity_tombstones(
    identity_digest, digest_key_id, blocked_until, created_at)
VALUES (
    $1, $2,
    TIMESTAMPTZ 'epoch' + $3 * INTERVAL '1 microsecond',
    TIMESTAMPTZ 'epoch' + $4 * INTERVAL '1 microsecond')
ON CONFLICT (identity_digest) DO UPDATE
   SET blocked_until = GREATEST(
         identity_access.deleted_identity_tombstones.blocked_until,
         EXCLUDED.blocked_until)";

const DEIDENTIFY_PRINCIPAL_SQL: &str = "
UPDATE identity_access.policy_principals
   SET issuer = $2,
       subject = $3,
       updated_at = TIMESTAMPTZ 'epoch' + $4 * INTERVAL '1 microsecond'
 WHERE policy_principal_id = $1::uuid";

const COMPLETE_DELETION_SQL: &str = "
UPDATE identity_access.account_policy_states
   SET lifecycle_status = $2,
       product_access = $3,
       adult_experiment_eligibility = $4,
       adult_evidence_kind = NULL,
       adult_evidence_version = NULL,
       updated_at = TIMESTAMPTZ 'epoch' + $5 * INTERVAL '1 microsecond'
 WHERE policy_principal_id = $1::uuid";

const DELETE_MAPPINGS_SQL: &str = "
DELETE FROM identity_access.external_identity_mappings
 WHERE product_user_id = $1::uuid";

const UNLINK_AUDIT_SQL: &str = "
UPDATE identity_access.identity_audit_records
   SET product_user_id = NULL
 WHERE product_user_id = $1::uuid";

struct OwnerMapping {
    policy_principal_id: [u8; 16],
    issuer: String,
    subject: String,
    lifecycle: PolicyLifecycle,
}

/// Tombstone input and replacement fields for one mapped verified identity.
///
/// The reserved replacement prefix is not a completion signal: a valid verified
/// issuer may begin with [`DEIDENTIFIED_ISSUER_PREFIX`].
struct MappedIdentityCleanup {
    identity: ExternalIdentity,
    replacement_issuer: String,
    replacement_subject: &'static str,
}

/// PostgreSQL implementation of the owner-scoped identity deletion port.
#[derive(Clone)]
pub struct SqlxIdentityDeletionRepository {
    pool: PgPool,
    digest: DeletedIdentityDigest,
    non_rebinding_horizon: Duration,
}

impl SqlxIdentityDeletionRepository {
    pub fn new(
        pool: PgPool,
        digest: DeletedIdentityDigest,
        non_rebinding_horizon: Duration,
    ) -> Result<Self, IdentityDeletionRepositoryError> {
        if non_rebinding_horizon.is_zero()
            || i64::try_from(non_rebinding_horizon.as_micros()).is_err()
        {
            return Err(IdentityDeletionRepositoryError::Unavailable);
        }
        Ok(Self {
            pool,
            digest,
            non_rebinding_horizon,
        })
    }
}

#[async_trait]
impl IdentityDeletionRepository for SqlxIdentityDeletionRepository {
    async fn deny_access_immediately(
        &self,
        product_user_id: ProductUserId,
    ) -> Result<ImmediateAccessDenial, IdentityDeletionRepositoryError> {
        let mut transaction = self.pool.begin().await.map_err(unavailable)?;
        let denial =
            deny_in_transaction(&mut transaction, product_user_id, self.digest.now()).await?;
        transaction.commit().await.map_err(unavailable)?;
        Ok(denial)
    }

    async fn cleanup_and_deidentify(
        &self,
        product_user_id: ProductUserId,
    ) -> Result<DeletionCleanupOutcome, IdentityDeletionRepositoryError> {
        let mut transaction = self.pool.begin().await.map_err(unavailable)?;
        let outcome = cleanup_in_transaction(
            &mut transaction,
            &self.digest,
            self.non_rebinding_horizon,
            product_user_id,
        )
        .await?;
        transaction.commit().await.map_err(unavailable)?;
        Ok(outcome)
    }
}

async fn deny_in_transaction(
    transaction: &mut Transaction<'_, Postgres>,
    product_user_id: ProductUserId,
    now: ServerInstant,
) -> Result<ImmediateAccessDenial, IdentityDeletionRepositoryError> {
    let owner_key = uuid_text(product_user_id.as_bytes());
    let product_user_exists = load_product_user(transaction, &owner_key).await?;
    let mappings = load_owner_mappings(transaction, &owner_key).await?;
    let mapping_count = count_mappings(transaction, &owner_key).await?;
    let audit_links = count_audit_links(transaction, &owner_key).await?;
    ensure_mapping_join_complete(mapping_count, mappings.len())?;
    if let Some(denial) = classify_deny(product_user_exists, mappings.is_empty(), audit_links)? {
        return Ok(denial);
    }

    let mut transitioned = false;
    for mapping in &mappings {
        match mapping.lifecycle {
            PolicyLifecycle::Active | PolicyLifecycle::Disabled => {
                let updated = sqlx::query(BEGIN_DELETION_SQL)
                    .bind(uuid_text(&mapping.policy_principal_id))
                    .bind(PolicyLifecycle::DeletionPending.as_str())
                    .bind(ProductAccessDecision::Denied.as_str())
                    .bind(now.as_unix_micros())
                    .execute(&mut **transaction)
                    .await
                    .map_err(unavailable)?
                    .rows_affected();
                if updated != 1 {
                    return Err(IdentityDeletionRepositoryError::CorruptStoredState);
                }
                transitioned = true;
            }
            PolicyLifecycle::DeletionPending | PolicyLifecycle::Deleted => {}
        }
    }

    Ok(deny_from_lifecycles(
        mappings.iter().map(|mapping| mapping.lifecycle),
        transitioned,
    ))
}

async fn cleanup_in_transaction(
    transaction: &mut Transaction<'_, Postgres>,
    digest: &DeletedIdentityDigest,
    non_rebinding_horizon: Duration,
    product_user_id: ProductUserId,
) -> Result<DeletionCleanupOutcome, IdentityDeletionRepositoryError> {
    let owner_key = uuid_text(product_user_id.as_bytes());
    let product_user_exists = load_product_user(transaction, &owner_key).await?;
    let mappings = load_owner_mappings(transaction, &owner_key).await?;
    let mapping_count = count_mappings(transaction, &owner_key).await?;
    let audit_links = count_audit_links(transaction, &owner_key).await?;
    ensure_mapping_join_complete(mapping_count, mappings.len())?;
    let outcome = classify_cleanup(product_user_exists, mappings.len(), audit_links)?;
    if !matches!(outcome, DeletionCleanupOutcome::Cleaned) {
        return Ok(outcome);
    }

    let now = digest.now();
    let horizon_micros = i64::try_from(non_rebinding_horizon.as_micros())
        .map_err(|_| IdentityDeletionRepositoryError::Unavailable)?;
    let blocked_until_micros = now
        .as_unix_micros()
        .checked_add(horizon_micros)
        .ok_or(IdentityDeletionRepositoryError::Unavailable)?;

    for mapping in &mappings {
        let cleanup = mapped_identity_cleanup(mapping)?;
        retain_tombstone_for_principal(
            transaction,
            digest,
            &cleanup.identity,
            now,
            blocked_until_micros,
        )
        .await?;
        complete_deletion_state(transaction, mapping.policy_principal_id, now).await?;
        deidentify_principal(
            transaction,
            mapping.policy_principal_id,
            &cleanup.replacement_issuer,
            cleanup.replacement_subject,
            now,
        )
        .await?;
    }

    sqlx::query(DELETE_MAPPINGS_SQL)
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

fn mapped_identity_cleanup(
    mapping: &OwnerMapping,
) -> Result<MappedIdentityCleanup, IdentityDeletionRepositoryError> {
    let identity = ExternalIdentity::from_verified(mapping.issuer.clone(), mapping.subject.clone())
        .map_err(|_| IdentityDeletionRepositoryError::CorruptStoredState)?;
    Ok(MappedIdentityCleanup {
        identity,
        replacement_issuer: deidentified_issuer(&mapping.policy_principal_id),
        replacement_subject: DEIDENTIFIED_SUBJECT,
    })
}

async fn retain_tombstone_for_principal(
    connection: &mut PgConnection,
    digest: &DeletedIdentityDigest,
    identity: &ExternalIdentity,
    now: ServerInstant,
    blocked_until_micros: i64,
) -> Result<(), IdentityDeletionRepositoryError> {
    let artifact = digest.create(identity).map_err(map_crypto)?;
    sqlx::query(RETAIN_TOMBSTONE_SQL)
        .bind(artifact.digest_bytes().as_slice())
        .bind(artifact.key_id().as_str())
        .bind(blocked_until_micros)
        .bind(now.as_unix_micros())
        .execute(connection)
        .await
        .map_err(unavailable)?;
    Ok(())
}

async fn deidentify_principal(
    connection: &mut PgConnection,
    policy_principal_id: [u8; 16],
    replacement_issuer: &str,
    replacement_subject: &str,
    now: ServerInstant,
) -> Result<(), IdentityDeletionRepositoryError> {
    let updated = sqlx::query(DEIDENTIFY_PRINCIPAL_SQL)
        .bind(uuid_text(&policy_principal_id))
        .bind(replacement_issuer)
        .bind(replacement_subject)
        .bind(now.as_unix_micros())
        .execute(connection)
        .await
        .map_err(unavailable)?
        .rows_affected();
    if updated != 1 {
        return Err(IdentityDeletionRepositoryError::CorruptStoredState);
    }
    Ok(())
}

async fn complete_deletion_state(
    connection: &mut PgConnection,
    policy_principal_id: [u8; 16],
    now: ServerInstant,
) -> Result<(), IdentityDeletionRepositoryError> {
    let updated = sqlx::query(COMPLETE_DELETION_SQL)
        .bind(uuid_text(&policy_principal_id))
        .bind(PolicyLifecycle::Deleted.as_str())
        .bind(ProductAccessDecision::Denied.as_str())
        .bind(AdultEligibilityDecision::Unavailable.as_str())
        .bind(now.as_unix_micros())
        .execute(connection)
        .await
        .map_err(unavailable)?
        .rows_affected();
    if updated != 1 {
        return Err(IdentityDeletionRepositoryError::CorruptStoredState);
    }
    Ok(())
}

async fn load_product_user(
    connection: &mut PgConnection,
    owner_key: &str,
) -> Result<bool, IdentityDeletionRepositoryError> {
    let rows = sqlx::query(LOAD_PRODUCT_USER_SQL)
        .bind(owner_key)
        .fetch_all(connection)
        .await
        .map_err(unavailable)?;
    match rows.as_slice() {
        [] => Ok(false),
        [row] => {
            let stored = parse_uuid(column::<String>(row, "product_user_id")?)?;
            let expected = parse_uuid(owner_key.to_owned())?;
            if stored != expected {
                return Err(IdentityDeletionRepositoryError::CorruptStoredState);
            }
            Ok(true)
        }
        _ => Err(IdentityDeletionRepositoryError::CorruptStoredState),
    }
}

async fn load_owner_mappings(
    connection: &mut PgConnection,
    owner_key: &str,
) -> Result<Vec<OwnerMapping>, IdentityDeletionRepositoryError> {
    let rows = sqlx::query(LOAD_OWNER_MAPPINGS_SQL)
        .bind(owner_key)
        .fetch_all(connection)
        .await
        .map_err(unavailable)?;
    let mut mappings = Vec::with_capacity(rows.len());
    for row in &rows {
        mappings.push(mapping_from_row(row)?);
    }
    Ok(mappings)
}

async fn count_mappings(
    connection: &mut PgConnection,
    owner_key: &str,
) -> Result<i64, IdentityDeletionRepositoryError> {
    let row = sqlx::query(COUNT_MAPPINGS_SQL)
        .bind(owner_key)
        .fetch_one(connection)
        .await
        .map_err(unavailable)?;
    column(&row, "mapping_count")
}

async fn count_audit_links(
    connection: &mut PgConnection,
    owner_key: &str,
) -> Result<i64, IdentityDeletionRepositoryError> {
    let row = sqlx::query(COUNT_AUDIT_LINKS_SQL)
        .bind(owner_key)
        .fetch_one(connection)
        .await
        .map_err(unavailable)?;
    column(&row, "audit_link_count")
}

fn ensure_mapping_join_complete(
    mapping_count: i64,
    joined_rows: usize,
) -> Result<(), IdentityDeletionRepositoryError> {
    let joined = i64::try_from(joined_rows)
        .map_err(|_| IdentityDeletionRepositoryError::CorruptStoredState)?;
    if mapping_count != joined {
        return Err(IdentityDeletionRepositoryError::CorruptStoredState);
    }
    Ok(())
}

fn mapping_from_row(row: &PgRow) -> Result<OwnerMapping, IdentityDeletionRepositoryError> {
    Ok(OwnerMapping {
        policy_principal_id: parse_uuid(column::<String>(row, "policy_principal_id")?)?,
        issuer: column(row, "issuer")?,
        subject: column(row, "subject")?,
        lifecycle: parse_lifecycle(&column::<String>(row, "lifecycle_status")?)?,
    })
}

fn classify_deny(
    product_user_exists: bool,
    mappings_empty: bool,
    audit_links: i64,
) -> Result<Option<ImmediateAccessDenial>, IdentityDeletionRepositoryError> {
    if audit_links < 0 {
        return Err(IdentityDeletionRepositoryError::CorruptStoredState);
    }
    if !product_user_exists {
        if !mappings_empty || audit_links > 0 {
            return Err(IdentityDeletionRepositoryError::CorruptStoredState);
        }
        return Ok(Some(ImmediateAccessDenial::UnknownOwner));
    }
    if mappings_empty {
        return Ok(Some(ImmediateAccessDenial::AlreadyDenied {
            lifecycle: PolicyLifecycle::Deleted,
        }));
    }
    Ok(None)
}

fn classify_cleanup(
    product_user_exists: bool,
    mapping_count: usize,
    audit_links: i64,
) -> Result<DeletionCleanupOutcome, IdentityDeletionRepositoryError> {
    if audit_links < 0 {
        return Err(IdentityDeletionRepositoryError::CorruptStoredState);
    }
    if !product_user_exists {
        if mapping_count > 0 || audit_links > 0 {
            return Err(IdentityDeletionRepositoryError::CorruptStoredState);
        }
        return Ok(DeletionCleanupOutcome::NotApplicable);
    }
    if mapping_count == 0 && audit_links == 0 {
        return Ok(DeletionCleanupOutcome::AlreadyCleaned);
    }
    Ok(DeletionCleanupOutcome::Cleaned)
}

fn deny_from_lifecycles<I>(lifecycles: I, transitioned: bool) -> ImmediateAccessDenial
where
    I: IntoIterator<Item = PolicyLifecycle>,
{
    if transitioned {
        return ImmediateAccessDenial::Denied {
            lifecycle: PolicyLifecycle::DeletionPending,
        };
    }
    if lifecycles
        .into_iter()
        .any(|lifecycle| lifecycle == PolicyLifecycle::DeletionPending)
    {
        ImmediateAccessDenial::AlreadyDenied {
            lifecycle: PolicyLifecycle::DeletionPending,
        }
    } else {
        ImmediateAccessDenial::AlreadyDenied {
            lifecycle: PolicyLifecycle::Deleted,
        }
    }
}

fn deidentified_issuer(policy_principal_id: &[u8; 16]) -> String {
    format!(
        "{DEIDENTIFIED_ISSUER_PREFIX}{}",
        uuid_text(policy_principal_id)
    )
}

fn parse_lifecycle(value: &str) -> Result<PolicyLifecycle, IdentityDeletionRepositoryError> {
    for candidate in [
        PolicyLifecycle::Active,
        PolicyLifecycle::Disabled,
        PolicyLifecycle::DeletionPending,
        PolicyLifecycle::Deleted,
    ] {
        if candidate.as_str() == value {
            return Ok(candidate);
        }
    }
    Err(IdentityDeletionRepositoryError::CorruptStoredState)
}

fn parse_uuid(value: String) -> Result<[u8; 16], IdentityDeletionRepositoryError> {
    parse_uuid_text(&value).ok_or(IdentityDeletionRepositoryError::CorruptStoredState)
}

fn column<'r, T>(row: &'r PgRow, name: &str) -> Result<T, IdentityDeletionRepositoryError>
where
    T: sqlx::Decode<'r, Postgres> + sqlx::Type<Postgres>,
{
    row.try_get(name)
        .map_err(|_| IdentityDeletionRepositoryError::CorruptStoredState)
}

fn unavailable(_: sqlx::Error) -> IdentityDeletionRepositoryError {
    IdentityDeletionRepositoryError::Unavailable
}

fn map_crypto(_: DeletedIdentityDigestError) -> IdentityDeletionRepositoryError {
    IdentityDeletionRepositoryError::Unavailable
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn sql_bundle() -> String {
        format!(
            "{LOAD_PRODUCT_USER_SQL}{LOAD_OWNER_MAPPINGS_SQL}{COUNT_MAPPINGS_SQL}\
             {COUNT_AUDIT_LINKS_SQL}{BEGIN_DELETION_SQL}{RETAIN_TOMBSTONE_SQL}\
             {DEIDENTIFY_PRINCIPAL_SQL}{COMPLETE_DELETION_SQL}{DELETE_MAPPINGS_SQL}\
             {UNLINK_AUDIT_SQL}"
        )
    }

    #[test]
    fn owner_lookup_sql_uses_only_product_user_id() {
        for sql in [
            LOAD_PRODUCT_USER_SQL,
            LOAD_OWNER_MAPPINGS_SQL,
            COUNT_MAPPINGS_SQL,
            COUNT_AUDIT_LINKS_SQL,
            DELETE_MAPPINGS_SQL,
            UNLINK_AUDIT_SQL,
        ] {
            assert!(
                sql.contains("product_user_id = $1::uuid"),
                "owner lookup must bind ProductUserId only"
            );
            assert!(!sql.contains("account_binding"));
            assert!(!sql.contains("WHERE p.issuer"));
            assert!(!sql.contains("WHERE p.subject"));
            assert!(!sql.contains("WHERE issuer"));
            assert!(!sql.contains("AND subject"));
        }
    }

    #[test]
    fn deletion_sql_retains_tombstones_and_unlinks_audits() {
        let sql = sql_bundle();
        assert!(sql.contains("INSERT INTO identity_access.deleted_identity_tombstones"));
        assert!(sql.contains("ON CONFLICT (identity_digest) DO UPDATE"));
        assert!(sql.contains("DELETE FROM identity_access.external_identity_mappings"));
        assert!(sql.contains("SET product_user_id = NULL"));
        assert!(!sql.contains("DELETE FROM identity_access.deleted_identity_tombstones"));
        assert!(!sql.contains("DELETE FROM identity_access.identity_audit_records"));
        assert!(!sql.contains("DELETE FROM identity_access.product_users"));
        assert!(!sql.contains("DELETE FROM identity_access.policy_principals"));
        assert!(
            !LOAD_PRODUCT_USER_SQL.contains("FOR UPDATE"),
            "product_users is insert-only; FOR UPDATE requires UPDATE/DELETE the capability role does not have"
        );
        assert!(
            LOAD_OWNER_MAPPINGS_SQL.contains("FOR UPDATE OF s"),
            "mapping join must lock only account_policy_states, which already has UPDATE"
        );
        for forbidden in ["bearer", "token", "secret", "password", "certificate"] {
            assert!(
                !sql.contains(forbidden),
                "deletion SQL must not mention {forbidden}"
            );
        }
    }

    #[test]
    fn deidentification_replaces_raw_principal_without_digest_correlation() {
        let principal = [
            0x0a, 0x0a, 0x0a, 0x0a, 0x0a, 0x0a, 0x40, 0x0a, 0x80, 0x0a, 0x0a, 0x0a, 0x0a, 0x0a,
            0x0a, 0x0a,
        ];
        let issuer = deidentified_issuer(&principal);
        assert!(issuer.starts_with(DEIDENTIFIED_ISSUER_PREFIX));
        assert!(!issuer.contains("subject"));
        assert_eq!(DEIDENTIFIED_SUBJECT, "deidentified");
        assert!(DEIDENTIFY_PRINCIPAL_SQL.contains("SET issuer = $2"));
        assert!(DEIDENTIFY_PRINCIPAL_SQL.contains("subject = $3"));
    }

    #[test]
    fn reserved_prefix_colliding_issuer_is_tombstoned_and_replaced() {
        let principal = [
            0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x41, 0x11, 0x81, 0x11, 0x11, 0x11, 0x11, 0x11,
            0x11, 0x11,
        ];
        let mapping = OwnerMapping {
            policy_principal_id: principal,
            issuer: format!("{DEIDENTIFIED_ISSUER_PREFIX}colliding-idp.example"),
            subject: "raw-external-subject".into(),
            lifecycle: PolicyLifecycle::Active,
        };
        let cleanup = mapped_identity_cleanup(&mapping)
            .expect("a verified issuer may begin with the reserved replacement prefix");
        assert_eq!(mapping.lifecycle, PolicyLifecycle::Active);
        assert_eq!(cleanup.identity.issuer().as_str(), mapping.issuer.as_str());
        assert_eq!(cleanup.identity.subject().as_str(), "raw-external-subject");
        assert_ne!(cleanup.replacement_issuer, mapping.issuer);
        assert_eq!(cleanup.replacement_subject, DEIDENTIFIED_SUBJECT);
        assert_ne!(mapping.subject, cleanup.replacement_subject);
        assert!(
            cleanup
                .replacement_issuer
                .starts_with(DEIDENTIFIED_ISSUER_PREFIX)
        );
    }

    #[test]
    fn classify_cleanup_is_idempotent_and_non_enumerating() {
        assert_eq!(
            classify_cleanup(false, 0, 0),
            Ok(DeletionCleanupOutcome::NotApplicable)
        );
        assert_eq!(
            classify_cleanup(true, 0, 0),
            Ok(DeletionCleanupOutcome::AlreadyCleaned)
        );
        assert_eq!(
            classify_cleanup(true, 1, 0),
            Ok(DeletionCleanupOutcome::Cleaned)
        );
        assert_eq!(
            classify_cleanup(true, 0, 2),
            Ok(DeletionCleanupOutcome::Cleaned)
        );
        assert_eq!(
            classify_cleanup(false, 1, 0),
            Err(IdentityDeletionRepositoryError::CorruptStoredState)
        );
        assert_eq!(
            classify_cleanup(false, 0, 1),
            Err(IdentityDeletionRepositoryError::CorruptStoredState)
        );
    }

    #[test]
    fn classify_deny_matches_cleanup_unknown_owner_contract() {
        assert_eq!(
            classify_deny(false, true, 0),
            Ok(Some(ImmediateAccessDenial::UnknownOwner))
        );
        assert_eq!(
            classify_deny(true, true, 0),
            Ok(Some(ImmediateAccessDenial::AlreadyDenied {
                lifecycle: PolicyLifecycle::Deleted,
            }))
        );
        assert_eq!(classify_deny(true, false, 0), Ok(None));
        assert_eq!(
            classify_deny(false, true, 1),
            Err(IdentityDeletionRepositoryError::CorruptStoredState)
        );
        assert_eq!(
            classify_deny(false, false, 0),
            Err(IdentityDeletionRepositoryError::CorruptStoredState)
        );
    }

    #[test]
    fn deny_from_lifecycles_prefers_deletion_pending() {
        assert_eq!(
            deny_from_lifecycles([PolicyLifecycle::Active], true),
            ImmediateAccessDenial::Denied {
                lifecycle: PolicyLifecycle::DeletionPending,
            }
        );
        assert_eq!(
            deny_from_lifecycles(
                [PolicyLifecycle::DeletionPending, PolicyLifecycle::Deleted],
                false
            ),
            ImmediateAccessDenial::AlreadyDenied {
                lifecycle: PolicyLifecycle::DeletionPending,
            }
        );
        assert_eq!(
            deny_from_lifecycles([PolicyLifecycle::Deleted], false),
            ImmediateAccessDenial::AlreadyDenied {
                lifecycle: PolicyLifecycle::Deleted,
            }
        );
    }

    #[test]
    fn parse_lifecycle_fails_closed_on_unknown_stored_values() {
        assert_eq!(
            parse_lifecycle("reactivated"),
            Err(IdentityDeletionRepositoryError::CorruptStoredState)
        );
        assert_eq!(parse_lifecycle("active"), Ok(PolicyLifecycle::Active));
        assert_eq!(
            parse_lifecycle("deletion_pending"),
            Ok(PolicyLifecycle::DeletionPending)
        );
        assert_eq!(parse_lifecycle("deleted"), Ok(PolicyLifecycle::Deleted));
    }

    #[test]
    fn unavailable_mapper_is_credential_safe() {
        assert_eq!(
            unavailable(sqlx::Error::Protocol(
                "postgres://user:secret@host/db".into()
            )),
            IdentityDeletionRepositoryError::Unavailable
        );
        assert_eq!(
            map_crypto(DeletedIdentityDigestError::InvalidConfiguration),
            IdentityDeletionRepositoryError::Unavailable
        );
        let rendered = IdentityDeletionRepositoryError::Unavailable.to_string();
        assert!(!rendered.contains("secret"));
        assert!(!rendered.contains("postgres://"));
        assert!(!rendered.contains("subject"));
    }

    #[test]
    fn mapping_join_must_cover_every_owner_mapping_row() {
        assert!(ensure_mapping_join_complete(1, 1).is_ok());
        assert_eq!(
            ensure_mapping_join_complete(2, 1),
            Err(IdentityDeletionRepositoryError::CorruptStoredState)
        );
    }

    #[test]
    fn non_rebinding_horizon_fits_postgres_microseconds() {
        assert!(i64::try_from(Duration::from_secs(180 * 24 * 60 * 60).as_micros()).is_ok());
    }
}
