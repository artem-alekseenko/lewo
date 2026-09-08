//! Infrastructure adapters for `onboarding`.
//!
//! Persistence adapters live under `repositories`. Purpose-separated crypto
//! lives under `crypto`. Must not define domain rules; those belong in `domain`.

pub(crate) mod crypto;
pub(crate) mod repositories;

#[expect(
    unused_imports,
    reason = "registered before event-ingestion application services consume the event digest"
)]
pub(crate) use crypto::event_digest;
