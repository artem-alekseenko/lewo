//! Infrastructure adapters for `onboarding`.
//!
//! Persistence adapters live under `repositories`. Purpose-separated crypto
//! lives under `crypto`. Must not define domain rules; those belong in `domain`.

#[expect(
    dead_code,
    reason = "registered before composition and event ingestion consume this adapter"
)]
pub(crate) mod crypto;
pub(crate) mod repositories;
