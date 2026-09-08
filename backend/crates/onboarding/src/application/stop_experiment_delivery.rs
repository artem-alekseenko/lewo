//! Immediate stop of new experimental delivery after a confirmed protection regression
//! (FR-EXP-014, FR-EXP-015, FM-EXP-003).
//!
//! Confirmed privacy, consent, security, child-safety, payment, or accessibility
//! regression (or the analysis-engine aggregate protection count) must stop new
//! experimental assignment. The owning configuration row becomes `stopped` with
//! `protection_regression`. New onboarding then uses guided behavior without new
//! assignments (T152/T154 already refuse persist unless the row is Active). Accepted
//! profile data is not mutated. The experiment-stop audit is persisted in the same
//! owning transaction as a successful Active → Stopped transition so an audit-write
//! failure leaves delivery Active.

use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use thiserror::Error;

use super::audit_policy::{OnboardingAuditPolicy, OnboardingExperimentStopReason};
use super::ports::onboarding_audit::{
    AppendOnboardingAuditRecord, OnboardingAuditCorrelationId, OnboardingAuditError,
};

const EXPERIMENT_VERSION_AUDIT: &str = "1";

/// Command that records a confirmed protection regression and stops new delivery.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct StopExperimentDeliveryCommand {
    reason: OnboardingExperimentStopReason,
    correlation_id: Option<OnboardingAuditCorrelationId>,
}

impl StopExperimentDeliveryCommand {
    #[must_use]
    pub const fn new(
        reason: OnboardingExperimentStopReason,
        correlation_id: Option<OnboardingAuditCorrelationId>,
    ) -> Self {
        Self {
            reason,
            correlation_id,
        }
    }

    #[must_use]
    pub const fn reason(self) -> OnboardingExperimentStopReason {
        self.reason
    }

    #[must_use]
    pub const fn correlation_id(self) -> Option<OnboardingAuditCorrelationId> {
        self.correlation_id
    }
}

impl fmt::Debug for StopExperimentDeliveryCommand {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("StopExperimentDeliveryCommand")
            .field("reason", &self.reason)
            .field("correlation_id", &self.correlation_id)
            .finish()
    }
}

/// Result of requesting an immediate protection-regression stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopExperimentDeliveryOutcome {
    /// The version-1 layout experiment transitioned Active → Stopped.
    Stopped,
    /// Delivery was already inactive (draft, stopped, ended, or missing).
    AlreadyInactive,
}

/// Fail-closed stop errors. Storage details are never exposed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum StopExperimentDeliveryError {
    #[error("experiment delivery stop is unavailable")]
    Unavailable,
}

/// Persistence boundary for the protection-regression stop (ADR-0001).
///
/// Implementations MUST serialize the lifecycle transition with assignment persist
/// so a concurrent insert cannot commit after observing Active and before this stop
/// commits (T154, FR-EXP-015). When the outcome is [`StopExperimentDeliveryOutcome::Stopped`],
/// implementations MUST persist `audit` in the same owning transaction. Already-inactive
/// outcomes MUST NOT insert a second stop audit and MUST NOT mutate accepted profile data.
#[async_trait]
pub trait StopExperimentDeliveryRepository: Send + Sync {
    async fn stop_language_profile_onboarding_experiment_delivery(
        &self,
        audit: AppendOnboardingAuditRecord,
    ) -> Result<StopExperimentDeliveryOutcome, StopExperimentDeliveryError>;
}

/// Stops new experimental delivery and records the experiment-stop audit.
#[derive(Clone)]
pub struct StopExperimentDelivery {
    repository: Arc<dyn StopExperimentDeliveryRepository>,
    audit_policy: OnboardingAuditPolicy,
}

impl StopExperimentDelivery {
    #[must_use]
    pub fn new(
        repository: Arc<dyn StopExperimentDeliveryRepository>,
        audit_policy: OnboardingAuditPolicy,
    ) -> Self {
        Self {
            repository,
            audit_policy,
        }
    }

    /// Stop new assignments after a confirmed protection regression, or no-op if already inactive.
    #[must_use = "experiment-delivery stop success or failure must be handled"]
    pub async fn stop(
        &self,
        command: StopExperimentDeliveryCommand,
    ) -> Result<StopExperimentDeliveryOutcome, StopExperimentDeliveryError> {
        let audit = self
            .audit_policy
            .build_experiment_stop_record(
                command.correlation_id,
                command.reason,
                EXPERIMENT_VERSION_AUDIT,
            )
            .map_err(map_audit_error)?;
        self.repository
            .stop_language_profile_onboarding_experiment_delivery(audit)
            .await
    }
}

fn map_audit_error(error: OnboardingAuditError) -> StopExperimentDeliveryError {
    match error {
        OnboardingAuditError::InvalidRecord | OnboardingAuditError::Unavailable => {
            StopExperimentDeliveryError::Unavailable
        }
    }
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::sync::{Arc, Mutex};
    use std::task::{Context, Poll, Waker};

    use async_trait::async_trait;

    use super::*;
    use crate::application::ports::onboarding_audit::{
        OnboardingAudit, OnboardingAuditAppended, OnboardingAuditDetail,
    };

    fn ready<F: Future>(future: F) -> F::Output {
        let mut future = std::pin::pin!(future);
        let waker = Waker::noop();
        let mut context = Context::from_waker(waker);
        match future.as_mut().poll(&mut context) {
            Poll::Ready(output) => output,
            Poll::Pending => panic!("in-memory stop future unexpectedly pending"),
        }
    }

    fn correlation() -> OnboardingAuditCorrelationId {
        let mut bytes = [0x51; 16];
        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        OnboardingAuditCorrelationId::from_bytes(bytes)
    }

    fn command(reason: OnboardingExperimentStopReason) -> StopExperimentDeliveryCommand {
        StopExperimentDeliveryCommand::new(reason, Some(correlation()))
    }

    struct MemoryStop {
        outcome: Mutex<Result<StopExperimentDeliveryOutcome, StopExperimentDeliveryError>>,
        audits: Mutex<Vec<AppendOnboardingAuditRecord>>,
        persist_calls: Mutex<u32>,
        fail_after_capturing_audit: Mutex<bool>,
    }

    impl MemoryStop {
        fn with(
            outcome: Result<StopExperimentDeliveryOutcome, StopExperimentDeliveryError>,
        ) -> Arc<Self> {
            Arc::new(Self {
                outcome: Mutex::new(outcome),
                audits: Mutex::new(Vec::new()),
                persist_calls: Mutex::new(0),
                fail_after_capturing_audit: Mutex::new(false),
            })
        }
    }

    #[async_trait]
    impl StopExperimentDeliveryRepository for MemoryStop {
        async fn stop_language_profile_onboarding_experiment_delivery(
            &self,
            audit: AppendOnboardingAuditRecord,
        ) -> Result<StopExperimentDeliveryOutcome, StopExperimentDeliveryError> {
            *self.persist_calls.lock().expect("persist calls") += 1;
            let outcome = *self.outcome.lock().expect("outcome");
            if let Ok(StopExperimentDeliveryOutcome::Stopped) = outcome {
                self.audits.lock().expect("audits").push(audit);
                if *self
                    .fail_after_capturing_audit
                    .lock()
                    .expect("fail after audit")
                {
                    self.audits.lock().expect("audits").clear();
                    return Err(StopExperimentDeliveryError::Unavailable);
                }
            }
            outcome
        }
    }

    struct RejectingAudit;

    #[async_trait]
    impl OnboardingAudit for RejectingAudit {
        async fn append(
            &self,
            _record: AppendOnboardingAuditRecord,
        ) -> Result<OnboardingAuditAppended, OnboardingAuditError> {
            unreachable!("stop use case must not append through the policy writer");
        }
    }

    fn service(repository: Arc<MemoryStop>) -> StopExperimentDelivery {
        StopExperimentDelivery::new(
            repository,
            OnboardingAuditPolicy::new(Arc::new(RejectingAudit), "onboarding-audit-v1")
                .expect("policy"),
        )
    }

    fn detail_pairs(record: &AppendOnboardingAuditRecord) -> Vec<(&str, &str)> {
        record
            .details
            .iter()
            .map(|detail| match detail {
                OnboardingAuditDetail::ErrorCode(value) => ("error_code", value.as_str()),
                OnboardingAuditDetail::FallbackKind(value) => ("fallback_kind", value.as_str()),
                OnboardingAuditDetail::AssignmentDecision(value) => {
                    ("assignment_decision", value.as_str())
                }
                OnboardingAuditDetail::TimingMode(value) => ("timing_mode", value.as_str()),
                OnboardingAuditDetail::TimingRuleVersion(value) => {
                    ("timing_rule_version", value.as_str())
                }
                OnboardingAuditDetail::EventResult(value) => ("event_result", value.as_str()),
                OnboardingAuditDetail::ExperimentDecision(value) => {
                    ("experiment_decision", value.as_str())
                }
                OnboardingAuditDetail::ExperimentVersion(value) => {
                    ("experiment_version", value.as_str())
                }
                OnboardingAuditDetail::RetentionAction(value) => {
                    ("retention_action", value.as_str())
                }
            })
            .collect()
    }

    #[test]
    fn active_protection_regression_stops_delivery_and_records_guided_safety_stop_audit() {
        let repository = MemoryStop::with(Ok(StopExperimentDeliveryOutcome::Stopped));
        let outcome = ready(service(Arc::clone(&repository)).stop(command(
            OnboardingExperimentStopReason::ProtectionRegression,
        )))
        .expect("stopped");
        assert_eq!(outcome, StopExperimentDeliveryOutcome::Stopped);
        assert_eq!(*repository.persist_calls.lock().expect("persist"), 1);
        let records = repository.audits.lock().expect("audits");
        assert_eq!(records.len(), 1);
        let record = &records[0];
        assert_eq!(record.category.as_str(), "experiment_safety_stop");
        assert_eq!(record.outcome.as_str(), "stopped");
        assert_eq!(record.reason.as_str(), "protection_regression");
        assert_eq!(record.product_user_id, None);
        assert_eq!(record.document_id, None);
        assert_eq!(record.assignment_id, None);
        assert_eq!(
            detail_pairs(record),
            vec![
                ("experiment_decision", "safety_stopped"),
                ("experiment_version", "1"),
                ("fallback_kind", "guided"),
            ]
        );
    }

    #[test]
    fn specific_regression_classes_are_recorded_on_the_stop_audit() {
        let repository = MemoryStop::with(Ok(StopExperimentDeliveryOutcome::Stopped));
        ready(
            service(Arc::clone(&repository))
                .stop(command(OnboardingExperimentStopReason::PrivacyRegression)),
        )
        .expect("stopped");
        assert_eq!(
            repository.audits.lock().expect("audits")[0].reason.as_str(),
            "privacy"
        );
    }

    #[test]
    fn already_inactive_is_idempotent_and_does_not_write_another_stop_audit() {
        let repository = MemoryStop::with(Ok(StopExperimentDeliveryOutcome::AlreadyInactive));
        let outcome = ready(service(Arc::clone(&repository)).stop(command(
            OnboardingExperimentStopReason::AccessibilityRegression,
        )))
        .expect("already inactive");
        assert_eq!(outcome, StopExperimentDeliveryOutcome::AlreadyInactive);
        assert_eq!(*repository.persist_calls.lock().expect("persist"), 1);
        assert!(repository.audits.lock().expect("audits").is_empty());
    }

    #[test]
    fn repository_unavailable_fails_closed_without_a_persisted_audit() {
        let repository = MemoryStop::with(Err(StopExperimentDeliveryError::Unavailable));
        let error = ready(
            service(Arc::clone(&repository))
                .stop(command(OnboardingExperimentStopReason::SecurityRegression)),
        )
        .expect_err("unavailable");
        assert_eq!(error, StopExperimentDeliveryError::Unavailable);
        assert!(repository.audits.lock().expect("audits").is_empty());
        let rendered = format!("{error:?} {error}");
        let lower = rendered.to_ascii_lowercase();
        assert!(!lower.contains("postgres"));
        assert!(!lower.contains("password"));
    }

    #[test]
    fn audit_write_failure_during_stop_fails_closed_and_does_not_keep_a_stop_audit() {
        let repository = MemoryStop::with(Ok(StopExperimentDeliveryOutcome::Stopped));
        *repository
            .fail_after_capturing_audit
            .lock()
            .expect("fail after audit") = true;
        let error = ready(service(Arc::clone(&repository)).stop(command(
            OnboardingExperimentStopReason::ProtectionRegression,
        )))
        .expect_err("audit unavailable");
        assert_eq!(error, StopExperimentDeliveryError::Unavailable);
        assert!(repository.audits.lock().expect("audits").is_empty());
    }

    #[test]
    fn command_debug_omits_no_owner_and_exposes_only_bounded_reason() {
        let rendered = format!(
            "{:?}",
            command(OnboardingExperimentStopReason::ConsentRegression)
        );
        assert!(rendered.contains("ConsentRegression"));
        assert!(!rendered.to_ascii_lowercase().contains("product_user"));
        assert!(!rendered.to_ascii_lowercase().contains("binding"));
    }
}
