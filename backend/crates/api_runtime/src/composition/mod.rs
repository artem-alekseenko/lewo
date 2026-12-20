//! Process composition for the modular monolith.
//!
//! Wires public module-facing application and interface APIs.
//! Must not import another module's private `infrastructure` namespace.

pub mod application;
pub mod catalogue_import;
pub mod full_readiness;
pub mod guided_application;
pub mod knowledge_import;
pub mod lifecycle;
pub mod migrate;
pub mod resolve_onboarding_screen;
mod vocabulary;
