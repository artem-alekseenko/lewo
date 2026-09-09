//! Persistence boundary for mature experiment-analysis sufficient statistics.
//!
//! The worker (T180) waits until this port reports a ready mature cohort, then
//! combines those counts with the language_profile outbox watermark and
//! [`crate::application::decide_experiment`]. SQL, owner-scoped joins, and
//! private tables remain adapter concerns (ADR-0001).

use std::fmt;

use async_trait::async_trait;
use shared_kernel::ServerInstant;
use thiserror::Error;

use crate::application::decide_experiment::{
    ExperimentAnalysisInput, ExperimentOutboxWatermark, VariantPrimaryCounts,
};

/// Bounded analysis-facts failures. Owner, digest, and payload bytes are never exposed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ExperimentAnalysisFactsRepositoryError {
    #[error("onboarding experiment-analysis facts are unavailable")]
    Unavailable,
    #[error("stored experiment-analysis facts are invalid")]
    CorruptStoredState,
    #[error("onboarding experiment-analysis facts input is invalid")]
    InvalidInput,
}

/// Mature-cohort sufficient statistics for one server cutoff, excluding watermark.
#[derive(Clone, PartialEq, Eq)]
pub struct ExperimentAnalysisFacts {
    configuration_digest: [u8; 32],
    guided: VariantPrimaryCounts,
    compact: VariantPrimaryCounts,
    assigned_render_attempts: u64,
    sync_failures: u64,
    fallback_attempts: u64,
    diagnostic_exposures: u64,
    unassociated_completions: u64,
    protection_regressions: u64,
}

impl ExperimentAnalysisFacts {
    #[allow(
        clippy::too_many_arguments,
        reason = "closed analysis sufficient-statistic set matching decide_experiment input"
    )]
    pub fn new(
        configuration_digest: [u8; 32],
        guided: VariantPrimaryCounts,
        compact: VariantPrimaryCounts,
        assigned_render_attempts: u64,
        sync_failures: u64,
        fallback_attempts: u64,
        diagnostic_exposures: u64,
        unassociated_completions: u64,
        protection_regressions: u64,
    ) -> Result<Self, ExperimentAnalysisFactsRepositoryError> {
        if fallback_attempts > assigned_render_attempts {
            return Err(ExperimentAnalysisFactsRepositoryError::InvalidInput);
        }
        Ok(Self {
            configuration_digest,
            guided,
            compact,
            assigned_render_attempts,
            sync_failures,
            fallback_attempts,
            diagnostic_exposures,
            unassociated_completions,
            protection_regressions,
        })
    }

    #[must_use]
    pub const fn configuration_digest(&self) -> [u8; 32] {
        self.configuration_digest
    }

    #[must_use]
    pub const fn guided(&self) -> VariantPrimaryCounts {
        self.guided
    }

    #[must_use]
    pub const fn compact(&self) -> VariantPrimaryCounts {
        self.compact
    }

    #[must_use]
    pub const fn assigned_render_attempts(&self) -> u64 {
        self.assigned_render_attempts
    }

    #[must_use]
    pub const fn sync_failures(&self) -> u64 {
        self.sync_failures
    }

    #[must_use]
    pub const fn fallback_attempts(&self) -> u64 {
        self.fallback_attempts
    }

    #[must_use]
    pub const fn diagnostic_exposures(&self) -> u64 {
        self.diagnostic_exposures
    }

    #[must_use]
    pub const fn unassociated_completions(&self) -> u64 {
        self.unassociated_completions
    }

    #[must_use]
    pub const fn protection_regressions(&self) -> u64 {
        self.protection_regressions
    }

    /// True when every included counted exposure has a closed 24-hour window.
    #[must_use]
    pub const fn windows_are_mature(&self) -> bool {
        self.guided.open_windows() == 0 && self.compact.open_windows() == 0
    }

    /// Combine mature facts with a verified outbox watermark at `analysis_cutoff`.
    pub fn analysis_input(
        &self,
        analysis_cutoff: ServerInstant,
        input_watermark: ExperimentOutboxWatermark,
    ) -> Result<ExperimentAnalysisInput, ExperimentAnalysisFactsRepositoryError> {
        ExperimentAnalysisInput::new(
            analysis_cutoff,
            self.configuration_digest,
            input_watermark,
            self.guided,
            self.compact,
            self.assigned_render_attempts,
            self.sync_failures,
            self.fallback_attempts,
            self.diagnostic_exposures,
            self.unassociated_completions,
            self.protection_regressions,
        )
        .map_err(|_| ExperimentAnalysisFactsRepositoryError::InvalidInput)
    }
}

impl fmt::Debug for ExperimentAnalysisFacts {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ExperimentAnalysisFacts")
            .field("configuration_digest", &"REDACTED")
            .field("guided", &self.guided)
            .field("compact", &self.compact)
            .field("assigned_render_attempts", &self.assigned_render_attempts)
            .field("sync_failures", &self.sync_failures)
            .field("fallback_attempts", &self.fallback_attempts)
            .field("diagnostic_exposures", &self.diagnostic_exposures)
            .field("unassociated_completions", &self.unassociated_completions)
            .field("protection_regressions", &self.protection_regressions)
            .finish()
    }
}

/// Load outcome for one analysis cutoff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExperimentAnalysisFactsOutcome {
    /// Counted exposures still inside the reviewed 24-hour outcome window.
    WaitingForMatureWindows,
    /// Every included counted exposure has a closed window at the cutoff.
    Ready(ExperimentAnalysisFacts),
}

/// Onboarding-owned facts for mature experiment analysis (CL-003, DM-012).
///
/// Implementations of [`Self::load_language_profile_onboarding_analysis_facts`] must:
///
/// 1. derive sufficient statistics only for the reviewed layout experiment at `cutoff`;
/// 2. exclude immature counted exposures from a ready cohort, or return
///    [`ExperimentAnalysisFactsOutcome::WaitingForMatureWindows`];
/// 3. never join or query `language_profile` private tables;
/// 4. never invent missing counts; and
/// 5. fail closed as unavailable or corrupt stored state.
#[async_trait]
pub trait ExperimentAnalysisFactsRepository: Send + Sync {
    /// Load mature-cohort facts, or wait, for the reviewed layout experiment.
    async fn load_language_profile_onboarding_analysis_facts(
        &self,
        analysis_cutoff: ServerInstant,
    ) -> Result<ExperimentAnalysisFactsOutcome, ExperimentAnalysisFactsRepositoryError>;
}
