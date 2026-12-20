//! `VocabularyOperation`: idempotent client mutations kept for 7 days (FR-006, CL-002).

use shared_kernel::{ProductUserId, ServerInstant};

uuid_id!(
    /// Client-generated operation identifier (FR-006).
    OperationId
);

/// How long an operation result is replayed: 7 days in microseconds (CL-002).
pub const OPERATION_RETENTION_MICROS: i64 = 7 * 24 * 60 * 60 * 1_000_000;

/// Mutation kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OperationKind {
    /// Save a new unit.
    Save,
    /// Confirm a `Sense` for a missing language.
    Confirm,
    /// Delete a unit.
    Delete,
}

/// SHA-256 digest of the canonical request payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PayloadDigest(pub [u8; 32]);

/// What a retried operation identifier means (FR-006).
#[derive(Debug, PartialEq, Eq)]
pub enum Retry<'a, R> {
    /// Same kind and payload within the retention: return the original result.
    Replay(&'a R),
    /// Same identifier with a different kind or payload: `operation_conflict`.
    Conflict,
    /// The record has expired and no longer binds the identifier.
    Expired,
}

/// A recorded mutation with its original result `R`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VocabularyOperation<R> {
    owner: ProductUserId,
    id: OperationId,
    kind: OperationKind,
    payload_digest: PayloadDigest,
    result: R,
    created_at: ServerInstant,
    expires_at: ServerInstant,
}

impl<R> VocabularyOperation<R> {
    /// Records an operation at server commit time `now`; it expires 7 days later.
    pub fn record(
        owner: ProductUserId,
        id: OperationId,
        kind: OperationKind,
        payload_digest: PayloadDigest,
        result: R,
        now: ServerInstant,
    ) -> Self {
        let expires_at = ServerInstant::from_unix_micros(
            now.as_unix_micros()
                .saturating_add(OPERATION_RETENTION_MICROS),
        );
        Self {
            owner,
            id,
            kind,
            payload_digest,
            result,
            created_at: now,
            expires_at,
        }
    }

    /// Classifies a retry of this identifier at server time `now` (FR-006).
    pub fn retry(
        &self,
        kind: OperationKind,
        payload_digest: &PayloadDigest,
        now: ServerInstant,
    ) -> Retry<'_, R> {
        if now >= self.expires_at {
            Retry::Expired
        } else if kind == self.kind && *payload_digest == self.payload_digest {
            Retry::Replay(&self.result)
        } else {
            Retry::Conflict
        }
    }

    /// Owner.
    pub const fn owner(&self) -> ProductUserId {
        self.owner
    }

    /// Client operation identifier.
    pub const fn id(&self) -> OperationId {
        self.id
    }

    /// Mutation kind.
    pub const fn kind(&self) -> OperationKind {
        self.kind
    }

    /// Payload digest.
    pub const fn payload_digest(&self) -> &PayloadDigest {
        &self.payload_digest
    }

    /// Original result.
    pub const fn result(&self) -> &R {
        &self.result
    }

    /// Server commit time.
    pub const fn created_at(&self) -> ServerInstant {
        self.created_at
    }

    /// End of the replay window (`created_at` + 7 days).
    pub const fn expires_at(&self) -> ServerInstant {
        self.expires_at
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn op() -> VocabularyOperation<u32> {
        VocabularyOperation::record(
            ProductUserId::from_bytes([1; 16]),
            OperationId::from_bytes([2; 16]),
            OperationKind::Save,
            PayloadDigest([3; 32]),
            42,
            ServerInstant::from_unix_micros(0),
        )
    }

    #[test]
    fn retry_replays_conflicts_and_expires() {
        let op = op();
        let digest = PayloadDigest([3; 32]);
        let inside = ServerInstant::from_unix_micros(OPERATION_RETENTION_MICROS - 1);
        assert_eq!(
            op.expires_at(),
            ServerInstant::from_unix_micros(OPERATION_RETENTION_MICROS)
        );
        assert_eq!(
            op.retry(OperationKind::Save, &digest, inside),
            Retry::Replay(&42)
        );
        assert_eq!(
            op.retry(OperationKind::Save, &PayloadDigest([4; 32]), inside),
            Retry::Conflict
        );
        assert_eq!(
            op.retry(OperationKind::Delete, &digest, inside),
            Retry::Conflict
        );
        assert_eq!(
            op.retry(OperationKind::Save, &digest, op.expires_at()),
            Retry::Expired
        );
    }
}
