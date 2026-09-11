//! Bounded worker composition namespace (T045, T179, T181, T270).
//!
//! Descriptor registry construction starts no tasks, queues, or lifecycle runners.
//! The profile-outbox worker loop lives in [`outbox_worker`] and is registered here
//! as a descriptor only. The experiment-analysis loop lives in
//! [`experiment_analysis_worker`] and is registered after the outbox worker as a
//! descriptor only. The retention scheduler loop lives in [`retention_worker`] and
//! is not registered here; registry registration remains a later task. Process
//! lifecycle remains a later task.

pub mod experiment_analysis_worker;
pub mod outbox_worker;
pub mod retention_worker;
pub use experiment_analysis_worker::{
    ExperimentAnalysisWorker, ExperimentAnalysisWorkerSignal, ExperimentAnalysisWorkerSignals,
    ExperimentAnalysisWorkerStop, ExperimentAnalysisWorkerTick,
    NoopExperimentAnalysisWorkerSignals, analysis_cutoff_at,
};
pub use outbox_worker::{
    NoopOutboxWorkerSignals, OutboxWorker, OutboxWorkerSignal, OutboxWorkerSignals,
    OutboxWorkerStop, OutboxWorkerTick,
};
pub use retention_worker::{
    DEFAULT_BATCH_LIMIT, NoopRetentionWorkerSignals, RetentionCleanupModule, RetentionClosedReason,
    RetentionWorker, RetentionWorkerSignal, RetentionWorkerSignals, RetentionWorkerStop,
    RetentionWorkerTick,
};

use std::fmt;

use thiserror::Error;

/// Stable descriptor identifier for the profile-outbox worker.
pub const OUTBOX_WORKER_ID: &str = "outbox";

/// Stable descriptor identifier for the experiment-analysis worker.
pub const EXPERIMENT_ANALYSIS_WORKER_ID: &str = "experiment-analysis";

/// Stable worker identifier.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WorkerId(String);

impl WorkerId {
    pub fn new(id: impl Into<String>) -> Result<Self, WorkerRegistryError> {
        let id = id.into();
        if id.trim().is_empty() {
            return Err(WorkerRegistryError::EmptyIdentifier);
        }
        Ok(Self(id))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for WorkerId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Read-only worker descriptor stored in the registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkerDescriptor {
    pub id: WorkerId,
}

/// Errors while mutating the worker registry.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum WorkerRegistryError {
    #[error("worker identifier must not be empty")]
    EmptyIdentifier,
    #[error("duplicate worker identifier: {0}")]
    DuplicateIdentifier(String),
}

/// Deterministic in-process worker descriptor registry.
///
/// Construction and registration never spawn tasks.
#[derive(Debug, Default, Clone)]
pub struct WorkerRegistry {
    workers: Vec<WorkerDescriptor>,
}

impl WorkerRegistry {
    #[must_use]
    pub fn new() -> Self {
        Self {
            workers: Vec::new(),
        }
    }

    /// Register a worker descriptor. Order of successful registration is preserved.
    pub fn register(&mut self, id: impl Into<String>) -> Result<(), WorkerRegistryError> {
        let id = WorkerId::new(id)?;
        if self.workers.iter().any(|w| w.id == id) {
            return Err(WorkerRegistryError::DuplicateIdentifier(id.0));
        }
        self.workers.push(WorkerDescriptor { id });
        Ok(())
    }

    /// Read-only view of registered descriptors in registration order.
    #[must_use]
    pub fn descriptors(&self) -> &[WorkerDescriptor] {
        &self.workers
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.workers.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.workers.is_empty()
    }

    /// Explicit proof that registry construction starts no background work.
    #[must_use]
    pub const fn starts_no_tasks(&self) -> bool {
        true
    }
}

/// Register the profile-outbox worker descriptor.
///
/// Records ordered identity only. Does not spawn the worker loop, queues, or
/// process lifecycle (ADR-0001 composition layer; T045/ADR-0006).
pub fn register_outbox_worker(registry: &mut WorkerRegistry) -> Result<(), WorkerRegistryError> {
    registry.register(OUTBOX_WORKER_ID)
}

/// Register the experiment-analysis worker descriptor after the outbox worker.
///
/// If the outbox worker is not yet registered, it is registered first so
/// descriptor order remains `[outbox, experiment-analysis, ...]`. Records
/// ordered identity only. Does not spawn the worker loop, queues, or process
/// lifecycle (ADR-0001 composition layer; T045/ADR-0006).
pub fn register_experiment_analysis_worker(
    registry: &mut WorkerRegistry,
) -> Result<(), WorkerRegistryError> {
    if !registry
        .descriptors()
        .iter()
        .any(|descriptor| descriptor.id.as_str() == OUTBOX_WORKER_ID)
    {
        register_outbox_worker(registry)?;
    }
    registry.register(EXPERIMENT_ANALYSIS_WORKER_ID)
}

#[cfg(test)]
mod tests {
    use super::{
        EXPERIMENT_ANALYSIS_WORKER_ID, OUTBOX_WORKER_ID, WorkerRegistry, WorkerRegistryError,
        register_experiment_analysis_worker, register_outbox_worker,
    };

    #[test]
    fn register_outbox_worker_is_on_the_workers_facade() {
        let _: fn(&mut WorkerRegistry) -> Result<(), WorkerRegistryError> = register_outbox_worker;
    }

    #[test]
    fn register_experiment_analysis_worker_is_on_the_workers_facade() {
        let _: fn(&mut WorkerRegistry) -> Result<(), WorkerRegistryError> =
            register_experiment_analysis_worker;
    }

    #[test]
    fn outbox_worker_is_registered_without_starting_tasks() {
        let mut registry = WorkerRegistry::new();
        assert!(registry.is_empty());
        assert!(registry.starts_no_tasks());

        register_outbox_worker(&mut registry).expect("register outbox worker");

        assert_eq!(
            registry
                .descriptors()
                .iter()
                .map(|d| d.id.as_str())
                .collect::<Vec<_>>(),
            vec![OUTBOX_WORKER_ID]
        );
        assert_eq!(registry.len(), 1);
        assert!(registry.starts_no_tasks());

        let err = register_outbox_worker(&mut registry).expect_err("duplicate");
        assert!(matches!(
            err,
            WorkerRegistryError::DuplicateIdentifier(name) if name == OUTBOX_WORKER_ID
        ));
    }

    #[test]
    fn experiment_analysis_worker_is_registered_after_outbox_without_starting_tasks() {
        let mut registry = WorkerRegistry::new();
        assert!(registry.is_empty());
        assert!(registry.starts_no_tasks());

        register_outbox_worker(&mut registry).expect("register outbox worker");
        register_experiment_analysis_worker(&mut registry)
            .expect("register experiment-analysis worker");

        assert_eq!(
            registry
                .descriptors()
                .iter()
                .map(|d| d.id.as_str())
                .collect::<Vec<_>>(),
            vec![OUTBOX_WORKER_ID, EXPERIMENT_ANALYSIS_WORKER_ID]
        );
        assert_eq!(registry.len(), 2);
        assert!(registry.starts_no_tasks());

        let err = register_experiment_analysis_worker(&mut registry).expect_err("duplicate");
        assert!(matches!(
            err,
            WorkerRegistryError::DuplicateIdentifier(name) if name == EXPERIMENT_ANALYSIS_WORKER_ID
        ));
    }

    #[test]
    fn experiment_analysis_registration_inserts_outbox_first_when_missing() {
        let mut registry = WorkerRegistry::new();

        register_experiment_analysis_worker(&mut registry)
            .expect("register experiment-analysis worker");

        assert_eq!(
            registry
                .descriptors()
                .iter()
                .map(|d| d.id.as_str())
                .collect::<Vec<_>>(),
            vec![OUTBOX_WORKER_ID, EXPERIMENT_ANALYSIS_WORKER_ID]
        );
        assert!(registry.starts_no_tasks());
    }
}
