//! Owner-scoped identity deletion contribution (FR-SEC-007, CL-001, ADR-0001).
//!
//! A valid deletion instruction immediately denies protected access for the named
//! [`ProductUserId`], then idempotently removes or irreversibly de-identifies that owner's
//! personal-data contribution. Persistence stays behind an owner-scoped port: this
//! layer never issues SQL, imports SQLx, or reads another owner's rows. Authentication
//! secrets and trust material cannot be represented here. Deleted-identity tombstones
//! remain anti-rebinding integrity state (T074): they have no `ProductUserId` and MUST
//! survive cleanup without restoring data.

use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use shared_kernel::ProductUserId;
use thiserror::Error;

use super::audit_policy::{IdentityAuditPolicy, IdentityDeletionActionOutcome};
use super::ports::identity_audit::{IdentityAuditCorrelationId, IdentityAuditError};
use crate::domain::product_user::PolicyLifecycle;

/// Owner-authenticated deletion instruction. Lookup authority is [`ProductUserId`] only.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct DeletionContributionCommand {
    product_user_id: ProductUserId,
    correlation_id: Option<IdentityAuditCorrelationId>,
}

impl DeletionContributionCommand {
    #[must_use]
    pub const fn new(
        product_user_id: ProductUserId,
        correlation_id: Option<IdentityAuditCorrelationId>,
    ) -> Self {
        Self {
            product_user_id,
            correlation_id,
        }
    }

    #[must_use]
    pub const fn product_user_id(self) -> ProductUserId {
        self.product_user_id
    }

    #[must_use]
    pub const fn correlation_id(self) -> Option<IdentityAuditCorrelationId> {
        self.correlation_id
    }
}

impl fmt::Debug for DeletionContributionCommand {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DeletionContributionCommand")
            .field("identifiers", &"REDACTED")
            .finish()
    }
}

/// Immediate access-denial result of one owner-scoped deletion instruction.
///
/// `disabled`, `deletion_pending`, and `deleted` all deny protected reads and writes
/// (FR-AUTH-008). A first-time instruction transitions the owner into a denying
/// lifecycle so subsequent authorization fails closed before cleanup finishes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImmediateAccessDenial {
    Denied { lifecycle: PolicyLifecycle },
    AlreadyDenied { lifecycle: PolicyLifecycle },
    UnknownOwner,
}

impl ImmediateAccessDenial {
    #[must_use]
    pub const fn lifecycle(self) -> Option<PolicyLifecycle> {
        match self {
            Self::Denied { lifecycle } | Self::AlreadyDenied { lifecycle } => Some(lifecycle),
            Self::UnknownOwner => None,
        }
    }
}

/// Idempotent cleanup/de-identification result for one owner.
///
/// Implementations MUST delete or irreversibly de-identify owner personal rows (mapping
/// metadata, raw principal association, and audit `product_user_id` links) while retaining
/// deleted-identity tombstones without a `ProductUserId`. Retry MUST NOT restore removed
/// values or invent a new owner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeletionCleanupOutcome {
    Cleaned,
    AlreadyCleaned,
    NotApplicable,
}

/// Owner-scoped persistence failures. Credential-safe: no subject, token, or key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum IdentityDeletionRepositoryError {
    #[error("identity deletion repository is unavailable")]
    Unavailable,
    #[error("stored identity deletion state is invalid")]
    CorruptStoredState,
}

/// Application-owned port that applies one owner's deletion contribution.
///
/// Implementations MUST:
/// - look up solely by the supplied [`ProductUserId`];
/// - persist a denying lifecycle (`deletion_pending` or `deleted`) before cleanup so
///   protected access is denied immediately;
/// - delete or irreversibly de-identify that owner's personal rows, including mapping
///   metadata and audit personal links, without leaving binding/subject/token/digest
///   values in audit, outbox, or error details;
/// - retain deleted-identity tombstones as non-rebinding integrity state without a
///   `ProductUserId`;
/// - treat a repeated instruction as success (idempotent);
/// - never use an external subject, issuer, or binding as owner lookup authority.
#[async_trait]
pub trait IdentityDeletionRepository: Send + Sync {
    async fn deny_access_immediately(
        &self,
        product_user_id: ProductUserId,
    ) -> Result<ImmediateAccessDenial, IdentityDeletionRepositoryError>;

    async fn cleanup_and_deidentify(
        &self,
        product_user_id: ProductUserId,
    ) -> Result<DeletionCleanupOutcome, IdentityDeletionRepositoryError>;
}

/// Public result of one owner deletion contribution.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct IdentityDeletionContribution {
    outcome: IdentityDeletionActionOutcome,
    access_denial: ImmediateAccessDenial,
    cleanup: DeletionCleanupOutcome,
}

impl IdentityDeletionContribution {
    #[must_use]
    pub const fn outcome(self) -> IdentityDeletionActionOutcome {
        self.outcome
    }

    #[must_use]
    pub const fn access_denial(self) -> ImmediateAccessDenial {
        self.access_denial
    }

    #[must_use]
    pub const fn cleanup(self) -> DeletionCleanupOutcome {
        self.cleanup
    }
}

impl fmt::Debug for IdentityDeletionContribution {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("IdentityDeletionContribution")
            .field("outcome", &self.outcome)
            .field("access_denial", &self.access_denial)
            .field("cleanup", &self.cleanup)
            .finish()
    }
}

/// Fail-closed application errors mapped by the outer composition layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum DeletionContributionError {
    #[error("identity deletion is unavailable")]
    Unavailable,
    #[error("stored identity deletion state is invalid")]
    CorruptStoredState,
    #[error("identity deletion audit is unavailable")]
    AuditPersistenceUnavailable,
}

/// Applies the module-owned deletion contribution through owner-scoped ports only.
#[derive(Clone)]
pub struct DeletionContribution {
    repository: Arc<dyn IdentityDeletionRepository>,
    audit_policy: IdentityAuditPolicy,
}

impl DeletionContribution {
    #[must_use]
    pub fn new(
        repository: Arc<dyn IdentityDeletionRepository>,
        audit_policy: IdentityAuditPolicy,
    ) -> Self {
        Self {
            repository,
            audit_policy,
        }
    }

    /// Apply one owner's deletion instruction.
    ///
    /// Access denial runs first so protected reads and writes fail closed even if later
    /// cleanup is retried. Cleanup is idempotent. Unknown owners are indistinguishable from
    /// already-applied deletions (non-enumerating).
    pub async fn contribute(
        &self,
        command: DeletionContributionCommand,
    ) -> Result<IdentityDeletionContribution, DeletionContributionError> {
        let access_denial = self
            .repository
            .deny_access_immediately(command.product_user_id())
            .await
            .map_err(map_repository_error)?;
        assert_denying_lifecycle(access_denial)?;

        let cleanup = self
            .repository
            .cleanup_and_deidentify(command.product_user_id())
            .await
            .map_err(map_repository_error)?;
        assert_cleanup_matches_denial(access_denial, cleanup)?;

        let outcome = contribution_outcome(access_denial, cleanup);
        self.audit_policy
            .record_deletion_action(command.correlation_id(), outcome, access_denial.lifecycle())
            .await
            .map_err(map_audit_error)?;

        Ok(IdentityDeletionContribution {
            outcome,
            access_denial,
            cleanup,
        })
    }
}

fn contribution_outcome(
    access_denial: ImmediateAccessDenial,
    cleanup: DeletionCleanupOutcome,
) -> IdentityDeletionActionOutcome {
    match (access_denial, cleanup) {
        (ImmediateAccessDenial::AlreadyDenied { .. }, DeletionCleanupOutcome::AlreadyCleaned)
        | (ImmediateAccessDenial::UnknownOwner, DeletionCleanupOutcome::NotApplicable)
        | (ImmediateAccessDenial::UnknownOwner, DeletionCleanupOutcome::AlreadyCleaned) => {
            IdentityDeletionActionOutcome::AlreadyApplied
        }
        _ => IdentityDeletionActionOutcome::Completed,
    }
}

fn assert_denying_lifecycle(
    access_denial: ImmediateAccessDenial,
) -> Result<(), DeletionContributionError> {
    match access_denial {
        ImmediateAccessDenial::UnknownOwner => Ok(()),
        ImmediateAccessDenial::Denied { lifecycle }
        | ImmediateAccessDenial::AlreadyDenied { lifecycle } => match lifecycle {
            PolicyLifecycle::DeletionPending | PolicyLifecycle::Deleted => Ok(()),
            PolicyLifecycle::Active | PolicyLifecycle::Disabled => {
                Err(DeletionContributionError::CorruptStoredState)
            }
        },
    }
}

fn assert_cleanup_matches_denial(
    access_denial: ImmediateAccessDenial,
    cleanup: DeletionCleanupOutcome,
) -> Result<(), DeletionContributionError> {
    match (access_denial, cleanup) {
        (ImmediateAccessDenial::UnknownOwner, DeletionCleanupOutcome::Cleaned) => {
            Err(DeletionContributionError::CorruptStoredState)
        }
        (ImmediateAccessDenial::Denied { .. }, DeletionCleanupOutcome::NotApplicable)
        | (ImmediateAccessDenial::AlreadyDenied { .. }, DeletionCleanupOutcome::NotApplicable) => {
            Err(DeletionContributionError::CorruptStoredState)
        }
        _ => Ok(()),
    }
}

fn map_repository_error(error: IdentityDeletionRepositoryError) -> DeletionContributionError {
    match error {
        IdentityDeletionRepositoryError::Unavailable => DeletionContributionError::Unavailable,
        IdentityDeletionRepositoryError::CorruptStoredState => {
            DeletionContributionError::CorruptStoredState
        }
    }
}

fn map_audit_error(error: IdentityAuditError) -> DeletionContributionError {
    match error {
        IdentityAuditError::Unavailable => DeletionContributionError::AuditPersistenceUnavailable,
        IdentityAuditError::InvalidRecord => DeletionContributionError::CorruptStoredState,
    }
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::sync::Mutex;
    use std::task::{Context, Poll, Waker};

    use super::*;
    use crate::application::ports::identity_audit::{
        AppendIdentityAuditRecord, IdentityAudit, IdentityAuditAppended,
    };

    const OWNER_SEED: u8 = 0x11;
    const SUBJECT: &str = "leaked-subject-xyz";
    const ISSUER: &str = "https://issuer.example/leaked";

    #[derive(Clone)]
    struct FakeDeletionRepository {
        calls: Arc<Mutex<Vec<&'static str>>>,
        seen: Arc<Mutex<Vec<ProductUserId>>>,
        deny: Result<ImmediateAccessDenial, IdentityDeletionRepositoryError>,
        cleanup: Result<DeletionCleanupOutcome, IdentityDeletionRepositoryError>,
    }

    #[async_trait]
    impl IdentityDeletionRepository for FakeDeletionRepository {
        async fn deny_access_immediately(
            &self,
            product_user_id: ProductUserId,
        ) -> Result<ImmediateAccessDenial, IdentityDeletionRepositoryError> {
            self.calls.lock().expect("calls lock").push("deny");
            self.seen.lock().expect("seen lock").push(product_user_id);
            self.deny
        }

        async fn cleanup_and_deidentify(
            &self,
            product_user_id: ProductUserId,
        ) -> Result<DeletionCleanupOutcome, IdentityDeletionRepositoryError> {
            self.calls.lock().expect("calls lock").push("cleanup");
            self.seen.lock().expect("seen lock").push(product_user_id);
            self.cleanup
        }
    }

    struct RecordingAudit {
        records: Arc<Mutex<Vec<AppendIdentityAuditRecord>>>,
        result: Result<IdentityAuditAppended, IdentityAuditError>,
    }

    #[async_trait]
    impl IdentityAudit for RecordingAudit {
        async fn append(
            &self,
            record: AppendIdentityAuditRecord,
        ) -> Result<IdentityAuditAppended, IdentityAuditError> {
            self.records.lock().expect("records lock").push(record);
            self.result
        }
    }

    fn uuid_bytes(seed: u8) -> [u8; 16] {
        let mut bytes = [seed; 16];
        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        bytes
    }

    fn owner_id() -> ProductUserId {
        ProductUserId::from_bytes(uuid_bytes(OWNER_SEED))
    }

    fn command() -> DeletionContributionCommand {
        DeletionContributionCommand::new(
            owner_id(),
            Some(IdentityAuditCorrelationId(uuid_bytes(0x31))),
        )
    }

    fn audit_policy(
        result: Result<IdentityAuditAppended, IdentityAuditError>,
    ) -> (
        IdentityAuditPolicy,
        Arc<Mutex<Vec<AppendIdentityAuditRecord>>>,
    ) {
        let records = Arc::new(Mutex::new(Vec::new()));
        let policy = IdentityAuditPolicy::new(
            Arc::new(RecordingAudit {
                records: Arc::clone(&records),
                result,
            }),
            "system",
            "identity-audit-v1",
        )
        .expect("audit policy");
        (policy, records)
    }

    struct ServiceHarness {
        service: DeletionContribution,
        calls: Arc<Mutex<Vec<&'static str>>>,
        seen: Arc<Mutex<Vec<ProductUserId>>>,
        records: Arc<Mutex<Vec<AppendIdentityAuditRecord>>>,
    }

    fn service(
        deny: Result<ImmediateAccessDenial, IdentityDeletionRepositoryError>,
        cleanup: Result<DeletionCleanupOutcome, IdentityDeletionRepositoryError>,
        audit: Result<IdentityAuditAppended, IdentityAuditError>,
    ) -> ServiceHarness {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let repository = Arc::new(FakeDeletionRepository {
            calls: Arc::clone(&calls),
            seen: Arc::clone(&seen),
            deny,
            cleanup,
        });
        let (audit_policy, records) = audit_policy(audit);
        ServiceHarness {
            service: DeletionContribution::new(repository, audit_policy),
            calls,
            seen,
            records,
        }
    }

    fn ready<F: Future>(future: F) -> F::Output {
        let mut future = std::pin::pin!(future);
        let waker = Waker::noop();
        let mut context = Context::from_waker(waker);
        match future.as_mut().poll(&mut context) {
            Poll::Ready(output) => output,
            Poll::Pending => panic!("in-memory deletion future unexpectedly pending"),
        }
    }

    #[test]
    fn contribute_denies_access_before_idempotent_cleanup() {
        let harness = service(
            Ok(ImmediateAccessDenial::Denied {
                lifecycle: PolicyLifecycle::DeletionPending,
            }),
            Ok(DeletionCleanupOutcome::Cleaned),
            Ok(IdentityAuditAppended),
        );

        let contribution =
            ready(harness.service.contribute(command())).expect("deletion contribution");

        assert_eq!(
            contribution.outcome(),
            IdentityDeletionActionOutcome::Completed
        );
        assert_eq!(
            contribution.access_denial(),
            ImmediateAccessDenial::Denied {
                lifecycle: PolicyLifecycle::DeletionPending,
            }
        );
        assert_eq!(contribution.cleanup(), DeletionCleanupOutcome::Cleaned);
        assert_eq!(
            harness.calls.lock().expect("calls lock").as_slice(),
            ["deny", "cleanup"]
        );
        assert_eq!(
            harness.seen.lock().expect("seen lock").as_slice(),
            [owner_id(), owner_id()]
        );
        let records = harness.records.lock().expect("records lock");
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].category.as_str(), "data_deletion");
        assert_eq!(records[0].outcome.as_str(), "completed");
        assert_eq!(records[0].reason.as_str(), "owner_deletion");
        assert_eq!(records[0].product_user_id, None);
        assert_eq!(records[0].details[0].value().as_str(), "deletion_pending");
        assert!(!format!("{records:?}").contains(SUBJECT));
        assert!(!format!("{records:?}").contains(ISSUER));
    }

    #[test]
    fn deletion_completion_audit_leaves_no_product_user_id_link() {
        let cases = [
            (
                ImmediateAccessDenial::Denied {
                    lifecycle: PolicyLifecycle::DeletionPending,
                },
                DeletionCleanupOutcome::Cleaned,
            ),
            (
                ImmediateAccessDenial::AlreadyDenied {
                    lifecycle: PolicyLifecycle::Deleted,
                },
                DeletionCleanupOutcome::AlreadyCleaned,
            ),
            (
                ImmediateAccessDenial::UnknownOwner,
                DeletionCleanupOutcome::NotApplicable,
            ),
        ];

        for (deny, cleanup) in cases {
            let harness = service(Ok(deny), Ok(cleanup), Ok(IdentityAuditAppended));
            ready(harness.service.contribute(command())).expect("deletion contribution");
            let records = harness.records.lock().expect("records lock");
            assert_eq!(records.len(), 1);
            assert_eq!(
                records[0].product_user_id, None,
                "deletion completion audit must not recreate a ProductUserId link after cleanup"
            );
            assert_eq!(records[0].category.as_str(), "data_deletion");
            assert_eq!(records[0].reason.as_str(), "owner_deletion");
            let rendered = format!("{:?}", records[0]);
            assert!(
                !rendered.contains("11111111"),
                "audit Debug must not leak the owner identifier"
            );
            assert!(
                !rendered.contains("17, 17, 17"),
                "audit Debug must not leak ProductUserId bytes"
            );
        }

        let (policy, _) = audit_policy(Ok(IdentityAuditAppended));
        let record = policy
            .build_deletion_action_record(
                Some(IdentityAuditCorrelationId(uuid_bytes(0x31))),
                IdentityDeletionActionOutcome::Completed,
                Some(PolicyLifecycle::Deleted),
            )
            .expect("deletion audit record");
        assert_eq!(record.product_user_id, None);
        assert_eq!(record.details[0].key(), "lifecycle");
        assert_eq!(record.details[0].value().as_str(), "deleted");
    }

    #[test]
    fn repeated_instruction_is_idempotent_and_already_applied() {
        let harness = service(
            Ok(ImmediateAccessDenial::AlreadyDenied {
                lifecycle: PolicyLifecycle::Deleted,
            }),
            Ok(DeletionCleanupOutcome::AlreadyCleaned),
            Ok(IdentityAuditAppended),
        );

        let contribution = ready(harness.service.contribute(command())).expect("already applied");

        assert_eq!(
            contribution.outcome(),
            IdentityDeletionActionOutcome::AlreadyApplied
        );
        assert_eq!(
            harness.calls.lock().expect("calls lock").as_slice(),
            ["deny", "cleanup"]
        );
        assert_eq!(
            harness.records.lock().expect("records lock")[0]
                .outcome
                .as_str(),
            "already_applied"
        );
        assert_eq!(
            harness.records.lock().expect("records lock")[0].product_user_id,
            None
        );
        assert_eq!(
            harness.records.lock().expect("records lock")[0].details[0]
                .value()
                .as_str(),
            "deleted"
        );
    }

    #[test]
    fn unknown_owner_is_non_enumerating_already_applied() {
        let harness = service(
            Ok(ImmediateAccessDenial::UnknownOwner),
            Ok(DeletionCleanupOutcome::NotApplicable),
            Ok(IdentityAuditAppended),
        );

        let contribution = ready(harness.service.contribute(command())).expect("unknown owner");

        assert_eq!(
            contribution.outcome(),
            IdentityDeletionActionOutcome::AlreadyApplied
        );
        assert!(
            harness.records.lock().expect("records lock")[0]
                .details
                .is_empty()
        );
    }

    #[test]
    fn already_denied_then_first_cleanup_is_completed() {
        let harness = service(
            Ok(ImmediateAccessDenial::AlreadyDenied {
                lifecycle: PolicyLifecycle::DeletionPending,
            }),
            Ok(DeletionCleanupOutcome::Cleaned),
            Ok(IdentityAuditAppended),
        );

        let contribution = ready(harness.service.contribute(command())).expect("finish cleanup");

        assert_eq!(
            contribution.outcome(),
            IdentityDeletionActionOutcome::Completed
        );
    }

    #[test]
    fn deny_runs_before_cleanup_and_cleanup_is_skipped_when_deny_fails() {
        let harness = service(
            Err(IdentityDeletionRepositoryError::Unavailable),
            Ok(DeletionCleanupOutcome::Cleaned),
            Ok(IdentityAuditAppended),
        );

        assert_eq!(
            ready(harness.service.contribute(command())),
            Err(DeletionContributionError::Unavailable)
        );
        assert_eq!(
            harness.calls.lock().expect("calls lock").as_slice(),
            ["deny"]
        );
        assert!(harness.records.lock().expect("records lock").is_empty());
    }

    #[test]
    fn audit_failure_after_cleanup_fails_closed() {
        let harness = service(
            Ok(ImmediateAccessDenial::Denied {
                lifecycle: PolicyLifecycle::Deleted,
            }),
            Ok(DeletionCleanupOutcome::Cleaned),
            Err(IdentityAuditError::Unavailable),
        );

        assert_eq!(
            ready(harness.service.contribute(command())),
            Err(DeletionContributionError::AuditPersistenceUnavailable)
        );
        assert_eq!(
            harness.calls.lock().expect("calls lock").as_slice(),
            ["deny", "cleanup"]
        );
    }

    #[test]
    fn active_lifecycle_after_denial_fails_closed() {
        let harness = service(
            Ok(ImmediateAccessDenial::Denied {
                lifecycle: PolicyLifecycle::Active,
            }),
            Ok(DeletionCleanupOutcome::Cleaned),
            Ok(IdentityAuditAppended),
        );

        assert_eq!(
            ready(harness.service.contribute(command())),
            Err(DeletionContributionError::CorruptStoredState)
        );
        assert_eq!(
            harness.calls.lock().expect("calls lock").as_slice(),
            ["deny"]
        );
        assert!(harness.records.lock().expect("records lock").is_empty());
    }

    #[test]
    fn disabled_lifecycle_is_not_a_deletion_denial() {
        let harness = service(
            Ok(ImmediateAccessDenial::Denied {
                lifecycle: PolicyLifecycle::Disabled,
            }),
            Ok(DeletionCleanupOutcome::Cleaned),
            Ok(IdentityAuditAppended),
        );

        assert_eq!(
            ready(harness.service.contribute(command())),
            Err(DeletionContributionError::CorruptStoredState)
        );
        assert_eq!(
            harness.calls.lock().expect("calls lock").as_slice(),
            ["deny"]
        );
        assert!(harness.records.lock().expect("records lock").is_empty());
    }

    #[test]
    fn unknown_owner_cannot_claim_cleaned_rows() {
        let harness = service(
            Ok(ImmediateAccessDenial::UnknownOwner),
            Ok(DeletionCleanupOutcome::Cleaned),
            Ok(IdentityAuditAppended),
        );

        assert_eq!(
            ready(harness.service.contribute(command())),
            Err(DeletionContributionError::CorruptStoredState)
        );
    }

    #[test]
    fn known_owner_cannot_claim_not_applicable_cleanup() {
        let harness = service(
            Ok(ImmediateAccessDenial::Denied {
                lifecycle: PolicyLifecycle::DeletionPending,
            }),
            Ok(DeletionCleanupOutcome::NotApplicable),
            Ok(IdentityAuditAppended),
        );

        assert_eq!(
            ready(harness.service.contribute(command())),
            Err(DeletionContributionError::CorruptStoredState)
        );
    }

    #[test]
    fn cleanup_unavailable_fails_closed_after_deny_without_claiming_success() {
        let harness = service(
            Ok(ImmediateAccessDenial::Denied {
                lifecycle: PolicyLifecycle::DeletionPending,
            }),
            Err(IdentityDeletionRepositoryError::Unavailable),
            Ok(IdentityAuditAppended),
        );

        assert_eq!(
            ready(harness.service.contribute(command())),
            Err(DeletionContributionError::Unavailable)
        );
        assert_eq!(
            harness.calls.lock().expect("calls lock").as_slice(),
            ["deny", "cleanup"]
        );
        assert!(harness.records.lock().expect("records lock").is_empty());
    }

    #[test]
    fn debug_redacts_identifiers_and_excludes_secrets_trust_material_and_sqlx() {
        let contribution = IdentityDeletionContribution {
            outcome: IdentityDeletionActionOutcome::Completed,
            access_denial: ImmediateAccessDenial::Denied {
                lifecycle: PolicyLifecycle::DeletionPending,
            },
            cleanup: DeletionCleanupOutcome::Cleaned,
        };
        let rendered = format!("{:?} {:?}", command(), contribution);

        assert!(rendered.contains("REDACTED"));
        assert!(!rendered.contains(SUBJECT));
        assert!(!rendered.contains(ISSUER));
        assert!(!rendered.contains("11111111"));
        assert!(!rendered.contains("bearer"));
        assert!(!rendered.contains("token"));
        assert!(!rendered.contains("digest"));
        assert!(!rendered.contains("sqlx"));
        assert!(!rendered.contains("secret"));
    }
}
