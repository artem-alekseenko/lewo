//! One-shot operator knowledge snapshot importer (feature ADR 0001).
//!
//! `knowledge_import import --file <path> --sha256 <digest> --version-label <label>`
//! `knowledge_import activate --version-label <label>`
//!
//! Loads only `LEWO_DATABASE_KNOWLEDGE_IMPORT_URL` and starts no HTTP server, workers,
//! Firebase integration, static assets, migrations, or generic application composition.
//! Any failure exits non-zero.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::ExitCode;

use api_runtime::composition::knowledge_import::{
    KnowledgeImportConnection, SnapshotImportRequest, run_snapshot_import, run_version_activation,
};
use knowledge::application::activate_version::Activation;
use knowledge::application::import_snapshot::{ImportReport, VersionLabel};

const USAGE: &str = "usage: knowledge_import import --file <path> --sha256 <digest> \
--version-label <label>\n       knowledge_import activate --version-label <label>";

enum Command {
    Import(SnapshotImportRequest),
    Activate(VersionLabel),
}

#[tokio::main]
async fn main() -> ExitCode {
    let command = match parse_args(std::env::args().skip(1)) {
        Ok(command) => command,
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
    let result = match command {
        Command::Import(request) => run_snapshot_import(&connection, request)
            .await
            .map(|report| print_report(&report)),
        Command::Activate(label) => run_version_activation(&connection, &label)
            .await
            .map(|activation| print_activation(&activation)),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("knowledge import failed: {error}");
            ExitCode::FAILURE
        }
    }
}

fn parse_args(mut args: impl Iterator<Item = String>) -> Result<Command, String> {
    let subcommand = args.next().ok_or("missing subcommand")?;
    let allowed: &[&str] = match subcommand.as_str() {
        "import" => &["--file", "--sha256", "--version-label"],
        "activate" => &["--version-label"],
        other => return Err(format!("unknown subcommand `{other}`")),
    };
    let mut values = BTreeMap::new();
    while let Some(flag) = args.next() {
        if !allowed.contains(&flag.as_str()) {
            return Err(format!("unknown argument `{flag}`"));
        }
        let value = args.next().ok_or_else(|| format!("{flag} needs a value"))?;
        if values.insert(flag.clone(), value).is_some() {
            return Err(format!("{flag} given twice"));
        }
    }
    let mut take = |flag: &str| values.remove(flag).ok_or(format!("missing {flag}"));
    if subcommand == "activate" {
        let label = take("--version-label")?;
        return VersionLabel::parse(&label)
            .map(Command::Activate)
            .map_err(|error| error.to_string());
    }
    let file = take("--file")?;
    let sha256 = take("--sha256")?;
    let label = take("--version-label")?;
    SnapshotImportRequest::parse(PathBuf::from(file), &sha256, &label)
        .map(Command::Import)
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
    for (name, count) in &report.derived {
        println!("  derived {name}: {count}");
    }
}

fn print_activation(activation: &Activation) {
    println!("activated {}", activation.version_label.as_str());
    if let Some(previous) = &activation.superseded {
        println!(
            "  superseded {} (L0 rows deleted after unix micros {})",
            previous.version_label.as_str(),
            previous.delete_after.as_unix_micros()
        );
    }
}
