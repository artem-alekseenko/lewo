//! Inbound adapter boundary for `onboarding`.
//!
//! Construction and inbound-adapter boundaries. Domain rules remain in `domain`.

pub mod cleanup;
pub mod deletion;
pub mod event_ingestion;
pub mod experiment_analysis;
pub mod export;
pub mod issued_document;
pub mod onboarding_runtime;
pub mod timing_anchor;
