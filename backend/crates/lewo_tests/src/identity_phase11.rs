//! Phase 11 identity test helpers (non-production).

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use async_trait::async_trait;
use identity_access::application::IdentityAuditPolicy;
use identity_access::application::PolicyPrincipalProvisioner;
use identity_access::application::ports::ExternalIdentity;
use identity_access::application::ports::identity_audit::{
    AppendIdentityAuditRecord, IdentityAudit, IdentityAuditAppended, IdentityAuditError,
};
use identity_access::application::ports::identity_resolution_unit_of_work::{
    IdentityResolutionApplicationError, IdentityResolutionExecutionContext,
    IdentityResolutionTransaction, IdentityResolutionUnitOfWork, LockedPolicyView,
    MappingConflictRecordBuilder, MappingResolutionState, MappingWriteResult,
    TombstoneDecisionInput,
};
use identity_access::application::ports::mapping_repository::{
    MappingRepository, MappingRepositoryError, MappingRepositoryFailure, MappingResolution,
    MappingRuleVersion, classify_create_error, classify_find_error,
};
use identity_access::application::ports::policy_repository::{
    PolicyPrincipalId, PolicyPrincipalSnapshot, PolicyRepository, PolicyRepositoryError,
};
use identity_access::application::ports::tombstone_repository::{
    TombstoneLookupResult, TombstoneRepository, TombstoneRepositoryError, TombstoneWriteResult,
};
use identity_access::phase10_test_support::{
    PolicyProvisioningTestHooks, SqlxIdentityAuditRepository, SqlxPolicyProvisioningTransaction,
};
use shared_kernel::{ProductUserId, ServerClock};
use sqlx::PgPool;

/// Production policy provisioner wired for isolated PostgreSQL fixture setup.
pub fn production_policy_provisioner(
    pool: PgPool,
    clock: Arc<dyn ServerClock + Send + Sync>,
) -> Result<PolicyPrincipalProvisioner, identity_access::application::ports::IdentityAuditError> {
    production_policy_provisioner_with_hooks(pool, clock, None)
}

/// Production policy provisioner with optional provisioning lock-race test hooks.
pub fn production_policy_provisioner_with_hooks(
    pool: PgPool,
    clock: Arc<dyn ServerClock + Send + Sync>,
    test_hooks: Option<PolicyProvisioningTestHooks>,
) -> Result<PolicyPrincipalProvisioner, identity_access::application::ports::IdentityAuditError> {
    let audit: Arc<dyn IdentityAudit> = Arc::new(SqlxIdentityAuditRepository::new(
        pool.clone(),
        clock.clone(),
    ));
    let audit_policy = IdentityAuditPolicy::new(audit, "synthetic_producer", "audit-rule-v1")?;
    let mut transaction = SqlxPolicyProvisioningTransaction::new(pool, clock.clone());
    if let Some(hooks) = test_hooks {
        transaction = transaction.with_test_hooks(hooks);
    }
    Ok(PolicyPrincipalProvisioner::new(
        Arc::new(transaction),
        clock,
        audit_policy,
    ))
}

/// Staged unit-of-work double matching production call-order semantics.
///
/// Tombstone and mapping repositories are not queried until the application
/// invokes those stages after the policy gate allows.
pub struct ComposedIdentityResolutionUnitOfWork {
    policy: Arc<dyn PolicyRepository>,
    mapping: Arc<dyn MappingRepository>,
    tombstone: Arc<dyn TombstoneRepository>,
    audit: Arc<dyn IdentityAudit>,
}

impl ComposedIdentityResolutionUnitOfWork {
    #[must_use]
    pub fn new(
        policy: Arc<dyn PolicyRepository>,
        mapping: Arc<dyn MappingRepository>,
        tombstone: Arc<dyn TombstoneRepository>,
        audit: Arc<dyn IdentityAudit>,
    ) -> Self {
        Self {
            policy,
            mapping,
            tombstone,
            audit,
        }
    }
}

#[async_trait]
impl IdentityResolutionUnitOfWork for ComposedIdentityResolutionUnitOfWork {
    async fn begin_and_lock(
        &self,
        external_identity: &ExternalIdentity,
        context: IdentityResolutionExecutionContext,
    ) -> Result<Box<dyn IdentityResolutionTransaction>, IdentityResolutionApplicationError> {
        let snapshot = self
            .policy
            .find_by_external_identity(external_identity)
            .await
            .map_err(|_| IdentityResolutionApplicationError::PolicyDecisionUnavailable)?;

        Ok(Box::new(ComposedIdentityResolutionTransaction {
            mapping: self.mapping.clone(),
            tombstone: self.tombstone.clone(),
            audit: self.audit.clone(),
            external_identity: external_identity.clone(),
            locked: LockedPolicyView { snapshot },
            build_conflict_record: context.build_conflict_record,
            open: true,
        }))
    }
}

struct ComposedIdentityResolutionTransaction {
    mapping: Arc<dyn MappingRepository>,
    tombstone: Arc<dyn TombstoneRepository>,
    audit: Arc<dyn IdentityAudit>,
    external_identity: ExternalIdentity,
    locked: LockedPolicyView,
    build_conflict_record: MappingConflictRecordBuilder,
    open: bool,
}

#[async_trait]
impl IdentityResolutionTransaction for ComposedIdentityResolutionTransaction {
    fn policy_snapshot(&self) -> &LockedPolicyView {
        &self.locked
    }

    async fn lookup_tombstone(
        &mut self,
    ) -> Result<TombstoneDecisionInput, IdentityResolutionApplicationError> {
        match self.tombstone.lookup(&self.external_identity).await {
            Ok(TombstoneLookupResult::NotBlocked) => Ok(TombstoneDecisionInput { blocked: false }),
            Ok(TombstoneLookupResult::BlockedUntil(_)) => {
                Ok(TombstoneDecisionInput { blocked: true })
            }
            Err(
                TombstoneRepositoryError::CorruptStoredState | TombstoneRepositoryError::Conflict,
            ) => Err(IdentityResolutionApplicationError::InvalidInternalState),
            Err(
                TombstoneRepositoryError::Unavailable
                | TombstoneRepositoryError::VerificationCoverageGap
                | TombstoneRepositoryError::CryptoConfiguration,
            ) => Err(IdentityResolutionApplicationError::TombstoneDependencyUnavailable),
        }
    }

    async fn load_mapping(
        &mut self,
    ) -> Result<MappingResolutionState, IdentityResolutionApplicationError> {
        let policy_principal_id = self
            .locked
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.policy_principal_id)
            .ok_or(IdentityResolutionApplicationError::InvalidInternalState)?;
        match self
            .mapping
            .find_by_policy_principal(policy_principal_id)
            .await
        {
            Ok(existing_mapping) => Ok(MappingResolutionState { existing_mapping }),
            Err(error) => {
                persist_mapping_failure(
                    &self.audit,
                    classify_find_error(error),
                    &self.build_conflict_record,
                    Vec::new(),
                )
                .await?;
                Err(IdentityResolutionApplicationError::MappingConflict)
            }
        }
    }

    async fn create_or_resolve_mapping(
        &mut self,
        mapping_rule_version: &MappingRuleVersion,
    ) -> Result<MappingWriteResult, IdentityResolutionApplicationError> {
        let policy_principal_id = self
            .locked
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.policy_principal_id)
            .ok_or(IdentityResolutionApplicationError::InvalidInternalState)?;
        match self
            .mapping
            .create_or_resolve(policy_principal_id, mapping_rule_version)
            .await
        {
            Ok(resolution) => Ok(MappingWriteResult {
                product_user_id: resolution.product_user_id,
                outcome: resolution.outcome,
            }),
            Err(error) => {
                persist_mapping_failure(
                    &self.audit,
                    classify_create_error(error),
                    &self.build_conflict_record,
                    Vec::new(),
                )
                .await?;
                Err(IdentityResolutionApplicationError::MappingConflict)
            }
        }
    }

    async fn append_audits(
        &mut self,
        audits: Vec<AppendIdentityAuditRecord>,
    ) -> Result<(), IdentityResolutionApplicationError> {
        append_audits(&self.audit, audits).await
    }

    async fn commit(mut self: Box<Self>) -> Result<(), IdentityResolutionApplicationError> {
        if !self.open {
            return Err(IdentityResolutionApplicationError::InvalidInternalState);
        }
        self.open = false;
        Ok(())
    }

    async fn rollback(mut self: Box<Self>) -> Result<(), IdentityResolutionApplicationError> {
        if !self.open {
            return Err(IdentityResolutionApplicationError::InvalidInternalState);
        }
        self.open = false;
        Ok(())
    }
}

async fn persist_mapping_failure(
    audit: &Arc<dyn IdentityAudit>,
    failure: MappingRepositoryFailure,
    build_conflict_record: &MappingConflictRecordBuilder,
    prior_audits: Vec<AppendIdentityAuditRecord>,
) -> Result<(), IdentityResolutionApplicationError> {
    match failure {
        MappingRepositoryFailure::Conflict(kind) => {
            let mut audits = prior_audits;
            audits.push(
                build_conflict_record(kind)
                    .map_err(|_| IdentityResolutionApplicationError::InvalidInternalState)?,
            );
            append_audits(audit, audits).await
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
    audit: &Arc<dyn IdentityAudit>,
    records: Vec<AppendIdentityAuditRecord>,
) -> Result<(), IdentityResolutionApplicationError> {
    for record in records {
        audit
            .append(record)
            .await
            .map_err(|_| IdentityResolutionApplicationError::AuditPersistenceUnavailable)?;
    }
    Ok(())
}

/// Shared call counters for short-circuit precedence proofs.
#[derive(Default)]
pub struct RepositoryCallCounters {
    pub policy_lookup: AtomicUsize,
    pub tombstone_lookup: AtomicUsize,
    pub mapping_find: AtomicUsize,
    pub mapping_create: AtomicUsize,
    pub audit_append: AtomicUsize,
    pub ordered_trace: Mutex<Vec<&'static str>>,
}

impl RepositoryCallCounters {
    #[must_use]
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn push_trace(&self, event: &'static str) {
        self.ordered_trace.lock().expect("trace lock").push(event);
    }

    pub fn trace(&self) -> Vec<&'static str> {
        self.ordered_trace.lock().expect("trace lock").clone()
    }

    pub fn counts(&self) -> (usize, usize, usize, usize, usize) {
        (
            self.policy_lookup.load(Ordering::SeqCst),
            self.tombstone_lookup.load(Ordering::SeqCst),
            self.mapping_find.load(Ordering::SeqCst),
            self.mapping_create.load(Ordering::SeqCst),
            self.audit_append.load(Ordering::SeqCst),
        )
    }
}

/// Policy repository that counts lookups and optionally panics.
pub struct CountingPolicyRepository {
    inner: Arc<dyn PolicyRepository>,
    counters: Arc<RepositoryCallCounters>,
    panic_on_call: bool,
}

impl CountingPolicyRepository {
    #[must_use]
    pub fn new(inner: Arc<dyn PolicyRepository>, counters: Arc<RepositoryCallCounters>) -> Self {
        Self {
            inner,
            counters,
            panic_on_call: false,
        }
    }
}

#[async_trait]
impl PolicyRepository for CountingPolicyRepository {
    async fn find_by_external_identity(
        &self,
        external_identity: &ExternalIdentity,
    ) -> Result<Option<PolicyPrincipalSnapshot>, PolicyRepositoryError> {
        if self.panic_on_call {
            panic!("policy repository must not be called in this scenario");
        }
        self.counters.policy_lookup.fetch_add(1, Ordering::SeqCst);
        self.counters.push_trace("policy_locked");
        self.inner
            .find_by_external_identity(external_identity)
            .await
    }

    async fn provision(
        &self,
        provision: &identity_access::application::ports::ValidatedPolicyProvision,
    ) -> Result<
        identity_access::application::ports::PolicyRepositoryWriteResult,
        PolicyRepositoryError,
    > {
        self.inner.provision(provision).await
    }
}

/// Mapping repository that counts find/create and may panic when reached.
pub struct CountingMappingRepository {
    inner: Arc<dyn MappingRepository>,
    counters: Arc<RepositoryCallCounters>,
    panic_on_call: bool,
}

impl CountingMappingRepository {
    #[must_use]
    pub fn new(inner: Arc<dyn MappingRepository>, counters: Arc<RepositoryCallCounters>) -> Self {
        Self {
            inner,
            counters,
            panic_on_call: false,
        }
    }

    #[must_use]
    pub fn panic_on_call(mut self) -> Self {
        self.panic_on_call = true;
        self
    }
}

#[async_trait]
impl MappingRepository for CountingMappingRepository {
    async fn find_by_policy_principal(
        &self,
        policy_principal_id: PolicyPrincipalId,
    ) -> Result<Option<ProductUserId>, MappingRepositoryError> {
        if self.panic_on_call {
            panic!("mapping find must not be called after an earlier authoritative denial");
        }
        self.counters.mapping_find.fetch_add(1, Ordering::SeqCst);
        self.counters.push_trace("mapping_loaded");
        self.inner
            .find_by_policy_principal(policy_principal_id)
            .await
    }

    async fn create_or_resolve(
        &self,
        policy_principal_id: PolicyPrincipalId,
        mapping_rule_version: &MappingRuleVersion,
    ) -> Result<MappingResolution, MappingRepositoryError> {
        if self.panic_on_call {
            panic!("mapping create must not be called after an earlier authoritative denial");
        }
        self.counters.mapping_create.fetch_add(1, Ordering::SeqCst);
        self.counters.push_trace("mapping_created");
        self.inner
            .create_or_resolve(policy_principal_id, mapping_rule_version)
            .await
    }
}

/// Tombstone repository that counts lookups and may panic when reached.
pub struct CountingTombstoneRepository {
    inner: Arc<dyn TombstoneRepository>,
    counters: Arc<RepositoryCallCounters>,
    panic_on_call: bool,
}

impl CountingTombstoneRepository {
    #[must_use]
    pub fn new(inner: Arc<dyn TombstoneRepository>, counters: Arc<RepositoryCallCounters>) -> Self {
        Self {
            inner,
            counters,
            panic_on_call: false,
        }
    }

    #[must_use]
    pub fn panic_on_call(mut self) -> Self {
        self.panic_on_call = true;
        self
    }
}

#[async_trait]
impl TombstoneRepository for CountingTombstoneRepository {
    async fn validate_active_key_coverage(&self) -> Result<(), TombstoneRepositoryError> {
        self.inner.validate_active_key_coverage().await
    }

    async fn create(
        &self,
        external_identity: &ExternalIdentity,
    ) -> Result<TombstoneWriteResult, TombstoneRepositoryError> {
        self.inner.create(external_identity).await
    }

    async fn lookup(
        &self,
        external_identity: &ExternalIdentity,
    ) -> Result<TombstoneLookupResult, TombstoneRepositoryError> {
        if self.panic_on_call {
            panic!("tombstone lookup must not be called after an earlier authoritative denial");
        }
        self.counters
            .tombstone_lookup
            .fetch_add(1, Ordering::SeqCst);
        self.counters.push_trace("tombstone_checked");
        self.inner.lookup(external_identity).await
    }
}

/// Audit port that counts appends.
pub struct CountingIdentityAudit {
    inner: Arc<dyn IdentityAudit>,
    counters: Arc<RepositoryCallCounters>,
}

impl CountingIdentityAudit {
    #[must_use]
    pub fn new(inner: Arc<dyn IdentityAudit>, counters: Arc<RepositoryCallCounters>) -> Self {
        Self { inner, counters }
    }
}

#[async_trait]
impl IdentityAudit for CountingIdentityAudit {
    async fn append(
        &self,
        record: AppendIdentityAuditRecord,
    ) -> Result<IdentityAuditAppended, IdentityAuditError> {
        self.counters.audit_append.fetch_add(1, Ordering::SeqCst);
        self.inner.append(record).await
    }
}
