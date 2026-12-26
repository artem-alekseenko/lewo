//! Integration-test package root.
//!
//! Suites live under `tests/`. This crate intentionally contains no product behavior.
//!
//! ## Firebase web SDK regression (not invoked from Rust)
//!
//! ```bash
//! cd web
//! npm ci
//! npm test -- --run tests/contract/firebase_token_probe.test.ts
//! ```

pub mod dictionary_source;
pub mod identity_phase11;
