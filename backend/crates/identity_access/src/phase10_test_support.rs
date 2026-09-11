//! Narrow module-owned integration seam for Phase 10 acceptance tests.
//!
//! Production consumers and future runtime composition must use application
//! interfaces/factories rather than importing concrete persistence or crypto
//! types. This module exists only when the test-support feature is enabled.

#[cfg(feature = "phase10-test-support")]
pub use crate::application::ForcedAuditBuildFailure;
pub use crate::infrastructure::crypto::deleted_identity_digest::{
    ActiveDeletedIdentityKey, DELETED_IDENTITY_DIGEST_BYTES,
    DELETED_IDENTITY_DIGEST_ENCODING_VERSION, DeletedIdentityDigest,
    DeletedIdentityDigestCandidate, DeletedIdentityDigestError, DeletedIdentityKeyRing,
    DigestKeyId, DigestKeyMaterial, DigestKeyPurpose, RetainedDeletedIdentityKey,
    StoredDeletedIdentityDigest,
};
#[cfg(feature = "phase10-test-support")]
pub use crate::infrastructure::repositories::IdentityResolutionTestHooks;
#[cfg(feature = "phase10-test-support")]
pub use crate::infrastructure::repositories::PolicyProvisioningTestHooks;
pub use crate::infrastructure::repositories::{
    SqlxIdentityAuditRepository, SqlxIdentityDeletionRepository, SqlxIdentityExportRepository,
    SqlxIdentityResolutionUnitOfWork, SqlxIdentityRetentionRepository, SqlxMappingRepository,
    SqlxPolicyProvisioningTransaction, SqlxPolicyRepository, SqlxTombstoneRepository,
};

use crate::application::ports::{ExternalIdentity, VerifiedExternalPrincipal};
use shared_kernel::ServerInstant;

/// Construct a verified principal for isolated HTTP adapter tests.
///
/// This is not a production constructor and does not verify a bearer credential.
#[must_use]
pub fn synthetic_verified_principal(
    external_identity: ExternalIdentity,
    at: ServerInstant,
) -> VerifiedExternalPrincipal {
    VerifiedExternalPrincipal::from_verified(external_identity, at, at)
}
