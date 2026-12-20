//! One-shot operator knowledge snapshot importer (feature ADR 0001).
//!
//! `knowledge_import import --file <path> --sha256 <digest> --version-label <label>`
//!
//! Loads only `LEWO_DATABASE_KNOWLEDGE_IMPORT_URL` and starts no HTTP server, workers,
//! Firebase integration, static assets, migrations, or generic application composition.
//! Any failure exits non-zero.

use std::path::PathBuf;
use std::process::ExitCode;

use api_runtime::composition::knowledge_import::{
    KnowledgeImportConnection, SnapshotImportRequest, run_snapshot_import,
};
use knowledge::application::import_snapshot::ImportReport;

const USAGE: &str =
    "usage: knowledge_import import --file <path> --sha256 <digest> --version-label <label>";

#[tokio::main]
async fn main() -> ExitCode {
    let request = match parse_import_args(std::env::args().skip(1)) {
        Ok(request) => request,
        Err(message) => {
            eprintln!("knowledge import failed: {message}\n{USAGE}");
            return ExitCode::FAILURE;
        }
    };
    let connection = match KnowledgeImportConnection::from_env() {
        Ok(connection) => connection,
        Err(error) => {
            eprintln!("knowledge import failed: {error}");
            return ExitCode::FAILURE;
        }
    };
    match run_snapshot_import(&connection, request).await {
        Ok(report) => {
            print_report(&report);
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("knowledge import failed: {error}");
            ExitCode::FAILURE
        }
    }
}

fn parse_import_args(
    mut args: impl Iterator<Item = String>,
) -> Result<SnapshotImportRequest, String> {
    match args.next().as_deref() {
        Some("import") => {}
        Some(other) => return Err(format!("unknown subcommand `{other}`")),
        None => return Err("missing subcommand".to_owned()),
    }
    let (mut file, mut sha256, mut label) = (None, None, None);
    while let Some(flag) = args.next() {
        let slot = match flag.as_str() {
            "--file" => &mut file,
            "--sha256" => &mut sha256,
            "--version-label" => &mut label,
            other => return Err(format!("unknown argument `{other}`")),
        };
        if slot.is_some() {
            return Err(format!("{flag} given twice"));
        }
        *slot = Some(args.next().ok_or_else(|| format!("{flag} needs a value"))?);
    }
    let file = file.ok_or("missing --file")?;
    let sha256 = sha256.ok_or("missing --sha256")?;
    let label = label.ok_or("missing --version-label")?;
    SnapshotImportRequest::parse(PathBuf::from(file), &sha256, &label)
        .map_err(|error| error.to_string())
}

fn print_report(report: &ImportReport) {
    println!(
        "imported {} ({} lines, {} batches, sha256 {})",
        report.version_label.as_str(),
        report.lines,
        report.batches,
        report.file_digest.to_hex()
    );
    for (lang, counts) in &report.languages {
        println!(
            "  {lang}: {} entry senses, {} translations",
            counts.entry_senses, counts.translations
        );
    }
    for (name, count) in &report.dropped {
        println!("  dropped {name}: {count}");
    }
}
