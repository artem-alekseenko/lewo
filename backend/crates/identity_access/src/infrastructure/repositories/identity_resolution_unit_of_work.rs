//! SQLx staged transactional identity-resolution unit of work.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use async_trait::async_trait;
use shared_kernel::{ProductUserId, ServerClock};
use sqlx::{PgConnection, PgPool, Postgres, Transaction};

use crate::application::ports::ExternalIdentity;
use crate::application::ports::identity_audit::AppendIdentityAuditRecord;
use crate::application::ports::identity_resolution_unit_of_work::{
    IdentityResolutionApplicationError, IdentityResolutionExecutionContext,
    IdentityResolutionTransaction, IdentityResolutionUnitOfWork, LockedPolicyView,
    MappingConflictRecordBuilder, MappingResolutionState, MappingWriteResult,
    TombstoneDecisionInput,
};
use crate::application::ports::mapping_repository::{
    MappingCreateOutcome, MappingRepositoryError, MappingRepositoryFailure, MappingRuleVersion,
    classify_create_error, classify_find_error,
};
use crate::application::ports::policy_repository::{PolicyPrincipalId, PolicyRepositoryError};
use crate::application::ports::tombstone_repository::TombstoneRepositoryError;
#[cfg(feature = "phase10-test-support")]
use crate::domain::mapping_conflict::MappingConflictKind;
use crate::infrastructure::crypto::deleted_identity_digest::DeletedIdentityDigest;

use super::identity_audit_repository::append_audit_in_connection;
use super::mapping_repository::{
    classify_mapping_write, is_principal_unique_conflict, load_mapping,
};
use super::policy_repository::{load_principal, load_snapshot};
use super::tombstone_repository::lookup_tombstone_blocked_in_connection;
use super::{generate_uuid_v4, uuid_text};

#[cfg(feature = "phase10-test-support")]
use std::sync::Mutex;
#[cfg(feature = "phase10-test-support")]
use std::sync::atomic::Ordering;

#[cfg(feature = "phase10-test-support")]
use tokio::sync::Notify;

/// Deterministic coordination hooks for integration tests (`phase10-test-support` only).
///
/// `forced_mapping_load_conflict` is an infrastructure fault seam. It validates SQLx
/// transaction conflict handling, transactional conflict audit persistence, correlation
/// propagation, and rollback/commit behaviour when the application-owned alert builder
/// runs. It is not proof that PostgreSQL naturally stored an impossible ambiguous
/// multi-row mapping state. The seam is consumed only when `load_mapping` runs.
#[cfg(feature = "phase10-test-support")]
#[derive(Default, Clone)]
pub struct IdentityResolutionTestHooks {
    pub hold_before_policy_lock: Arc<Notify>,
    pub policy_lock_acquired: Arc<Notify>,
    pub release_policy_lock: Arc<Notify>,
    /// Injected conflict classification for the mapping-load path (fault seam only).
    pub forced_mapping_load_conflict: Arc<Mutex<Option<MappingConflictKind>>>,
    /// Set when the forced mapping-load conflict seam is consumed by `load_mapping`.
    pub forced_mapping_load_conflict_consumed: Arc<AtomicBool>,
}

/// PostgreSQL identity-resolution unit of work at `READ COMMITTED`.
///
/// The open transaction is owned by [`sqlx::Transaction<'static, Postgres>`], whose
/// `Drop` implementation queues `ROLLBACK` via the PostgreSQL transaction manager when
/// the transaction is still open. That covers cancellation and every unfinished drop path.
#[derive(Clone)]
pub struct SqlxIdentityResolutionUnitOfWork {
    pool: PgPool,
    clock: Arc<dyn ServerClock + Send + Sync>,
    digest: DeletedIdentityDigest,
    coverage_validated: Arc<AtomicBool>,
    #[cfg(feature = "phase10-test-support")]
    test_hooks: Option<IdentityResolutionTestHooks>,
}

impl SqlxIdentityResolutionUnitOfWork {
    #[must_use]
    pub fn new(
        pool: PgPool,
        clock: Arc<dyn ServerClock + Send + Sync>,
        digest: DeletedIdentityDigest,
        coverage_validated: Arc<AtomicBool>,
    ) -> Self {
        Self {
            pool,
            clock,
            digest,
            coverage_validated,
            #[cfg(feature = "phase10-test-support")]
            test_hooks: None,
        }
    }

    #[cfg(feature = "phase10-test-support")]
    #[must_use]
    pub fn with_test_hooks(mut self, test_hooks: IdentityResolutionTestHooks) -> Self {
        self.test_hooks = Some(test_hooks);
        self
    }
}

#[async_trait]
impl IdentityResolutionUnitOfWork for SqlxIdentityResolutionUnitOfWork {
    async fn begin_and_lock(
        &self,
        external_identity: &ExternalIdentity,
        context: IdentityResolutionExecutionContext,
    ) -> Result<Box<dyn IdentityResolutionTransaction>, IdentityResolutionApplicationError> {
        // Owned RAII transaction: Drop queues ROLLBACK while open. Isolation is explicit.
        let mut transaction = self
            .pool
            .begin_with("BEGIN ISOLATION LEVEL READ COMMITTED")
            .await
            .map_err(|_| IdentityResolutionApplicationError::PolicyDecisionUnavailable)?;

        #[cfg(feature = "phase10-test-support")]
        if let Some(hooks) = &self.test_hooks {
            hooks.hold_before_policy_lock.notified().await;
        }

        let principal = match load_principal(
            &mut transaction,
            external_identity.issuer().as_str(),
            external_identity.subject().as_str(),
            true,
        )
        .await
        {
            Ok(principal) => principal,
            Err(error) => {
                // Drop `transaction` for RAII rollback.
                return Err(map_policy_error(error));
            }
        };

        #[cfg(feature = "phase10-test-support")]
        if let Some(hooks) = &self.test_hooks {
            hooks.policy_lock_acquired.notify_one();
            hooks.release_policy_lock.notified().await;
        }

        let snapshot = match principal {
            Some(principal) => match load_snapshot(&mut transaction, principal).await {
                Ok(snapshot) => Some(snapshot),
                Err(error) => return Err(map_policy_error(error)),
            },
            None => None,
        };

        Ok(Box::new(SqlxIdentityResolutionTransaction {
            transaction: Some(transaction),
            clock: self.clock.clone(),
            digest: self.digest.clone(),
            coverage_validated: self.coverage_validated.clone(),
            external_identity: external_identity.clone(),
            locked: LockedPolicyView { snapshot },
            build_conflict_record: context.build_conflict_record,
            #[cfg(feature = "phase10-test-support")]
            test_hooks: self.test_hooks.clone(),
        }))
    }
}

/// Production staged transaction. Holds [`Transaction<'static, Postgres>`] so unfinished
/// drops (including task cancellation) queue rollback through SQLx's transaction manager.
struct SqlxIdentityResolutionTransaction {
    transaction: Option<Transaction<'static, Postgres>>,
    clock: Arc<dyn ServerClock + Send + Sync>,
    digest: DeletedIdentityDigest,
    coverage_validated: Arc<AtomicBool>,
    external_identity: ExternalIdentity,
    locked: LockedPolicyView,
    build_conflict_record: MappingConflictRecordBuilder,
    #[cfg(feature = "phase10-test-support")]
    test_hooks: Option<IdentityResolutionTestHooks>,
}

impl SqlxIdentityResolutionTransaction {
    fn take_transaction(
        &mut self,
    ) -> Result<Transaction<'static, Postgres>, IdentityResolutionApplicationError> {
        self.transaction
            .take()
            .ok_or(IdentityResolutionApplicationError::InvalidInternalState)
    }

    fn restore_transaction(&mut self, transaction: Transaction<'static, Postgres>) {
        self.transaction = Some(transaction);
    }

    fn policy_principal_id(&self) -> Result<PolicyPrincipalId, IdentityResolutionApplicationError> {
        self.locked
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.policy_principal_id)
            .ok_or(IdentityResolutionApplicationError::InvalidInternalState)
    }
}

#[async_trait]
impl IdentityResolutionTransaction for SqlxIdentityResolutionTransaction {
    fn policy_snapshot(&self) -> &LockedPolicyView {
        &self.locked
    }

    async fn lookup_tombstone(
        &mut self,
    ) -> Result<TombstoneDecisionInput, IdentityResolutionApplicationError> {
        let mut transaction = self.take_transaction()?;
        let result = lookup_tombstone_blocked_in_connection(
            &mut transaction,
            &self.digest,
            &self.external_identity,
            &self.coverage_validated,
        )
        .await
        .map(|blocked| TombstoneDecisionInput { blocked })
        .map_err(map_tombstone_error);
        self.restore_transaction(transaction);
        result
    }

    async fn load_mapping(
        &mut self,
    ) -> Result<MappingResolutionState, IdentityResolutionApplicationError> {
        let policy_principal_id = self.policy_principal_id()?;

        #[cfg(feature = "phase10-test-support")]
        if let Some(hooks) = &self.test_hooks {
            let forced_kind = {
                let mut guard = hooks
                    .forced_mapping_load_conflict
                    .lock()
                    .expect("mapping conflict hook lock");
                guard.take()
            };
            if let Some(kind) = forced_kind {
                hooks
                    .forced_mapping_load_conflict_consumed
                    .store(true, Ordering::SeqCst);
                let mut transaction = self.take_transaction()?;
                let result = persist_mapping_conflict(
                    &mut transaction,
                    &*self.clock,
                    MappingRepositoryFailure::Conflict(kind),
                    &self.build_conflict_record,
                    Vec::new(),
                )
                .await
                .and(Err(IdentityResolutionApplicationError::MappingConflict));
                self.restore_transaction(transaction);
                return result;
            }
        }

        let mut transaction = self.take_transaction()?;
        let result = match load_mapping(&mut transaction, policy_principal_id).await {
            Ok(existing_mapping) => Ok(MappingResolutionState { existing_mapping }),
            Err(error) => persist_mapping_conflict(
                &mut transaction,
                &*self.clock,
                classify_find_error(error),
                &self.build_conflict_record,
                Vec::new(),
            )
            .await
            .and(Err(IdentityResolutionApplicationError::MappingConflict)),
        };
        self.restore_transaction(transaction);
        result
    }

    async fn create_or_resolve_mapping(
        &mut self,
        mapping_rule_version: &MappingRuleVersion,
    ) -> Result<MappingWriteResult, IdentityResolutionApplicationError> {
        let policy_principal_id = self.policy_principal_id()?;
        let mut transaction = self.take_transaction()?;
        let result = match create_mapping_in_connection(
            &mut transaction,
            &*self.clock,
            policy_principal_id,
            mapping_rule_version,
        )
        .await
        {
            Ok((product_user_id, outcome)) => Ok(MappingWriteResult {
                product_user_id,
                outcome,
            }),
            Err(CreateMappingFailure::Repository(failure)) => persist_mapping_conflict(
                &mut transaction,
                &*self.clock,
                failure,
                &self.build_conflict_record,
                Vec::new(),
            )
            .await
            .and(Err(IdentityResolutionApplicationError::MappingConflict)),
            Err(CreateMappingFailure::Application(error)) => Err(error),
        };
        self.restore_transaction(transaction);
        result
    }

    async fn append_audits(
        &mut self,
        audits: Vec<AppendIdentityAuditRecord>,
    ) -> Result<(), IdentityResolutionApplicationError> {
        let mut transaction = self.take_transaction()?;
        let result = append_audits(&mut transaction, &*self.clock, audits).await;
        self.restore_transaction(transaction);
        result
    }

    async fn commit(mut self: Box<Self>) -> Result<(), IdentityResolutionApplicationError> {
        let transaction = self.take_transaction()?;
        transaction
            .commit()
            .await
            .map_err(|_| IdentityResolutionApplicationError::TransactionFinalizationUnavailable)
    }

    async fn rollback(mut self: Box<Self>) -> Result<(), IdentityResolutionApplicationError> {
        let transaction = self.take_transaction()?;
        transaction
            .rollback()
            .await
            .map_err(|_| IdentityResolutionApplicationError::TransactionFinalizationUnavailable)
    }
}

async fn persist_mapping_conflict(
    connection: &mut PgConnection,
    clock: &(dyn ServerClock + Send + Sync),
    failure: MappingRepositoryFailure,
    build_conflict_record: &MappingConflictRecordBuilder,
    prior_audits: Vec<AppendIdentityAuditRecord>,
) -> Result<(), IdentityResolutionApplicationError> {
    match failure {
        MappingRepositoryFailure::Conflict(kind) => {
            let conflict_record = build_conflict_record(kind)
                .map_err(|_| IdentityResolutionApplicationError::InvalidInternalState)?;
            let mut audits = prior_audits;
            audits.push(conflict_record);
            append_audits(connection, clock, audits).await
        }
        MappingRepositoryFailure::StorageUnavailable => {
            Err(IdentityResolutionApplicationError::MappingStorageUnavailable)
        }
        MappingRepositoryFailure::InvalidInternalState => {
            Err(IdentityResolutionApplicationError::InvalidInternalState)
        }
    }
}

async fn append_audits(
    connection: &mut PgConnection,
    clock: &(dyn ServerClock + Send + Sync),
    audits: Vec<AppendIdentityAuditRecord>,
) -> Result<(), IdentityResolutionApplicationError> {
    for record in audits {
        append_audit_in_connection(connection, clock, record)
            .await
            .map_err(map_audit_error)?;
    }
    Ok(())
}

enum CreateMappingFailure {
    Repository(MappingRepositoryFailure),
    Application(IdentityResolutionApplicationError),
}

async fn create_mapping_in_connection(
    connection: &mut PgConnection,
    clock: &(dyn ServerClock + Send + Sync),
    policy_principal_id: PolicyPrincipalId,
    mapping_rule_version: &MappingRuleVersion,
) -> Result<(ProductUserId, MappingCreateOutcome), CreateMappingFailure> {
    sqlx::query("SAVEPOINT identity_mapping_candidate")
        .execute(&mut *connection)
        .await
        .map_err(|_| {
            CreateMappingFailure::Application(
                IdentityResolutionApplicationError::MappingStorageUnavailable,
            )
        })?;

    let candidate_product_user = ProductUserId::from_bytes(generate_uuid_v4());
    let mapping_id = generate_uuid_v4();
    let now = clock.now().as_unix_micros();

    sqlx::query(
        "INSERT INTO identity_access.product_users(product_user_id, created_at)
         VALUES (
            $1::uuid,
            TIMESTAMPTZ 'epoch' + $2 * INTERVAL '1 microsecond')",
    )
    .bind(uuid_text(candidate_product_user.as_bytes()))
    .bind(now)
    .execute(&mut *connection)
    .await
    .map_err(|error| CreateMappingFailure::Repository(classify_create_sqlx_error(error)))?;

    let mapping_insert = sqlx::query(
        "INSERT INTO identity_access.external_identity_mappings(
            mapping_id, policy_principal_id, product_user_id, created_at,
            mapping_rule_version)
         VALUES (
            $1::uuid, $2::uuid, $3::uuid,
            TIMESTAMPTZ 'epoch' + $4 * INTERVAL '1 microsecond', $5)",
    )
    .bind(uuid_text(&mapping_id))
    .bind(uuid_text(&policy_principal_id.as_bytes()))
    .bind(uuid_text(candidate_product_user.as_bytes()))
    .bind(now)
    .bind(mapping_rule_version.as_str())
    .execute(&mut *connection)
    .await;

    match mapping_insert {
        Ok(result) if result.rows_affected() == 1 => {
            sqlx::query("RELEASE SAVEPOINT identity_mapping_candidate")
                .execute(&mut *connection)
                .await
                .map_err(|_| {
                    CreateMappingFailure::Application(
                        IdentityResolutionApplicationError::MappingStorageUnavailable,
                    )
                })?;
            Ok((candidate_product_user, MappingCreateOutcome::Created))
        }
        Ok(_) => Err(CreateMappingFailure::Repository(classify_create_error(
            MappingRepositoryError::CorruptStoredState,
        ))),
        Err(error) if is_principal_unique_conflict(&error) => {
            sqlx::query("ROLLBACK TO SAVEPOINT identity_mapping_candidate")
                .execute(&mut *connection)
                .await
                .map_err(|_| {
                    CreateMappingFailure::Application(
                        IdentityResolutionApplicationError::MappingStorageUnavailable,
                    )
                })?;
            match load_mapping(connection, policy_principal_id).await {
                Ok(Some(winner)) => Ok((winner, MappingCreateOutcome::AuthoritativeWinner)),
                Ok(None) => Err(CreateMappingFailure::Repository(classify_create_error(
                    MappingRepositoryError::Conflict,
                ))),
                Err(error) => Err(CreateMappingFailure::Repository(classify_find_error(error))),
            }
        }
        Err(error) => Err(CreateMappingFailure::Repository(
            classify_create_sqlx_error(error),
        )),
    }
}

fn classify_create_sqlx_error(error: sqlx::Error) -> MappingRepositoryFailure {
    classify_create_error(classify_mapping_write(error))
}

fn map_policy_error(error: PolicyRepositoryError) -> IdentityResolutionApplicationError {
    match error {
        PolicyRepositoryError::Unavailable => {
            IdentityResolutionApplicationError::PolicyDecisionUnavailable
        }
        PolicyRepositoryError::Conflict | PolicyRepositoryError::CorruptStoredState => {
            IdentityResolutionApplicationError::InvalidInternalState
        }
    }
}

fn map_tombstone_error(error: TombstoneRepositoryError) -> IdentityResolutionApplicationError {
    match error {
        TombstoneRepositoryError::VerificationCoverageGap
        | TombstoneRepositoryError::CryptoConfiguration
        | TombstoneRepositoryError::Unavailable => {
            IdentityResolutionApplicationError::TombstoneDependencyUnavailable
        }
        TombstoneRepositoryError::CorruptStoredState | TombstoneRepositoryError::Conflict => {
            IdentityResolutionApplicationError::InvalidInternalState
        }
    }
}

fn map_audit_error(
    error: crate::application::ports::identity_audit::IdentityAuditError,
) -> IdentityResolutionApplicationError {
    match error {
        crate::application::ports::identity_audit::IdentityAuditError::InvalidRecord => {
            IdentityResolutionApplicationError::InvalidInternalState
        }
        crate::application::ports::identity_audit::IdentityAuditError::Unavailable => {
            IdentityResolutionApplicationError::AuditPersistenceUnavailable
        }
    }
}
