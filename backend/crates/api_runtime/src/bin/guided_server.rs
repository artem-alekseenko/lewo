//! Guided HTTP process entrypoint (T142).
//!
//! Runs `composition/guided_application.rs`. Exact local command:
//! `cargo run -p api_runtime --bin guided_server`.
//!
//! Does not start experiment delivery, event ingestion, workers, retention, or
//! full observability. Default `api_runtime` / `main.rs` remains the later
//! full-composition process (T278).

use std::process::ExitCode;

use api_runtime::composition::guided_application;

#[tokio::main]
async fn main() -> ExitCode {
    match guided_application::run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("guided_server failed: {error}");
            ExitCode::FAILURE
        }
    }
}
