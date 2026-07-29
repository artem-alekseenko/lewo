//! Mapping-conflict security alert emitter (FR-AUTH-008, FR-OBS-004).
//!
//! Operations must alert on every identity-mapping conflict. This emitter is the single
//! component that owns conflict emission: it writes exactly one high-priority audit record
//! per conflicting resolution attempt through the shared [`IdentityAuditPolicy`], reusing
//! its redaction and categorisation rules. It accepts only a bounded [`MappingConflict`]
//! classification and the request correlation identifier, never raw competing mappings, so
//! the emitted evidence lets operators correlate the conflict with the protected request
//! without being able to reconstruct the conflicting identities. This is an audit-port
//! record, not a separate external alerting subsystem.

use super::audit_policy::IdentityAuditPolicy;
use super::ports::identity_audit::{IdentityAuditCorrelationId, IdentityAuditError};
use crate::application::ports::identity_audit::AppendIdentityAuditRecord;
use crate::domain::mapping_conflict::{MappingConflict, MappingConflictKind};

/// Emits the mandatory security alert for a detected identity-mapping conflict.
#[derive(Clone)]
pub struct MappingConflictAlert {
    audit_policy: IdentityAuditPolicy,
}

impl MappingConflictAlert {
    #[must_use]
    pub fn new(audit_policy: IdentityAuditPolicy) -> Self {
        Self { audit_policy }
    }

    /// Build one conflict alert record without persisting it.
    ///
    /// Transactional resolution flows collect the record and commit it through the
    /// unit-of-work port in the same database transaction.
    pub fn build_record(
        &self,
        kind: MappingConflictKind,
        correlation_id: Option<IdentityAuditCorrelationId>,
    ) -> Result<AppendIdentityAuditRecord, IdentityAuditError> {
        self.audit_policy
            .build_mapping_conflict_record(MappingConflict::new(kind), correlation_id)
    }

    /// Emit one conflict alert. Deterministic: one attempt writes exactly one record.
    pub async fn emit(
        &self,
        conflict: MappingConflict,
        correlation_id: Option<IdentityAuditCorrelationId>,
    ) -> Result<(), IdentityAuditError> {
        let record = self.build_record(conflict.kind(), correlation_id)?;
        self.audit_policy.append_record(record).await
    }
}
