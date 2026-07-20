//! Deterministic synthetic owners and account identities for tests.

use shared_kernel::ProductUserId;

/// Synthetic account bundle used by integration fixtures.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SyntheticAccount {
    pub owner: ProductUserId,
    pub issuer: String,
    pub subject: String,
}

/// Build a deterministic product owner from a small seed (0–255).
#[must_use]
pub fn synthetic_owner(seed: u8) -> ProductUserId {
    let mut bytes = [0_u8; 16];
    bytes[0] = 0x7e; // marker for synthetic test owners
    bytes[15] = seed;
    ProductUserId::from_bytes(bytes)
}

/// Build a deterministic synthetic account for the given seed.
#[must_use]
pub fn synthetic_account(seed: u8) -> SyntheticAccount {
    SyntheticAccount {
        owner: synthetic_owner(seed),
        issuer: format!("https://securetoken.google.com/lewo-test-{seed}"),
        subject: format!("synthetic-subject-{seed:03}"),
    }
}
