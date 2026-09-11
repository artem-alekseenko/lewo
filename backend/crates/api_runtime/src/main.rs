//! Production HTTP process entrypoint (T278).
//!
//! Runs only through `composition/application.rs` (ADR-0006, plan Delivery).
//! Does not assemble routes, bind a listener, start workers, serve Vue assets,
//! install telemetry, migrate, or drain independently. Guided composition remains
//! `cargo run -p api_runtime --bin guided_server`. Explicit migrations remain the
//! dedicated `migrate` binary.

use std::process::ExitCode;

use api_runtime::composition::application;

#[tokio::main]
async fn main() -> ExitCode {
    match application::run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("api_runtime failed: {error}");
            ExitCode::FAILURE
        }
    }
}
