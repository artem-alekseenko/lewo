//! Module-owned construction of experiment-analysis ports without exposing SQL adapters.

use std::sync::Arc;

use sqlx::PgPool;

use crate::application::{ExperimentAnalysisFactsRepository, ExperimentAnalysisSnapshotRepository};
use crate::infrastructure::repositories::analysis_facts_adapter::SqlxExperimentAnalysisFactsRepository;
use crate::infrastructure::repositories::analysis_snapshot_repository::SqlxAnalysisSnapshotRepository;

/// Construct facts and snapshot ports for the experiment-analysis worker.
#[must_use]
pub fn experiment_analysis_ports(
    pool: PgPool,
) -> (
    Arc<dyn ExperimentAnalysisFactsRepository>,
    Arc<dyn ExperimentAnalysisSnapshotRepository>,
) {
    (
        Arc::new(SqlxExperimentAnalysisFactsRepository::new(pool.clone())),
        Arc::new(SqlxAnalysisSnapshotRepository::new(pool)),
    )
}
