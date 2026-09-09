//! Public onboarding read of a persisted experiment-analysis snapshot.
//!
//! `ReadExperimentReport` returns the immutable decision inputs, algorithm version,
//! interval, guardrails, and result stored at a server cutoff. It does not recompute
//! the T175 engine, persist snapshots, or stop experimental delivery. Missing
//! snapshots fail closed as not found; they are never synthesized.

use std::sync::Arc;

use shared_kernel::ServerInstant;
use thiserror::Error;

pub use super::ports::read_experiment_report::{
    AnalysisSnapshotId, ExperimentAnalysisSnapshotRepository,
    ExperimentAnalysisSnapshotRepositoryError, ExperimentReport, PersistExperimentAnalysisOutcome,
};

/// Fail-closed, bounded outcomes for the experiment-report read use case.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ReadExperimentReportError {
    #[error("onboarding experiment report was not found")]
    ResourceNotFound,
    #[error("onboarding experiment report is unavailable")]
    Unavailable,
    #[error("stored experiment report is invalid")]
    CorruptStoredState,
}

/// Reads one persisted analysis snapshot through the application-owned port.
#[derive(Clone)]
pub struct ReadExperimentReport {
    snapshots: Arc<dyn ExperimentAnalysisSnapshotRepository>,
}

impl ReadExperimentReport {
    #[must_use]
    pub fn new(snapshots: Arc<dyn ExperimentAnalysisSnapshotRepository>) -> Self {
        Self { snapshots }
    }

    /// Return the persisted report at `analysis_cutoff`, or fail closed.
    ///
    /// The cutoff is the unique snapshot key for the reviewed layout experiment.
    /// `Ok` is the stored input/algorithm/interval/guardrail/result tuple. Absence
    /// is [`ReadExperimentReportError::ResourceNotFound`], never an empty placeholder.
    pub async fn read(
        &self,
        analysis_cutoff: ServerInstant,
    ) -> Result<ExperimentReport, ReadExperimentReportError> {
        self.snapshots
            .load_language_profile_onboarding_snapshot(analysis_cutoff)
            .await
            .map_err(map_repository_error)?
            .ok_or(ReadExperimentReportError::ResourceNotFound)
    }
}

fn map_repository_error(
    error: ExperimentAnalysisSnapshotRepositoryError,
) -> ReadExperimentReportError {
    match error {
        ExperimentAnalysisSnapshotRepositoryError::Unavailable => {
            ReadExperimentReportError::Unavailable
        }
        ExperimentAnalysisSnapshotRepositoryError::CorruptStoredState => {
            ReadExperimentReportError::CorruptStoredState
        }
    }
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::sync::{Arc, Mutex};
    use std::task::{Context, Poll, Waker};

    use async_trait::async_trait;
    use shared_kernel::ServerInstant;

    use super::*;
    use crate::application::decide_experiment::{
        ExperimentAnalysisSnapshot, ExperimentDecision, ExperimentDecisionReason,
        ExperimentGuardrailCounts, ExperimentOutboxWatermark, INTERVAL_ALGORITHM_VERSION,
    };
    use crate::application::derive_experiment_outcomes::OUTCOME_RULE_VERSION;
    use crate::application::ports::experiment_configuration_repository::{
        LanguageProfileOnboardingExperimentId, LanguageProfileOnboardingExperimentVersion,
    };

    const CUTOFF_MICROS: i64 = 1_800_000_000_000_000;
    const CREATED_MICROS: i64 = CUTOFF_MICROS + 1;
    const EXPIRES_MICROS: i64 = CUTOFF_MICROS + 90 * 24 * 60 * 60 * 1_000_000;

    fn cutoff() -> ServerInstant {
        ServerInstant::from_unix_micros(CUTOFF_MICROS)
    }

    fn uuid_bytes(seed: u8) -> [u8; 16] {
        let mut bytes = [seed; 16];
        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        bytes
    }

    fn digest() -> [u8; 32] {
        [0xA5; 32]
    }

    fn report() -> ExperimentReport {
        ExperimentReport::try_from_stored(
            AnalysisSnapshotId::from_bytes(uuid_bytes(0x51)),
            LanguageProfileOnboardingExperimentId,
            LanguageProfileOnboardingExperimentVersion,
            cutoff(),
            digest(),
            ExperimentOutboxWatermark::drained(),
            OUTCOME_RULE_VERSION,
            INTERVAL_ALGORITHM_VERSION,
            200,
            100,
            200,
            130,
            ExperimentGuardrailCounts::new(0, 0, 0, 170, 0, 0, 0),
            "0.15000000",
            "0.05312300",
            "0.24297363",
            ExperimentDecision::CompactWinner,
            ExperimentDecisionReason::CompactWinner,
            ServerInstant::from_unix_micros(CREATED_MICROS),
            ServerInstant::from_unix_micros(EXPIRES_MICROS),
        )
        .expect("persisted report")
    }

    #[derive(Clone)]
    struct FakeSnapshots {
        load:
            Arc<Mutex<Result<Option<ExperimentReport>, ExperimentAnalysisSnapshotRepositoryError>>>,
    }

    #[async_trait]
    impl ExperimentAnalysisSnapshotRepository for FakeSnapshots {
        async fn load_language_profile_onboarding_snapshot(
            &self,
            _analysis_cutoff: ServerInstant,
        ) -> Result<Option<ExperimentReport>, ExperimentAnalysisSnapshotRepositoryError> {
            self.load.lock().expect("load").clone()
        }

        async fn persist_language_profile_onboarding_snapshot(
            &self,
            _snapshot: &ExperimentAnalysisSnapshot,
        ) -> Result<PersistExperimentAnalysisOutcome, ExperimentAnalysisSnapshotRepositoryError>
        {
            Err(ExperimentAnalysisSnapshotRepositoryError::Unavailable)
        }
    }

    fn ready<F: Future>(future: F) -> F::Output {
        let mut future = std::pin::pin!(future);
        let waker = Waker::noop();
        let mut context = Context::from_waker(waker);
        match future.as_mut().poll(&mut context) {
            Poll::Ready(output) => output,
            Poll::Pending => panic!("in-memory report future unexpectedly pending"),
        }
    }

    fn service(
        load: Result<Option<ExperimentReport>, ExperimentAnalysisSnapshotRepositoryError>,
    ) -> ReadExperimentReport {
        ReadExperimentReport::new(Arc::new(FakeSnapshots {
            load: Arc::new(Mutex::new(load)),
        }))
    }

    #[test]
    fn read_returns_persisted_inputs_algorithm_interval_guardrails_and_result() {
        let loaded = ready(service(Ok(Some(report()))).read(cutoff())).expect("report");
        assert_eq!(
            loaded.analysis_snapshot_id(),
            report().analysis_snapshot_id()
        );
        assert_eq!(loaded.analysis_cutoff(), cutoff());
        assert_eq!(loaded.configuration_digest(), digest());
        assert!(loaded.input_watermark().is_drained());
        assert_eq!(loaded.outcome_rule_version(), OUTCOME_RULE_VERSION);
        assert_eq!(
            loaded.interval_algorithm_version(),
            INTERVAL_ALGORITHM_VERSION
        );
        assert_eq!(loaded.guided_exposures(), 200);
        assert_eq!(loaded.guided_completions(), 100);
        assert_eq!(loaded.compact_exposures(), 200);
        assert_eq!(loaded.compact_completions(), 130);
        assert_eq!(loaded.guardrail_counts().abandonment(), 170);
        assert_eq!(loaded.effect_point(), "0.15000000");
        assert_eq!(loaded.effect_lower(), "0.05312300");
        assert_eq!(loaded.effect_upper(), "0.24297363");
        assert_eq!(loaded.decision(), ExperimentDecision::CompactWinner);
        assert_eq!(
            loaded.decision_reason(),
            ExperimentDecisionReason::CompactWinner
        );
        assert_eq!(loaded.decision().as_str(), "compact_winner");
        assert_eq!(
            loaded.created_at(),
            ServerInstant::from_unix_micros(CREATED_MICROS)
        );
        assert_eq!(
            loaded.expires_at(),
            ServerInstant::from_unix_micros(EXPIRES_MICROS)
        );
    }

    #[test]
    fn missing_snapshot_is_not_found_and_is_not_invented() {
        assert_eq!(
            ready(service(Ok(None)).read(cutoff())).err(),
            Some(ReadExperimentReportError::ResourceNotFound)
        );
    }

    #[test]
    fn unavailable_and_corrupt_repository_errors_fail_closed() {
        assert_eq!(
            ready(
                service(Err(ExperimentAnalysisSnapshotRepositoryError::Unavailable)).read(cutoff())
            )
            .err(),
            Some(ReadExperimentReportError::Unavailable)
        );
        assert_eq!(
            ready(
                service(Err(
                    ExperimentAnalysisSnapshotRepositoryError::CorruptStoredState
                ))
                .read(cutoff())
            )
            .err(),
            Some(ReadExperimentReportError::CorruptStoredState)
        );
    }

    #[test]
    fn unknown_versions_and_inverted_counts_are_corrupt() {
        assert_eq!(
            ExperimentReport::try_from_stored(
                AnalysisSnapshotId::from_bytes(uuid_bytes(0x51)),
                LanguageProfileOnboardingExperimentId,
                LanguageProfileOnboardingExperimentVersion,
                cutoff(),
                digest(),
                ExperimentOutboxWatermark::drained(),
                "unknown-outcome-v1",
                INTERVAL_ALGORITHM_VERSION,
                10,
                5,
                10,
                5,
                ExperimentGuardrailCounts::new(0, 0, 0, 0, 0, 0, 0),
                "0.00000000",
                "0.00000000",
                "0.00000000",
                ExperimentDecision::Inconclusive,
                ExperimentDecisionReason::NoCountedExposure,
                ServerInstant::from_unix_micros(CREATED_MICROS),
                ServerInstant::from_unix_micros(EXPIRES_MICROS),
            )
            .err(),
            Some(ExperimentAnalysisSnapshotRepositoryError::CorruptStoredState)
        );
        assert_eq!(
            ExperimentReport::try_from_stored(
                AnalysisSnapshotId::from_bytes(uuid_bytes(0x51)),
                LanguageProfileOnboardingExperimentId,
                LanguageProfileOnboardingExperimentVersion,
                cutoff(),
                digest(),
                ExperimentOutboxWatermark::drained(),
                OUTCOME_RULE_VERSION,
                "unknown-interval-v1",
                10,
                5,
                10,
                5,
                ExperimentGuardrailCounts::new(0, 0, 0, 0, 0, 0, 0),
                "0.00000000",
                "0.00000000",
                "0.00000000",
                ExperimentDecision::Inconclusive,
                ExperimentDecisionReason::NoCountedExposure,
                ServerInstant::from_unix_micros(CREATED_MICROS),
                ServerInstant::from_unix_micros(EXPIRES_MICROS),
            )
            .err(),
            Some(ExperimentAnalysisSnapshotRepositoryError::CorruptStoredState)
        );
        assert_eq!(
            ExperimentReport::try_from_stored(
                AnalysisSnapshotId::from_bytes(uuid_bytes(0x51)),
                LanguageProfileOnboardingExperimentId,
                LanguageProfileOnboardingExperimentVersion,
                cutoff(),
                digest(),
                ExperimentOutboxWatermark::drained(),
                OUTCOME_RULE_VERSION,
                INTERVAL_ALGORITHM_VERSION,
                10,
                11,
                10,
                5,
                ExperimentGuardrailCounts::new(0, 0, 0, 0, 0, 0, 0),
                "0.00000000",
                "0.00000000",
                "0.00000000",
                ExperimentDecision::Inconclusive,
                ExperimentDecisionReason::NoCountedExposure,
                ServerInstant::from_unix_micros(CREATED_MICROS),
                ServerInstant::from_unix_micros(EXPIRES_MICROS),
            )
            .err(),
            Some(ExperimentAnalysisSnapshotRepositoryError::CorruptStoredState)
        );
        assert_eq!(ExperimentDecision::try_from_stored("maybe_winner"), None);
        assert_eq!(
            ExperimentDecisionReason::try_from_stored("made_up_reason"),
            None
        );
        assert_eq!(
            ExperimentDecision::try_from_stored("safety_stopped"),
            Some(ExperimentDecision::SafetyStopped)
        );
        assert_eq!(
            ExperimentDecisionReason::try_from_stored("pending_outbox_backlog"),
            Some(ExperimentDecisionReason::PendingOutboxBacklog)
        );
    }

    #[test]
    fn debug_redacts_digest_and_snapshot_id_and_errors_omit_bytes() {
        let rendered = format!("{:?}", report());
        assert!(rendered.contains("ExperimentReport"));
        assert!(rendered.contains("REDACTED"));
        assert!(!rendered.contains("a5a5a5a5"));
        assert!(!rendered.contains("51515151"));
        assert_eq!(
            format!("{:?}", report().analysis_snapshot_id()),
            "AnalysisSnapshotId(REDACTED)"
        );
        let error_text = format!(
            "{:?} {}",
            ReadExperimentReportError::Unavailable,
            ReadExperimentReportError::Unavailable
        );
        let lower = error_text.to_ascii_lowercase();
        assert!(!lower.contains("postgres"));
        assert!(!lower.contains("a5a5"));
    }
}
