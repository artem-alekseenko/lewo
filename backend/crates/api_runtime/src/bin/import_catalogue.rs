//! One-shot reviewed language-catalogue importer.
//!
//! Loads only `LEWO_DATABASE_CATALOGUE_PUBLISH_URL`, uses the compile-time embedded
//! reviewed catalogue through the module-owned runtime, and starts no HTTP server,
//! workers, Firebase integration, static assets, migrations, or generic application
//! composition.

use std::process::ExitCode;

use api_runtime::composition::catalogue_import::{
    CataloguePublisherConnection, run_approved_catalogue_import,
};
use language_profile::application::import_catalogue::ImportCatalogueResult;

#[tokio::main]
async fn main() -> ExitCode {
    let connection = match CataloguePublisherConnection::from_env() {
        Ok(connection) => connection,
        Err(error) => {
            eprintln!("catalogue import failed: {error}");
            return ExitCode::FAILURE;
        }
    };

    match run_approved_catalogue_import(&connection).await {
        Ok(ImportCatalogueResult::Published { catalogue_version }) => {
            println!(
                "catalogue import ok: published version {}",
                catalogue_version.get()
            );
            ExitCode::SUCCESS
        }
        Ok(ImportCatalogueResult::AlreadyCurrent { catalogue_version }) => {
            println!(
                "catalogue import ok: version {} already current",
                catalogue_version.get()
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("catalogue import failed: {error}");
            ExitCode::FAILURE
        }
    }
}
