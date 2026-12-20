//! Operator use case `activate_version` (FR-016, FR-025, data-model.md).
//!
//! One unit of work makes an `imported` version `active` and the previously
//! active version of the same source `superseded`, with its L0 deletion deadline
//! [`PREVIOUS_VERSION_RETENTION_DAYS`] after activation. Times come from storage.
//! An audit record is written after the commit.

use std::fmt;

use async_trait::async_trait;
use shared_kernel::ServerInstant;

use crate::application::import_snapshot::{AuditError, VersionLabel};
use crate::domain::provenance::{SourceId, SourceVersionId};

/// Days after activation until the superseded version's L0 rows are deleted (FR-016).
pub const PREVIOUS_VERSION_RETENTION_DAYS: u32 = 5;

/// The version that was active before the activation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SupersededVersion {
    pub source_version_id: SourceVersionId,
    pub version_label: VersionLabel,
    pub delete_after: ServerInstant,
}

/// Result of a committed activation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Activation {
    pub source_version_id: SourceVersionId,
    pub version_label: VersionLabel,
    pub activated_at: ServerInstant,
    pub superseded: Option<SupersededVersion>,
}

/// Storage failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivationStoreError {
    /// The source has no version with this label.
    UnknownVersion,
    /// The version is already `active`, `superseded` or `deleted`.
    NotImported,
    /// Another activation of the same source committed first.
    ConcurrentActivation,
    Unavailable,
}

/// Switches the active version of a source in one transaction.
#[async_trait]
pub trait VersionActivationStore: Send + Sync {
    /// Activates the `imported` version `label` and supersedes the active one,
    /// setting its `delete_after` to activation time plus `retention_days`.
    async fn activate(
        &self,
        source_id: &SourceId,
        label: &VersionLabel,
        retention_days: u32,
    ) -> Result<Activation, ActivationStoreError>;
}

/// Writes the operator audit record of a committed activation (FR-025). The
/// record holds identifiers and times, never dictionary or typed text.
pub trait ActivationAuditLog: Send + Sync {
    fn record_activation(
        &self,
        source_id: &SourceId,
        activation: &Activation,
    ) -> Result<(), AuditError>;
}

/// Why an activation failed. Every variant except `Audit` leaves the versions unchanged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActivationError {
    Store(ActivationStoreError),
    /// The activation was committed but its audit record could not be written.
    Audit {
        source_version_id: SourceVersionId,
        error: AuditError,
    },
}

impl fmt::Display for ActivationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Store(ActivationStoreError::UnknownVersion) => {
                write!(f, "no version with this label exists for the source")
            }
            Self::Store(ActivationStoreError::NotImported) => {
                write!(f, "version is not in status imported")
            }
            Self::Store(ActivationStoreError::ConcurrentActivation) => {
                write!(
                    f,
                    "another version of the source was activated concurrently"
                )
            }
            Self::Store(ActivationStoreError::Unavailable) => write!(f, "database unavailable"),
            Self::Audit { error, .. } => {
                write!(f, "version activated but audit record failed: {}", error.0)
            }
        }
    }
}

impl std::error::Error for ActivationError {}

impl From<ActivationStoreError> for ActivationError {
    fn from(error: ActivationStoreError) -> Self {
        Self::Store(error)
    }
}

/// Activates the imported version `label` of `source_id`.
pub async fn activate_version(
    store: &dyn VersionActivationStore,
    audit: &dyn ActivationAuditLog,
    source_id: &SourceId,
    label: &VersionLabel,
) -> Result<Activation, ActivationError> {
    let activation = store
        .activate(source_id, label, PREVIOUS_VERSION_RETENTION_DAYS)
        .await?;
    audit
        .record_activation(source_id, &activation)
        .map_err(|error| ActivationError::Audit {
            source_version_id: activation.source_version_id,
            error,
        })?;
    Ok(activation)
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::pin::pin;
    use std::sync::Mutex;
    use std::task::{Context, Poll, Waker};

    use async_trait::async_trait;
    use shared_kernel::ServerInstant;

    use super::{
        Activation, ActivationAuditLog, ActivationError, ActivationStoreError,
        PREVIOUS_VERSION_RETENTION_DAYS, VersionActivationStore, activate_version,
    };
    use crate::application::import_snapshot::{AuditError, VersionLabel};
    use crate::domain::provenance::{SourceId, SourceVersionId};

    fn block_on<F: Future>(future: F) -> F::Output {
        let mut future = pin!(future);
        match future
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
        {
            Poll::Ready(output) => output,
            Poll::Pending => panic!("fake future pending"),
        }
    }

    struct FakeStore(Result<(), ActivationStoreError>, Mutex<Vec<u32>>);

    #[async_trait]
    impl VersionActivationStore for FakeStore {
        async fn activate(
            &self,
            _: &SourceId,
            label: &VersionLabel,
            retention_days: u32,
        ) -> Result<Activation, ActivationStoreError> {
            self.1.lock().expect("log").push(retention_days);
            self.0.map(|()| Activation {
                source_version_id: SourceVersionId::from_bytes([1; 16]),
                version_label: label.clone(),
                activated_at: ServerInstant::from_unix_micros(10),
                superseded: None,
            })
        }
    }

    struct FakeAudit(Mutex<Vec<String>>);

    impl ActivationAuditLog for FakeAudit {
        fn record_activation(
            &self,
            _: &SourceId,
            activation: &Activation,
        ) -> Result<(), AuditError> {
            self.0
                .lock()
                .expect("log")
                .push(activation.version_label.as_str().to_owned());
            Ok(())
        }
    }

    fn run(store: &FakeStore) -> (Result<Activation, ActivationError>, Vec<String>) {
        let audit = FakeAudit(Mutex::new(Vec::new()));
        let result = block_on(activate_version(
            store,
            &audit,
            &SourceId::parse("wiktionary-en-wiktextract").expect("source id"),
            &VersionLabel::parse("fixture-v2").expect("label"),
        ));
        (result, audit.0.into_inner().expect("log"))
    }

    #[test]
    fn activates_with_five_day_retention_and_audits() {
        let store = FakeStore(Ok(()), Mutex::new(Vec::new()));
        let (result, audited) = run(&store);
        assert_eq!(
            result.expect("activated").version_label.as_str(),
            "fixture-v2"
        );
        assert_eq!(audited, ["fixture-v2"]);
        assert_eq!(
            *store.1.lock().expect("log"),
            [PREVIOUS_VERSION_RETENTION_DAYS]
        );
        assert_eq!(PREVIOUS_VERSION_RETENTION_DAYS, 5);
    }

    #[test]
    fn store_failure_writes_no_audit_record() {
        let store = FakeStore(
            Err(ActivationStoreError::NotImported),
            Mutex::new(Vec::new()),
        );
        let (result, audited) = run(&store);
        assert_eq!(
            result,
            Err(ActivationError::Store(ActivationStoreError::NotImported))
        );
        assert!(audited.is_empty());
    }
}
