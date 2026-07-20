//! Minimal process entrypoint for Phase 1.
//!
//! This binary only starts a process and exits. It does not load configuration,
//! construct routes, start workers, serve Vue assets, emit telemetry, or perform
//! graceful drain.

fn main() {
    // Intentionally empty: later phases replace this with composition wiring.
}
