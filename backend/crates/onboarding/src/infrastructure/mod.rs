//! Infrastructure adapters for `onboarding`.
//!
//! Persistence adapters live under `repositories`. Must not define domain rules;
//! those belong in `domain`.

#[expect(
    dead_code,
    reason = "registered before the onboarding application services consume these adapters"
)]
pub(crate) mod repositories;
