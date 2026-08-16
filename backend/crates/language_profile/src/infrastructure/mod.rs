//! Infrastructure adapters for `language_profile`.
//!
//! Must not define domain rules; those belong in `domain`.

#[expect(
    dead_code,
    reason = "registered before the profile application services consume this adapter"
)]
pub(crate) mod crypto;
#[expect(
    dead_code,
    reason = "registered before the profile application services consume these adapters"
)]
pub(crate) mod repositories;
