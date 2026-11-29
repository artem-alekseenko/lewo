//! SQLx repositories owned exclusively by the `identity_access` schema.

use rand::TryRng;
use rand::rngs::SysRng;

pub mod deletion_repository;
pub mod export_repository;
pub mod identity_audit_repository;
pub mod identity_resolution_unit_of_work;
pub mod mapping_repository;
pub mod policy_provisioning_transaction;
pub mod policy_repository;
pub mod retention_repository;
pub mod tombstone_repository;

pub use deletion_repository::SqlxIdentityDeletionRepository;
pub use export_repository::SqlxIdentityExportRepository;
pub use identity_audit_repository::SqlxIdentityAuditRepository;
#[cfg(feature = "phase10-test-support")]
pub use identity_resolution_unit_of_work::IdentityResolutionTestHooks;
pub use identity_resolution_unit_of_work::SqlxIdentityResolutionUnitOfWork;
#[cfg(feature = "phase10-test-support")]
pub use mapping_repository::SqlxMappingRepository;
#[cfg(feature = "phase10-test-support")]
pub use policy_provisioning_transaction::PolicyProvisioningTestHooks;
pub use policy_provisioning_transaction::SqlxPolicyProvisioningTransaction;
#[cfg(feature = "phase10-test-support")]
pub use policy_repository::SqlxPolicyRepository;
pub use retention_repository::SqlxIdentityRetentionRepository;
pub use tombstone_repository::SqlxTombstoneRepository;

fn generate_uuid_v4() -> [u8; 16] {
    let mut bytes = [0_u8; 16];
    SysRng
        .try_fill_bytes(&mut bytes)
        .expect("OS randomness unavailable");
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    bytes
}

fn uuid_text(bytes: &[u8; 16]) -> String {
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-\
         {:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0],
        bytes[1],
        bytes[2],
        bytes[3],
        bytes[4],
        bytes[5],
        bytes[6],
        bytes[7],
        bytes[8],
        bytes[9],
        bytes[10],
        bytes[11],
        bytes[12],
        bytes[13],
        bytes[14],
        bytes[15],
    )
}

fn parse_uuid_text(value: &str) -> Option<[u8; 16]> {
    if value.len() != 36
        || value.as_bytes().get(8) != Some(&b'-')
        || value.as_bytes().get(13) != Some(&b'-')
        || value.as_bytes().get(18) != Some(&b'-')
        || value.as_bytes().get(23) != Some(&b'-')
    {
        return None;
    }
    let compact: String = value
        .chars()
        .filter(|character| *character != '-')
        .collect();
    let mut bytes = [0_u8; 16];
    hex::decode_to_slice(compact, &mut bytes).ok()?;
    Some(bytes)
}
