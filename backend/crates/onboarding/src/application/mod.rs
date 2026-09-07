//! Application layer for `onboarding`.
//!
//! Use cases coordinate domain rules through application-owned ports.
//! May depend on `domain`, `shared_kernel`, and ports declared in this crate.
//!
//! Must not depend on SQLx, PostgreSQL clients, Axum, Firebase SDK types,
//! OpenTelemetry SDK types, or this module's infrastructure adapters.

pub mod audit_policy;
pub mod ports;

pub use audit_policy::{
    OnboardingAssignedVariant, OnboardingAuditPolicy, OnboardingCompatibilityFailure,
    OnboardingDataActionOutcome, OnboardingEventResultKind, OnboardingExperimentStopReason,
    OnboardingGuidedFallbackReason, OnboardingTimingRejection,
};
