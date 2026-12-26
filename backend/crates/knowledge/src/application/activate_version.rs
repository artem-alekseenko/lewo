//! Operator use case `activate_version` (FR-016, FR-025, data-model.md).
//!
//! One unit of work revalidates the knowledge base ([`revalidate`]), makes an
//! `imported` version `active` and the previously active version of the same source
//! `superseded`, with its L0 deletion deadline [`PREVIOUS_VERSION_RETENTION_DAYS`]
//! after activation. Lookups switch when it commits. An interrupted activation stores
//! nothing and is completed by running it again (FM-012). Times come from storage.
//! An audit record is written after the commit.

use std::fmt;

use async_trait::async_trait;
use shared_kernel::ServerInstant;

use crate::application::import_snapshot::{AuditError, VersionLabel};
use crate::application::revalidate::{RevalidationSession, revalidate};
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
    /// The current role lacks `MAINTAIN` on an L0 table, so it cannot analyse it
    /// (022 FR-003, migration 6010).
    MissingMaintain,
    Unavailable,
}

/// Opens the activation transaction of a version.
#[async_trait]
pub trait VersionActivationStore: Send + Sync {
    /// Locks the `imported` version `label`. Until the session ends, lookups keep
    /// reading the active version and wait before they store anything.
    async fn begin_activation(
        &self,
        source_id: &SourceId,
        label: &VersionLabel,
    ) -> Result<Box<dyn ActivationSession>, ActivationStoreError>;
}

/// One activation transaction. Dropping it without [`switch`](Self::switch) discards
/// every write.
#[async_trait]
pub trait ActivationSession: RevalidationSession {
    /// Activates the version, supersedes the active one, setting its `delete_after` to
    /// activation time plus `retention_days`, and commits.
    async fn switch(
        self: Box<Self>,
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
            Self::Store(ActivationStoreError::MissingMaintain) => write!(
                f,
                "role lacks MAINTAIN on the L0 sense or translation table; apply the current migrations"
            ),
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

/// Revalidates the knowledge base against the imported version `label` of `source_id`
/// and activates that version.
pub async fn activate_version(
    store: &dyn VersionActivationStore,
    audit: &dyn ActivationAuditLog,
    source_id: &SourceId,
    label: &VersionLabel,
) -> Result<Activation, ActivationError> {
    let mut session = store.begin_activation(source_id, label).await?;
    revalidate(session.as_mut()).await?;
    let activation = session.switch(PREVIOUS_VERSION_RETENTION_DAYS).await?;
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
    use std::collections::HashMap;
    use std::future::Future;
    use std::pin::pin;
    use std::sync::{Arc, Mutex};
    use std::task::{Context, Poll, Waker};

    use async_trait::async_trait;
    use shared_kernel::ServerInstant;

    use super::{
        Activation, ActivationAuditLog, ActivationError, ActivationSession, ActivationStoreError,
        PREVIOUS_VERSION_RETENTION_DAYS, VersionActivationStore, activate_version,
    };
    use crate::application::import_snapshot::{AuditError, VersionLabel};
    use crate::application::revalidate::{
        ConfirmedLexeme, RevalidationSession, SnapshotConcept, StoredLexeme,
    };
    use crate::domain::lexeme::LexemeId;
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

    /// Fails to open, or opens a session without stored records.
    #[derive(Default)]
    struct FakeStore {
        begin_error: Option<ActivationStoreError>,
        revalidation_error: Option<ActivationStoreError>,
        /// Retention days of every switch.
        switches: Arc<Mutex<Vec<u32>>>,
    }

    struct FakeSession {
        label: VersionLabel,
        revalidation_error: Option<ActivationStoreError>,
        switches: Arc<Mutex<Vec<u32>>>,
    }

    #[async_trait]
    impl VersionActivationStore for FakeStore {
        async fn begin_activation(
            &self,
            _: &SourceId,
            label: &VersionLabel,
        ) -> Result<Box<dyn ActivationSession>, ActivationStoreError> {
            if let Some(error) = self.begin_error {
                return Err(error);
            }
            Ok(Box::new(FakeSession {
                label: label.clone(),
                revalidation_error: self.revalidation_error,
                switches: Arc::clone(&self.switches),
            }))
        }
    }

    #[async_trait]
    impl RevalidationSession for FakeSession {
        async fn delete_unreferenced_withdrawn(&mut self) -> Result<(), ActivationStoreError> {
            Ok(())
        }

        async fn follow_edited_concepts(&mut self) -> Result<(), ActivationStoreError> {
            Ok(())
        }

        async fn lexemes_after(
            &mut self,
            _: LexemeId,
            _: u32,
        ) -> Result<Vec<StoredLexeme>, ActivationStoreError> {
            Ok(Vec::new())
        }

        async fn snapshot_concepts(
            &mut self,
            _: &[&str],
        ) -> Result<HashMap<String, SnapshotConcept>, ActivationStoreError> {
            Ok(HashMap::new())
        }

        async fn confirm(&mut self, _: &[ConfirmedLexeme]) -> Result<(), ActivationStoreError> {
            Ok(())
        }

        async fn store_search_keys(
            &mut self,
            _: &[(LexemeId, String)],
        ) -> Result<(), ActivationStoreError> {
            Ok(())
        }

        async fn remove_unconfirmed(&mut self) -> Result<(), ActivationStoreError> {
            self.revalidation_error.map_or(Ok(()), Err)
        }
    }

    #[async_trait]
    impl ActivationSession for FakeSession {
        async fn switch(
            self: Box<Self>,
            retention_days: u32,
        ) -> Result<Activation, ActivationStoreError> {
            self.switches.lock().expect("log").push(retention_days);
            Ok(Activation {
                source_version_id: SourceVersionId::from_bytes([1; 16]),
                version_label: self.label,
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
    fn activates_with_five_day_window_and_audits() {
        let store = FakeStore::default();
        let (result, audited) = run(&store);
        assert_eq!(
            result.expect("activated").version_label.as_str(),
            "fixture-v2"
        );
        assert_eq!(audited, ["fixture-v2"]);
        assert_eq!(
            *store.switches.lock().expect("log"),
            [PREVIOUS_VERSION_RETENTION_DAYS]
        );
        assert_eq!(PREVIOUS_VERSION_RETENTION_DAYS, 5);
    }

    #[test]
    fn store_failure_writes_no_audit_record() {
        let store = FakeStore {
            begin_error: Some(ActivationStoreError::NotImported),
            ..FakeStore::default()
        };
        let (result, audited) = run(&store);
        assert_eq!(
            result,
            Err(ActivationError::Store(ActivationStoreError::NotImported))
        );
        assert!(audited.is_empty());
    }

    #[test]
    fn failed_revalidation_does_not_switch_the_version() {
        let store = FakeStore {
            revalidation_error: Some(ActivationStoreError::Unavailable),
            ..FakeStore::default()
        };
        let (result, audited) = run(&store);
        assert_eq!(
            result,
            Err(ActivationError::Store(ActivationStoreError::Unavailable))
        );
        assert!(store.switches.lock().expect("log").is_empty());
        assert!(audited.is_empty());
    }
}
