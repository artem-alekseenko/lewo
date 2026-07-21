//! One-shot migration binary (Phase 7 / T052).
//!
//! Loads only migration-owner configuration and applies compile-time embedded reviewed
//! migrations. Does not load ordinary server settings and does not start application
//! lifecycle. Does not look up a runtime source-tree migrations path.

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
