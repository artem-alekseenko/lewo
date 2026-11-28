//! SQLx adapter for policy principals and complete account-policy state.

#[cfg(feature = "phase10-test-support")]
use async_trait::async_trait;
#[cfg(feature = "phase10-test-support")]
use sqlx::PgPool;
use sqlx::postgres::PgRow;
use sqlx::{PgConnection, Row};

#[cfg(feature = "phase10-test-support")]
use crate::application::ports::ExternalIdentity;
#[cfg(feature = "phase10-test-support")]
use crate::application::ports::policy_repository::PolicyRepository;
use crate::application::ports::policy_repository::{
    PolicyPrincipalId, PolicyPrincipalSnapshot, PolicyRepositoryError, PolicyRepositoryWriteResult,
};
use crate::application::ports::provision_policy_principal::{
    AdultEligibilityDecision, AdultPolicyEvidence, PolicyLifecycle, ProductAccessDecision,
    RequiredConsentDecision, ValidatedPolicyProvision,
};

use super::{generate_uuid_v4, parse_uuid_text, uuid_text};

#[cfg(feature = "phase10-test-support")]
use std::sync::Arc;
#[cfg(feature = "phase10-test-support")]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(feature = "phase10-test-support")]
use tokio::sync::Notify;

/// Narrow lock-attempt coordination for provisioning race proofs (`phase10-test-support` only).
#[cfg(feature = "phase10-test-support")]
#[derive(Clone)]
pub(crate) struct PolicyRowLockCoordination {
    pub before_attempt: Arc<Notify>,
    pub after_acquired: Arc<Notify>,
    pub held: Arc<AtomicBool>,
}

/// PostgreSQL implementation of the policy repository port.
#[cfg(feature = "phase10-test-support")]
#[derive(Clone)]
pub struct SqlxPolicyRepository {
    pool: PgPool,
}

#[cfg(feature = "phase10-test-support")]
impl SqlxPolicyRepository {
    #[must_use]
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[cfg(feature = "phase10-test-support")]
#[async_trait]
impl PolicyRepository for SqlxPolicyRepository {
    async fn find_by_external_identity(
        &self,
        external_identity: &ExternalIdentity,
    ) -> Result<Option<PolicyPrincipalSnapshot>, PolicyRepositoryError> {
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| PolicyRepositoryError::Unavailable)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
            .execute(&mut *transaction)
            .await
            .map_err(|_| PolicyRepositoryError::Unavailable)?;
        let principal = load_principal(
            &mut transaction,
            external_identity.issuer().as_str(),
            external_identity.subject().as_str(),
            false,
        )
        .await?;
        let snapshot = match principal {
            Some(principal) => Some(load_snapshot(&mut transaction, principal).await?),
            None => None,
        };
        transaction
            .commit()
            .await
            .map_err(|_| PolicyRepositoryError::Unavailable)?;
        Ok(snapshot)
    }

    async fn provision(
        &self,
        provision: &ValidatedPolicyProvision,
    ) -> Result<PolicyRepositoryWriteResult, PolicyRepositoryError> {
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| PolicyRepositoryError::Unavailable)?;
        let result = provision_within_transaction(
            &mut transaction,
            provision,
            #[cfg(feature = "phase10-test-support")]
            None,
        )
        .await?;
        transaction
            .commit()
            .await
            .map_err(|_| PolicyRepositoryError::Unavailable)?;
        Ok(result)
    }
}

/// Persist one validated provisioning command inside an open transaction.
pub(crate) async fn provision_within_transaction(
    connection: &mut PgConnection,
    provision: &ValidatedPolicyProvision,
    #[cfg(feature = "phase10-test-support")] lock_hooks: Option<PolicyRowLockCoordination>,
) -> Result<PolicyRepositoryWriteResult, PolicyRepositoryError> {
    let command = provision.command();
    let mut principal = load_principal_for_provision(
        connection,
        command.external_identity.issuer().as_str(),
        command.external_identity.subject().as_str(),
        #[cfg(feature = "phase10-test-support")]
        lock_hooks.as_ref(),
    )
    .await?;

    if principal.is_none() {
        let generated = PolicyPrincipalId::from_bytes(generate_uuid_v4());
        let inserted = sqlx::query(
            "INSERT INTO identity_access.policy_principals(
                policy_principal_id, issuer, subject, source_version, created_at, updated_at)
             VALUES (
                $1::uuid, $2, $3, $4,
                TIMESTAMPTZ 'epoch' + $5 * INTERVAL '1 microsecond',
                TIMESTAMPTZ 'epoch' + $5 * INTERVAL '1 microsecond')
             ON CONFLICT (issuer, subject) DO NOTHING",
        )
        .bind(uuid_text(&generated.as_bytes()))
        .bind(command.external_identity.issuer().as_str())
        .bind(command.external_identity.subject().as_str())
        .bind(&command.source_version)
        .bind(provision.recorded_at().as_unix_micros())
        .execute(&mut *connection)
        .await
        .map_err(classify_write_error)?
        .rows_affected();

        if inserted == 1 {
            insert_policy_state(connection, generated, provision).await?;
            return Ok(PolicyRepositoryWriteResult::Created);
        }
        if inserted != 0 {
            return Err(PolicyRepositoryError::CorruptStoredState);
        }

        principal = load_principal_for_provision(
            connection,
            command.external_identity.issuer().as_str(),
            command.external_identity.subject().as_str(),
            #[cfg(feature = "phase10-test-support")]
            lock_hooks.as_ref(),
        )
        .await?;
    }

    let principal = principal.ok_or(PolicyRepositoryError::Conflict)?;
    let existing = load_snapshot(connection, principal).await?;
    if snapshot_matches(&existing, provision) {
        return Ok(PolicyRepositoryWriteResult::Unchanged);
    }

    if existing.policy_version == command.policy_version
        || command.decided_at <= existing.decided_at
        || existing
            .lifecycle
            .transition_to(command.lifecycle)
            .is_none()
    {
        return Err(PolicyRepositoryError::Conflict);
    }

    let principal_updated = sqlx::query(
        "UPDATE identity_access.policy_principals
            SET source_version = $2,
                updated_at = TIMESTAMPTZ 'epoch' + $3 * INTERVAL '1 microsecond'
          WHERE policy_principal_id = $1::uuid",
    )
    .bind(uuid_text(&existing.policy_principal_id.as_bytes()))
    .bind(&command.source_version)
    .bind(provision.recorded_at().as_unix_micros())
    .execute(&mut *connection)
    .await
    .map_err(classify_write_error)?
    .rows_affected();
    if principal_updated != 1 {
        return Err(PolicyRepositoryError::CorruptStoredState);
    }

    let evidence = command.adult_evidence.as_ref();
    let state_updated = sqlx::query(
        "UPDATE identity_access.account_policy_states
            SET lifecycle_status = $2,
                product_access = $3,
                required_consent = $4,
                adult_experiment_eligibility = $5,
                adult_evidence_kind = $6,
                adult_evidence_version = $7,
                policy_version = $8,
                decided_at = TIMESTAMPTZ 'epoch' + $9 * INTERVAL '1 microsecond',
                valid_until = TIMESTAMPTZ 'epoch' + $10 * INTERVAL '1 microsecond',
                updated_at = TIMESTAMPTZ 'epoch' + $11 * INTERVAL '1 microsecond'
          WHERE policy_principal_id = $1::uuid",
    )
    .bind(uuid_text(&existing.policy_principal_id.as_bytes()))
    .bind(command.lifecycle.as_str())
    .bind(command.product_access.as_str())
    .bind(command.required_consent.as_str())
    .bind(command.adult_eligibility.as_str())
    .bind(evidence.map(|item| item.kind.as_str()))
    .bind(evidence.map(|item| item.version.as_str()))
    .bind(&command.policy_version)
    .bind(command.decided_at.as_unix_micros())
    .bind(command.valid_until.as_unix_micros())
    .bind(provision.recorded_at().as_unix_micros())
    .execute(&mut *connection)
    .await
    .map_err(classify_write_error)?
    .rows_affected();
    if state_updated != 1 {
        return Err(PolicyRepositoryError::CorruptStoredState);
    }

    Ok(PolicyRepositoryWriteResult::Updated)
}

#[derive(Clone)]
pub(crate) struct StoredPrincipal {
    policy_principal_id: PolicyPrincipalId,
    source_version: String,
}

pub(crate) async fn load_principal(
    connection: &mut PgConnection,
    issuer: &str,
    subject: &str,
    for_update: bool,
) -> Result<Option<StoredPrincipal>, PolicyRepositoryError> {
    load_principal_inner(connection, issuer, subject, for_update, None).await
}

#[cfg(feature = "phase10-test-support")]
async fn load_principal_for_provision(
    connection: &mut PgConnection,
    issuer: &str,
    subject: &str,
    lock_hooks: Option<&PolicyRowLockCoordination>,
) -> Result<Option<StoredPrincipal>, PolicyRepositoryError> {
    load_principal_inner(connection, issuer, subject, true, lock_hooks).await
}

#[cfg(not(feature = "phase10-test-support"))]
async fn load_principal_for_provision(
    connection: &mut PgConnection,
    issuer: &str,
    subject: &str,
) -> Result<Option<StoredPrincipal>, PolicyRepositoryError> {
    load_principal_inner(connection, issuer, subject, true, None).await
}

async fn load_principal_inner(
    connection: &mut PgConnection,
    issuer: &str,
    subject: &str,
    for_update: bool,
    #[cfg(feature = "phase10-test-support")] lock_hooks: Option<&PolicyRowLockCoordination>,
    #[cfg(not(feature = "phase10-test-support"))] _lock_hooks: Option<()>,
) -> Result<Option<StoredPrincipal>, PolicyRepositoryError> {
    let statement = if for_update {
        "SELECT policy_principal_id::pg_catalog.text AS policy_principal_id, source_version
           FROM identity_access.policy_principals
          WHERE issuer = $1 AND subject = $2
          LIMIT 2
          FOR UPDATE"
    } else {
        "SELECT policy_principal_id::pg_catalog.text AS policy_principal_id, source_version
           FROM identity_access.policy_principals
          WHERE issuer = $1 AND subject = $2
          LIMIT 2"
    };

    #[cfg(feature = "phase10-test-support")]
    if for_update && let Some(hooks) = lock_hooks {
        hooks.held.store(false, Ordering::SeqCst);
        hooks.before_attempt.notify_one();
    }

    let rows = sqlx::query(statement)
        .bind(issuer)
        .bind(subject)
        .fetch_all(connection)
        .await
        .map_err(|_| PolicyRepositoryError::Unavailable)?;

    #[cfg(feature = "phase10-test-support")]
    if for_update && let Some(hooks) = lock_hooks {
        hooks.held.store(true, Ordering::SeqCst);
        hooks.after_acquired.notify_one();
    }

    match rows.as_slice() {
        [] => Ok(None),
        [row] => Ok(Some(principal_from_row(row)?)),
        _ => Err(PolicyRepositoryError::CorruptStoredState),
    }
}

fn principal_from_row(row: &PgRow) -> Result<StoredPrincipal, PolicyRepositoryError> {
    let id: String = row
        .try_get("policy_principal_id")
        .map_err(|_| PolicyRepositoryError::CorruptStoredState)?;
    Ok(StoredPrincipal {
        policy_principal_id: PolicyPrincipalId::from_bytes(
            parse_uuid_text(&id).ok_or(PolicyRepositoryError::CorruptStoredState)?,
        ),
        source_version: row
            .try_get("source_version")
            .map_err(|_| PolicyRepositoryError::CorruptStoredState)?,
    })
}

pub(crate) async fn load_snapshot(
    connection: &mut PgConnection,
    principal: StoredPrincipal,
) -> Result<PolicyPrincipalSnapshot, PolicyRepositoryError> {
    let rows = sqlx::query(
        "SELECT lifecycle_status, product_access, required_consent,
                adult_experiment_eligibility, adult_evidence_kind,
                adult_evidence_version, policy_version,
                (EXTRACT(EPOCH FROM decided_at) * 1000000)::bigint AS decided_at_micros,
                (EXTRACT(EPOCH FROM valid_until) * 1000000)::bigint AS valid_until_micros
           FROM identity_access.account_policy_states
          WHERE policy_principal_id = $1::uuid
          LIMIT 2",
    )
    .bind(uuid_text(&principal.policy_principal_id.as_bytes()))
    .fetch_all(connection)
    .await
    .map_err(|_| PolicyRepositoryError::Unavailable)?;
    let row = match rows.as_slice() {
        [row] => row,
        _ => return Err(PolicyRepositoryError::CorruptStoredState),
    };

    let adult_kind: Option<String> = safe_get(row, "adult_evidence_kind")?;
    let adult_version: Option<String> = safe_get(row, "adult_evidence_version")?;
    let adult_evidence = match (adult_kind, adult_version) {
        (Some(kind), Some(version)) => Some(AdultPolicyEvidence { kind, version }),
        (None, None) => None,
        _ => return Err(PolicyRepositoryError::CorruptStoredState),
    };

    Ok(PolicyPrincipalSnapshot {
        policy_principal_id: principal.policy_principal_id,
        source_version: principal.source_version,
        lifecycle: parse_lifecycle(&safe_get::<String>(row, "lifecycle_status")?)?,
        product_access: parse_product_access(&safe_get::<String>(row, "product_access")?)?,
        required_consent: parse_required_consent(&safe_get::<String>(row, "required_consent")?)?,
        adult_eligibility: parse_adult_eligibility(&safe_get::<String>(
            row,
            "adult_experiment_eligibility",
        )?)?,
        adult_evidence,
        policy_version: safe_get(row, "policy_version")?,
        decided_at: shared_kernel::ServerInstant::from_unix_micros(safe_get(
            row,
            "decided_at_micros",
        )?),
        valid_until: shared_kernel::ServerInstant::from_unix_micros(safe_get(
            row,
            "valid_until_micros",
        )?),
    })
}

async fn insert_policy_state(
    connection: &mut PgConnection,
    policy_principal_id: PolicyPrincipalId,
    provision: &ValidatedPolicyProvision,
) -> Result<(), PolicyRepositoryError> {
    let command = provision.command();
    let evidence = command.adult_evidence.as_ref();
    sqlx::query(
        "INSERT INTO identity_access.account_policy_states(
            policy_principal_id, lifecycle_status, product_access, required_consent,
            adult_experiment_eligibility, adult_evidence_kind, adult_evidence_version,
            policy_version, decided_at, valid_until, updated_at)
         VALUES (
            $1::uuid, $2, $3, $4, $5, $6, $7, $8,
            TIMESTAMPTZ 'epoch' + $9 * INTERVAL '1 microsecond',
            TIMESTAMPTZ 'epoch' + $10 * INTERVAL '1 microsecond',
            TIMESTAMPTZ 'epoch' + $11 * INTERVAL '1 microsecond')",
    )
    .bind(uuid_text(&policy_principal_id.as_bytes()))
    .bind(command.lifecycle.as_str())
    .bind(command.product_access.as_str())
    .bind(command.required_consent.as_str())
    .bind(command.adult_eligibility.as_str())
    .bind(evidence.map(|item| item.kind.as_str()))
    .bind(evidence.map(|item| item.version.as_str()))
    .bind(&command.policy_version)
    .bind(command.decided_at.as_unix_micros())
    .bind(command.valid_until.as_unix_micros())
    .bind(provision.recorded_at().as_unix_micros())
    .execute(connection)
    .await
    .map_err(classify_write_error)?;
    Ok(())
}

fn snapshot_matches(
    existing: &PolicyPrincipalSnapshot,
    provision: &ValidatedPolicyProvision,
) -> bool {
    let command = provision.command();
    existing.source_version == command.source_version
        && existing.lifecycle == command.lifecycle
        && existing.product_access == command.product_access
        && existing.required_consent == command.required_consent
        && existing.adult_eligibility == command.adult_eligibility
        && existing.adult_evidence == command.adult_evidence
        && existing.policy_version == command.policy_version
        && existing.decided_at == command.decided_at
        && existing.valid_until == command.valid_until
}

fn safe_get<T>(row: &PgRow, column: &str) -> Result<T, PolicyRepositoryError>
where
    T: for<'r> sqlx::Decode<'r, sqlx::Postgres> + sqlx::Type<sqlx::Postgres>,
{
    row.try_get(column)
        .map_err(|_| PolicyRepositoryError::CorruptStoredState)
}

fn parse_lifecycle(value: &str) -> Result<PolicyLifecycle, PolicyRepositoryError> {
    match value {
        "active" => Ok(PolicyLifecycle::Active),
        "disabled" => Ok(PolicyLifecycle::Disabled),
        "deletion_pending" => Ok(PolicyLifecycle::DeletionPending),
        "deleted" => Ok(PolicyLifecycle::Deleted),
        _ => Err(PolicyRepositoryError::CorruptStoredState),
    }
}

fn parse_product_access(value: &str) -> Result<ProductAccessDecision, PolicyRepositoryError> {
    match value {
        "allowed" => Ok(ProductAccessDecision::Allowed),
        "denied" => Ok(ProductAccessDecision::Denied),
        "unknown" => Ok(ProductAccessDecision::Unknown),
        "unavailable" => Ok(ProductAccessDecision::Unavailable),
        _ => Err(PolicyRepositoryError::CorruptStoredState),
    }
}

fn parse_required_consent(value: &str) -> Result<RequiredConsentDecision, PolicyRepositoryError> {
    match value {
        "satisfied" => Ok(RequiredConsentDecision::Satisfied),
        "unsatisfied" => Ok(RequiredConsentDecision::Unsatisfied),
        "unknown" => Ok(RequiredConsentDecision::Unknown),
        "unavailable" => Ok(RequiredConsentDecision::Unavailable),
        _ => Err(PolicyRepositoryError::CorruptStoredState),
    }
}

fn parse_adult_eligibility(value: &str) -> Result<AdultEligibilityDecision, PolicyRepositoryError> {
    match value {
        "confirmed" => Ok(AdultEligibilityDecision::Confirmed),
        "ineligible" => Ok(AdultEligibilityDecision::Ineligible),
        "unknown" => Ok(AdultEligibilityDecision::Unknown),
        "unavailable" => Ok(AdultEligibilityDecision::Unavailable),
        _ => Err(PolicyRepositoryError::CorruptStoredState),
    }
}

fn classify_write_error(error: sqlx::Error) -> PolicyRepositoryError {
    if let sqlx::Error::Database(database) = &error
        && database.code().as_deref() == Some("23505")
    {
        return PolicyRepositoryError::Conflict;
    }
    PolicyRepositoryError::Unavailable
}
