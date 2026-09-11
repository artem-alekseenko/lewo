//! Inbound adapter boundary for `language_profile`.
//!
//! Future home for HTTP and other inbound adapters.
//! Must not define domain rules; those belong in `domain`.

pub mod catalogue_runtime;
pub mod catalogue_source;
pub mod cleanup;
pub mod deletion;
pub mod export;
pub mod profile_runtime;
