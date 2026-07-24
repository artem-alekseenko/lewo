//! Narrow module-owned integration seam for Phase 10 acceptance tests.
//!
//! Production consumers and future runtime composition must use application
//! interfaces/factories rather than importing concrete persistence or crypto
//! types. This module exists only when the test-support feature is enabled.

pub use crate::infrastructure::crypto::deleted_identity_digest::{
    ActiveDeletedIdentityKey, DELETED_IDENTITY_DIGEST_BYTES,
    DELETED_IDENTITY_DIGEST_ENCODING_VERSION, DeletedIdentityDigest,
    DeletedIdentityDigestCandidate, DeletedIdentityDigestError, DeletedIdentityKeyRing,
    DigestKeyId, DigestKeyMaterial, DigestKeyPurpose, RetainedDeletedIdentityKey,
    StoredDeletedIdentityDigest,
};
pub use crate::infrastructure::repositories::identity_audit_repository::SqlxIdentityAuditRepository;
pub use crate::infrastructure::repositories::mapping_repository::SqlxMappingRepository;
pub use crate::infrastructure::repositories::policy_repository::SqlxPolicyRepository;
pub use crate::infrastructure::repositories::tombstone_repository::SqlxTombstoneRepository;
