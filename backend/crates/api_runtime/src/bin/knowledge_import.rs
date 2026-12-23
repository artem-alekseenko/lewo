//! One-shot operator knowledge snapshot importer (feature ADR 0001).
//!
//! `knowledge_import import --file <path> --sha256 <digest> --version-label <label>`
//! `knowledge_import activate --version-label <label>`
//! `knowledge_import frequency --source <wordfreq-en|wordnet-3> --file <path> --sha256 <digest>
//! --version-label <label>`
//! `knowledge_import rank`
//! `knowledge_import queue --limit <n>`
//! `knowledge_import coverage --top <n>[,<n>...]`
//!
//! Loads only `LEWO_DATABASE_KNOWLEDGE_IMPORT_URL` and starts no HTTP server, workers,
//! Firebase integration, static assets, migrations, or generic application composition.
//! Any failure exits non-zero; `queue` and `coverage` without a current build and `rank`
//! without a loaded source exit 2 with the reason (feature 020 contracts/README.md).

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::ExitCode;

use api_runtime::composition::knowledge_import::{
    FrequencyImportRequest, KnowledgeImportConnection, SnapshotImportRequest, coverage_text,
    parse_tops, queue_line, run_coverage_read, run_frequency_import, run_queue_build,
    run_queue_read, run_snapshot_import, run_version_activation,
};
use knowledge::application::activate_version::Activation;
use knowledge::application::build_queue::QueueBuild;
use knowledge::application::import_frequency::{FrequencyImport, FrequencyOutcome};
use knowledge::application::import_snapshot::{ImportReport, VersionLabel};

const USAGE: &str = "usage: knowledge_import import --file <path> --sha256 <digest> \
--version-label <label>\n       knowledge_import activate --version-label <label>\n       \
knowledge_import frequency --source <wordfreq-en|wordnet-3> --file <path> --sha256 <digest> \
--version-label <label>\n       knowledge_import rank\n       knowledge_import queue --limit <n>\n       \
knowledge_import coverage --top <n>[,<n>...]";

enum Command {
    Import(SnapshotImportRequest),
    Activate(VersionLabel),
    Frequency(FrequencyImportRequest),
    Rank,
    Queue(u32),
    Coverage(Vec<u32>),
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
        Command::Frequency(request) => run_frequency_import(&connection, request)
            .await
            .map(|report| print_frequency(&report)),
        Command::Rank => run_queue_build(&connection)
            .await
            .map(|build| print_build(&build)),
        Command::Queue(limit) => run_queue_read(&connection, limit).await.map(|entries| {
            entries
                .iter()
                .for_each(|entry| println!("{}", queue_line(entry)))
        }),
        Command::Coverage(tops) => run_coverage_read(&connection, &tops).await.map(|reports| {
            let texts: Vec<String> = reports.iter().map(coverage_text).collect();
            println!("{}", texts.join("\n\n"));
        }),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("knowledge import failed: {error}");
            ExitCode::from(error.exit_code())
        }
    }
}

fn parse_args(mut args: impl Iterator<Item = String>) -> Result<Command, String> {
    let subcommand = args.next().ok_or("missing subcommand")?;
    let allowed: &[&str] = match subcommand.as_str() {
        "import" => &["--file", "--sha256", "--version-label"],
        "activate" => &["--version-label"],
        "frequency" => &["--source", "--file", "--sha256", "--version-label"],
        "rank" => &[],
        "queue" => &["--limit"],
        "coverage" => &["--top"],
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
    match subcommand.as_str() {
        "activate" => {
            let label = take("--version-label")?;
            return VersionLabel::parse(&label)
                .map(Command::Activate)
                .map_err(|error| error.to_string());
        }
        "frequency" => {
            let source = take("--source")?;
            let file = take("--file")?;
            let sha256 = take("--sha256")?;
            let label = take("--version-label")?;
            return FrequencyImportRequest::parse(&source, PathBuf::from(file), &sha256, &label)
                .map(Command::Frequency)
                .map_err(|error| error.to_string());
        }
        "rank" => return Ok(Command::Rank),
        "queue" => {
            let limit = take("--limit")?;
            return limit
                .parse()
                .map(Command::Queue)
                .map_err(|_| format!("--limit must be a whole number, got `{limit}`"));
        }
        "coverage" => return parse_tops(&take("--top")?).map(Command::Coverage),
        _ => {}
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

fn print_frequency(report: &FrequencyImport) {
    let source = report.source.as_str();
    match report.outcome {
        FrequencyOutcome::Unchanged => println!("unchanged {source}"),
        FrequencyOutcome::Loaded(stored) => println!(
            "loaded {source} {} ({} records, {} skipped, {} rows, {} builds deleted, sha256 {})",
            report.version_label.as_str(),
            report.records,
            report.skipped,
            stored.rows,
            stored.builds_deleted,
            report.file_digest.to_hex()
        ),
    }
}

fn print_build(build: &QueueBuild) {
    println!(
        "ranked {} positioned units, {} folded, {} builds of other versions deleted in {} ms",
        build.positioned,
        build.folded,
        build.builds_deleted,
        build.duration.as_millis()
    );
}
