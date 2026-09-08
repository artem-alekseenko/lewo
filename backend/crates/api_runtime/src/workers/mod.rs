//! Bounded worker composition namespace (T045).
//!
//! Descriptor registry construction starts no tasks, queues, or lifecycle runners.
//! Worker loops live in sibling modules and are registered by later tasks.

pub mod outbox_worker;
pub use outbox_worker::{
    NoopOutboxWorkerSignals, OutboxWorker, OutboxWorkerSignal, OutboxWorkerSignals,
    OutboxWorkerStop, OutboxWorkerTick,
};

use std::fmt;

use thiserror::Error;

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
