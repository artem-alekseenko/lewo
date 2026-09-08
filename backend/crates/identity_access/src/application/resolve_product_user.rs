//! `ResolveProductUser` — the identity resolution application use case.
//!
//! Orchestrates the authoritative identity-resolution transaction defined by
//! FR-AUTH-005/006/008 and the data-model identity resolution transaction. Product
//! decisions remain here; persistence and locking stay behind the unit-of-work port.
//!
//! Authoritative repository call order (identical to application branch order):
//! 1. begin + lock policy principal/state
//! 2. policy gate: lifecycle → product access → required consent
//! 3. tombstone lookup (only after policy allows)
//! 4. mapping load/create (only after tombstone permits)
//!
//! After [`IdentityResolutionUnitOfWork::begin_and_lock`], every exit path either
//! commits, rolls back explicitly, or drops the transaction owner so the production
//! RAII wrapper rolls back on drop (including task cancellation).

use std::sync::Arc;

use super::audit_policy::IdentityAuditPolicy;
use super::authorize_active_user::{AuthorizeActiveUser, LifecycleAuthorizationPlan};
use super::mapping_conflict_alert::MappingConflictAlert;
use super::ports::external_token_verifier::ExternalIdentity;
use super::ports::identity_audit::IdentityAuditCorrelationId;
use super::ports::identity_resolution_unit_of_work::{
    IdentityResolutionApplicationError, IdentityResolutionExecutionContext,
    IdentityResolutionTransaction, IdentityResolutionUnitOfWork, LockedPolicyView,
};
use super::ports::mapping_repository::{MappingCreateOutcome, MappingRuleVersion};
use crate::domain::eligibility::{
    AdultEligibilityDecision, EligibilityDecisionKind, EligibilityOutcome, ExperimentEligibility,
    ProductAccessDecision, evaluate_access_and_consent, evaluate_experiment_eligibility,
};
use crate::domain::product_user::ProductUser;

/// Successful identity resolution result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolvedProductUser {
    product_user: ProductUser,
    adult_eligibility: AdultEligibilityDecision,
}

impl ResolvedProductUser {
    #[must_use]
    pub const fn product_user(&self) -> ProductUser {
        self.product_user
    }

    #[must_use]
    pub const fn adult_eligibility(&self) -> AdultEligibilityDecision {
        self.adult_eligibility
    }

    #[must_use]
    pub fn experiment_eligibility(&self) -> ExperimentEligibility {
        evaluate_experiment_eligibility(self.adult_eligibility)
    }
}

/// Typed fail-closed identity resolution failures, mapped to public errors by `api_runtime`.
pub type ResolveProductUserError = IdentityResolutionApplicationError;

/// Identity resolution use case wired only to established ports.
#[derive(Clone)]
pub struct ResolveProductUser {
    unit_of_work: Arc<dyn IdentityResolutionUnitOfWork>,
    authorize_active_user: AuthorizeActiveUser,
    audit_policy: IdentityAuditPolicy,
    conflict_alert: MappingConflictAlert,
    mapping_rule_version: MappingRuleVersion,
}

impl ResolveProductUser {
    #[must_use]
    pub fn new(
        unit_of_work: Arc<dyn IdentityResolutionUnitOfWork>,
        authorize_active_user: AuthorizeActiveUser,
        audit_policy: IdentityAuditPolicy,
        conflict_alert: MappingConflictAlert,
        mapping_rule_version: MappingRuleVersion,
    ) -> Self {
        Self {
            unit_of_work,
            authorize_active_user,
            audit_policy,
            conflict_alert,
            mapping_rule_version,
        }
    }

    /// Resolve the internal product user for a verified external identity.
    pub async fn resolve(
        &self,
        external_identity: &ExternalIdentity,
        correlation_id: Option<IdentityAuditCorrelationId>,
    ) -> Result<ResolvedProductUser, ResolveProductUserError> {
        let conflict_alert = self.conflict_alert.clone();
        let build_conflict_record =
            Box::new(move |kind| conflict_alert.build_record(kind, correlation_id));
        let context = IdentityResolutionExecutionContext {
            correlation_id,
            build_conflict_record,
        };

        let mut transaction = self
            .unit_of_work
            .begin_and_lock(external_identity, context)
            .await?;

        let policy_allowed = match evaluate_policy_gate(
            transaction.policy_snapshot(),
            correlation_id,
            &self.audit_policy,
            &self.authorize_active_user,
        ) {
            PolicyGateResult::Allowed(adult_eligibility) => adult_eligibility,
            PolicyGateResult::Denied { error, audit } => {
                return commit_denial(transaction, audit, error).await;
            }
            PolicyGateResult::HardError(error) => {
                return rollback_then(transaction, error).await;
            }
        };

        let tombstone = match transaction.lookup_tombstone().await {
            Ok(value) => value,
            Err(error) => return rollback_then(transaction, error).await,
        };
        if tombstone.blocked {
            let audit = match self
                .audit_policy
                .build_deletion_instruction_record(correlation_id)
            {
                Ok(audit) => audit,
                Err(_) => {
                    return rollback_then(
                        transaction,
                        ResolveProductUserError::InvalidInternalState,
                    )
                    .await;
                }
            };
            return commit_denial(transaction, audit, ResolveProductUserError::AccountDeleted)
                .await;
        }

        let mapping_state = match transaction.load_mapping().await {
            Ok(state) => state,
            Err(error) => return finalize_mapping_stage_error(transaction, error).await,
        };

        if let Some(product_user_id) = mapping_state.existing_mapping {
            return commit_success(transaction, product_user_id, policy_allowed).await;
        }

        let written = match transaction
            .create_or_resolve_mapping(&self.mapping_rule_version)
            .await
        {
            Ok(written) => written,
            Err(error) => return finalize_mapping_stage_error(transaction, error).await,
        };

        match written.outcome {
            MappingCreateOutcome::Created => {
                let creation_audit = match self.audit_policy.build_mapping_created_record(
                    written.product_user_id,
                    &self.mapping_rule_version,
                    correlation_id,
                ) {
                    Ok(audit) => audit,
                    Err(_) => {
                        // Mapping/ProductUser writes are still uncommitted; roll them back.
                        return rollback_then(
                            transaction,
                            ResolveProductUserError::InvalidInternalState,
                        )
                        .await;
                    }
                };
                if let Err(error) = transaction.append_audits(vec![creation_audit]).await {
                    return rollback_then(transaction, error).await;
                }
            }
            MappingCreateOutcome::AuthoritativeWinner => {}
        }

        commit_success(transaction, written.product_user_id, policy_allowed).await
    }
}

enum PolicyGateResult {
    Allowed(AdultEligibilityDecision),
    Denied {
        error: ResolveProductUserError,
        audit: super::ports::identity_audit::AppendIdentityAuditRecord,
    },
    HardError(ResolveProductUserError),
}

/// Application policy gate over the locked policy snapshot.
///
/// Order: lifecycle → product access → required consent.
/// This gate must complete before any tombstone or mapping repository call.
fn evaluate_policy_gate(
    locked: &LockedPolicyView,
    correlation_id: Option<IdentityAuditCorrelationId>,
    audit_policy: &IdentityAuditPolicy,
    authorize_active_user: &AuthorizeActiveUser,
) -> PolicyGateResult {
    let Some(snapshot) = locked.snapshot.as_ref() else {
        return match audit_policy
            .build_access_unknown_record(ProductAccessDecision::Unavailable, correlation_id)
        {
            Ok(audit) => PolicyGateResult::Denied {
                error: ResolveProductUserError::EligibilityUnavailable(
                    EligibilityDecisionKind::ProductAccess,
                ),
                audit,
            },
            Err(_) => PolicyGateResult::HardError(ResolveProductUserError::InvalidInternalState),
        };
    };

    // Lifecycle denials omit product_user_id: mapping is not loaded before this gate.
    match authorize_active_user.plan_lifecycle_authorization(
        snapshot.lifecycle,
        None,
        correlation_id,
    ) {
        Ok(LifecycleAuthorizationPlan::Allowed) => {}
        Ok(LifecycleAuthorizationPlan::Denied { error, audit }) => {
            return PolicyGateResult::Denied {
                error: map_lifecycle_error(error),
                audit,
            };
        }
        Err(error) => return PolicyGateResult::HardError(map_lifecycle_error(error)),
    }

    match evaluate_access_and_consent(snapshot.product_access, snapshot.required_consent) {
        EligibilityOutcome::Eligible => PolicyGateResult::Allowed(snapshot.adult_eligibility),
        EligibilityOutcome::ProductAccessDenied => {
            match audit_policy.build_access_denied_record(correlation_id) {
                Ok(audit) => PolicyGateResult::Denied {
                    error: ResolveProductUserError::ProductAccessDenied,
                    audit,
                },
                Err(_) => {
                    PolicyGateResult::HardError(ResolveProductUserError::InvalidInternalState)
                }
            }
        }
        EligibilityOutcome::RequiredConsentUnsatisfied => {
            match audit_policy.build_consent_denied_record(correlation_id) {
                Ok(audit) => PolicyGateResult::Denied {
                    error: ResolveProductUserError::RequiredConsentUnsatisfied,
                    audit,
                },
                Err(_) => {
                    PolicyGateResult::HardError(ResolveProductUserError::InvalidInternalState)
                }
            }
        }
        EligibilityOutcome::Unavailable(EligibilityDecisionKind::ProductAccess) => {
            match audit_policy.build_access_unknown_record(snapshot.product_access, correlation_id)
            {
                Ok(audit) => PolicyGateResult::Denied {
                    error: ResolveProductUserError::EligibilityUnavailable(
                        EligibilityDecisionKind::ProductAccess,
                    ),
                    audit,
                },
                Err(_) => {
                    PolicyGateResult::HardError(ResolveProductUserError::InvalidInternalState)
                }
            }
        }
        EligibilityOutcome::Unavailable(EligibilityDecisionKind::RequiredConsent) => {
            match audit_policy
                .build_consent_unknown_record(snapshot.required_consent, correlation_id)
            {
                Ok(audit) => PolicyGateResult::Denied {
                    error: ResolveProductUserError::EligibilityUnavailable(
                        EligibilityDecisionKind::RequiredConsent,
                    ),
                    audit,
                },
                Err(_) => {
                    PolicyGateResult::HardError(ResolveProductUserError::InvalidInternalState)
                }
            }
        }
    }
}

async fn commit_denial(
    mut transaction: Box<dyn IdentityResolutionTransaction>,
    audit: super::ports::identity_audit::AppendIdentityAuditRecord,
    error: ResolveProductUserError,
) -> Result<ResolvedProductUser, ResolveProductUserError> {
    if let Err(append_error) = transaction.append_audits(vec![audit]).await {
        return rollback_then(transaction, append_error).await;
    }
    match transaction.commit().await {
        Ok(()) => Err(error),
        // Prefer truthful finalization failure over claiming the denial outcome when the
        // denial audit may not have been committed.
        Err(finalization_error) => Err(finalization_error),
    }
}

async fn commit_success(
    transaction: Box<dyn IdentityResolutionTransaction>,
    product_user_id: shared_kernel::ProductUserId,
    adult_eligibility: AdultEligibilityDecision,
) -> Result<ResolvedProductUser, ResolveProductUserError> {
    transaction.commit().await?;
    Ok(ResolvedProductUser {
        product_user: ProductUser::new(product_user_id),
        adult_eligibility,
    })
}

async fn finalize_mapping_stage_error(
    transaction: Box<dyn IdentityResolutionTransaction>,
    error: ResolveProductUserError,
) -> Result<ResolvedProductUser, ResolveProductUserError> {
    match error {
        ResolveProductUserError::MappingConflict => {
            // Conflict audit was already appended inside the open transaction.
            match transaction.commit().await {
                Ok(()) => Err(ResolveProductUserError::MappingConflict),
                Err(finalization_error) => Err(finalization_error),
            }
        }
        other => rollback_then(transaction, other).await,
    }
}

/// Explicitly roll back, then return `error`.
///
/// Selected return policy when rollback itself fails: return
/// [`ResolveProductUserError::TransactionFinalizationUnavailable`] instead of the prior
/// application error, because the connection/transaction state is no longer trustworthy
/// for claiming the original outcome. The production RAII owner also queues rollback on
/// drop if the explicit call did not complete.
async fn rollback_then(
    transaction: Box<dyn IdentityResolutionTransaction>,
    error: ResolveProductUserError,
) -> Result<ResolvedProductUser, ResolveProductUserError> {
    match transaction.rollback().await {
        Ok(()) => Err(error),
        Err(finalization_error) => Err(finalization_error),
    }
}

fn map_lifecycle_error(error: super::AuthorizeActiveUserError) -> ResolveProductUserError {
    match error {
        super::AuthorizeActiveUserError::Disabled => ResolveProductUserError::AccountDisabled,
        super::AuthorizeActiveUserError::Deleted => ResolveProductUserError::AccountDeleted,
        super::AuthorizeActiveUserError::AuditPersistenceUnavailable => {
            ResolveProductUserError::AuditPersistenceUnavailable
        }
    }
}
