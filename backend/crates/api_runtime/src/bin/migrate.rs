//! One-shot migration binary (Phase 7 / T052).
//!
//! Accepts the dedicated migration-owner URL through `LEWO_DATABASE_MIGRATION_URL`, invokes
//! only the reviewed migration library, and reports deterministic first-run versus no-op
//! rerun outcomes without exposing credentials. Does not load ordinary runtime settings
//! and does not start HTTP, workers, static assets, or full application composition.
//! Compose one-shot wiring remains T285.

use std::process::ExitCode;

use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};

#[tokio::main]
async fn main() -> ExitCode {
    let connection = match MigrationConnection::from_env() {
        Ok(connection) => connection,
        Err(err) => {
            eprintln!("migrate failed: {err}");
            return ExitCode::FAILURE;
        }
    };

    match run_reviewed_migrations(&connection).await {
        Ok(report) => {
            if report.newly_applied == 0 {
                println!(
                    "migrate ok: reviewed migrations verified ({} reviewed)",
                    report.reviewed_count
                );
            } else {
                println!(
                    "migrate ok: newly applied {} of {} reviewed migrations",
                    report.newly_applied, report.reviewed_count
                );
            }
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("migrate failed: {err}");
            ExitCode::FAILURE
        }
    }
}
