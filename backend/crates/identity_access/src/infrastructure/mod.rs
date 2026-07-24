//! Infrastructure adapters for `identity_access`.
//!
//! SQLx and cryptographic types remain in this layer and never enter domain rules.

pub(crate) mod crypto;
pub(crate) mod firebase;
pub(crate) mod repositories;
