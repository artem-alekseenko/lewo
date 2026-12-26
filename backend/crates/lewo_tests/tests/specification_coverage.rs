//! Feature 031 T001 (FR-003): the coverage tables of
//! `specs/031-current-state-baseline/coverage` follow data-model.md Coverage table.
//!
//! Each `coverage/<number>.md` holds one Markdown table with the columns `Old`,
//! `State`, `New` and `Evidence`. The check fails for a repeated row, an unknown
//! state, an absent evidence path, a new identifier absent from
//! `docs/specification`, and, for the numbers listed in `coverage/complete.txt`, an
//! FR, DM or FM identifier of the old `spec.md` or `design.md` without a row.
//!
//! The first test reads the repository. The others prove each failure on made-up
//! tables.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result, ensure};

const COVERAGE_DIR: &str = "specs/031-current-state-baseline/coverage";
const SPECIFICATION_DIR: &str = "docs/specification";
const STATES: [&str; 3] = ["kept", "replaced", "not valid"];
const MODULES: [&str; 9] = [
    "IDA", "POL", "LPR", "ONB", "KNO", "LRN", "WEB", "OPS", "DEV",
];
const OLD_KINDS: [&str; 3] = ["FR", "DM", "FM"];

/// Everything the check reads, so that made-up tables need no files.
struct Inputs<'a> {
    /// `(number, content)` of each `coverage/<number>.md`.
    tables: Vec<(String, String)>,
    /// Content of `coverage/complete.txt`.
    complete: String,
    /// Concatenated content of `docs/specification/*.md`.
    specification: String,
    /// Number to concatenated old `spec.md` and `design.md`; absent when no
    /// directory `specs/<number>-*` exists.
    old_specifications: BTreeMap<String, String>,
    /// Whether a repository-relative evidence path exists.
    path_exists: &'a dyn Fn(&str) -> bool,
}

/// Words of `text` made of ASCII letters, digits and inner hyphens.
fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        .map(|word| word.trim_matches('-'))
        .filter(|word| !word.is_empty())
}

/// `FR-001`, `FM-AUTH-002` or `DM-003`: a kind, upper-case parts, a numeric end.
fn is_old_identifier(word: &str) -> bool {
    let parts: Vec<&str> = word.split('-').collect();
    parts.len() >= 2
        && OLD_KINDS.contains(&parts[0])
        && parts[1..].iter().all(|part| {
            !part.is_empty()
                && part
                    .chars()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        })
        && parts[parts.len() - 1].chars().all(|c| c.is_ascii_digit())
}

/// `<MODULE>-<number>` of data-model.md Current specification.
fn is_new_identifier(word: &str) -> bool {
    word.split_once('-').is_some_and(|(module, number)| {
        MODULES.contains(&module)
            && !number.is_empty()
            && number.chars().all(|c| c.is_ascii_digit())
    })
}

fn cells(line: &str) -> Vec<String> {
    let inner = line.trim().trim_start_matches('|').trim_end_matches('|');
    inner
        .split('|')
        .map(|cell| cell.trim().trim_matches('`').trim().to_owned())
        .collect()
}

fn is_separator(line: &str) -> bool {
    line.chars().all(|c| matches!(c, '|' | '-' | ':' | ' '))
}

struct Row {
    old: String,
    state: String,
    new: String,
    evidence: String,
}

/// Rows of the one table of a coverage file, or the problems that prevent reading it.
fn parse_table(number: &str, content: &str, errors: &mut Vec<String>) -> Vec<Row> {
    let mut lines = content
        .lines()
        .filter(|line| line.trim_start().starts_with('|'))
        .filter(|line| !is_separator(line.trim()));
    let Some(header) = lines.next() else {
        errors.push(format!("{number}.md: no table"));
        return Vec::new();
    };
    let header = cells(header);
    let column = |name: &str| header.iter().position(|cell| cell == name);
    let (Some(old), Some(state), Some(new), Some(evidence)) = (
        column("Old"),
        column("State"),
        column("New"),
        column("Evidence"),
    ) else {
        errors.push(format!(
            "{number}.md: header {header:?} lacks Old, State, New or Evidence"
        ));
        return Vec::new();
    };
    let mut rows = Vec::new();
    for line in lines {
        let row = cells(line);
        if row.len() != header.len() {
            errors.push(format!("{number}.md: row {line:?} has {} cells", row.len()));
            continue;
        }
        rows.push(Row {
            old: row[old].clone(),
            state: row[state].clone(),
            new: row[new].clone(),
            evidence: row[evidence].clone(),
        });
    }
    rows
}

fn check_row(
    number: &str,
    row: &Row,
    inputs: &Inputs<'_>,
    specified: &BTreeSet<&str>,
) -> Vec<String> {
    let at = format!("{number}.md {}", row.old);
    if !STATES.contains(&row.state.as_str()) {
        return vec![format!("{at}: unknown state {:?}", row.state)];
    }
    if row.state == "not valid" {
        return if row.new.is_empty() {
            vec![format!("{at}: not valid without a reason")]
        } else {
            Vec::new()
        };
    }
    let mut errors = Vec::new();
    for new in row.new.split(',').map(str::trim) {
        if !is_new_identifier(new) {
            errors.push(format!(
                "{at}: new identifier {new:?} is not <MODULE>-<number>"
            ));
        } else if !specified.contains(new) {
            errors.push(format!(
                "{at}: new identifier {new} is absent from {SPECIFICATION_DIR}"
            ));
        }
    }
    let path = row.evidence.split("::").next().unwrap_or_default().trim();
    if path.is_empty() {
        errors.push(format!("{at}: no evidence"));
    } else if !(inputs.path_exists)(path) {
        errors.push(format!("{at}: evidence path {path} does not exist"));
    }
    errors
}

/// All problems of the coverage tables; empty when they are valid.
fn check(inputs: &Inputs<'_>) -> Vec<String> {
    let mut errors = Vec::new();
    let specified: BTreeSet<&str> = words(&inputs.specification).collect();
    let mut covered: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    for (number, content) in &inputs.tables {
        let olds = covered.entry(number.as_str()).or_default();
        for row in parse_table(number, content, &mut errors) {
            if row.old.is_empty() {
                errors.push(format!("{number}.md: row without an old identifier"));
                continue;
            }
            if !olds.insert(row.old.clone()) {
                errors.push(format!("{number}.md {}: repeated row", row.old));
            }
            errors.extend(check_row(number, &row, inputs, &specified));
        }
    }
    for number in inputs
        .complete
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
    {
        if number.len() != 3 || !number.chars().all(|c| c.is_ascii_digit()) {
            errors.push(format!(
                "complete.txt: {number:?} is not a three-digit number"
            ));
            continue;
        }
        let Some(old_text) = inputs.old_specifications.get(number) else {
            errors.push(format!("complete.txt: no old specification {number}"));
            continue;
        };
        let Some(olds) = covered.get(number) else {
            errors.push(format!("complete.txt: no table {number}.md"));
            continue;
        };
        let required: BTreeSet<&str> = words(old_text).filter(|w| is_old_identifier(w)).collect();
        for missing in required.into_iter().filter(|id| !olds.contains(*id)) {
            errors.push(format!(
                "{number}.md: {missing} of the old specification has no row"
            ));
        }
    }
    errors
}

fn repository_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn read_markdown(dir: &Path) -> Result<String> {
    let mut paths = Vec::new();
    for entry in fs::read_dir(dir).with_context(|| format!("read {}", dir.display()))? {
        let path = entry?.path();
        if path.extension().is_some_and(|ext| ext == "md") {
            paths.push(path);
        }
    }
    paths.sort();
    let mut text = String::new();
    for path in paths {
        text.push_str(
            &fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?,
        );
        text.push('\n');
    }
    Ok(text)
}

fn repository_inputs<'a>(root: &Path, path_exists: &'a dyn Fn(&str) -> bool) -> Result<Inputs<'a>> {
    let coverage = root.join(COVERAGE_DIR);
    let mut tables = Vec::new();
    for entry in fs::read_dir(&coverage).with_context(|| format!("read {}", coverage.display()))? {
        let path = entry?.path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if let Some(number) = name.strip_suffix(".md")
            && number.len() == 3
            && number.chars().all(|c| c.is_ascii_digit())
        {
            tables.push((number.to_owned(), fs::read_to_string(&path)?));
        }
    }
    tables.sort();
    let complete =
        fs::read_to_string(coverage.join("complete.txt")).context("read complete.txt")?;
    let specification = read_markdown(&root.join(SPECIFICATION_DIR))?;
    let mut old_specifications = BTreeMap::new();
    for entry in fs::read_dir(root.join("specs")).context("read specs")? {
        let dir = entry?.path();
        let Some((number, _)) = dir
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.split_once('-'))
        else {
            continue;
        };
        let mut text = String::new();
        for file in ["spec.md", "design.md"] {
            if let Ok(content) = fs::read_to_string(dir.join(file)) {
                text.push_str(&content);
                text.push('\n');
            }
        }
        old_specifications.insert(number.to_owned(), text);
    }
    Ok(Inputs {
        tables,
        complete,
        specification,
        old_specifications,
        path_exists,
    })
}

/// A relative path inside the repository that exists.
fn exists_in(root: &Path, path: &str) -> bool {
    let relative = Path::new(path);
    relative
        .components()
        .all(|component| matches!(component, Component::Normal(_)))
        && root.join(relative).exists()
}

#[test]
fn repository_coverage_tables_are_valid() -> Result<()> {
    let root = repository_root();
    ensure!(
        root.join(SPECIFICATION_DIR).join("README.md").is_file(),
        "{SPECIFICATION_DIR}/README.md is missing"
    );
    let path_exists = |path: &str| exists_in(&root, path);
    let errors = check(&repository_inputs(&root, &path_exists)?);
    ensure!(
        errors.is_empty(),
        "coverage problems:\n{}",
        errors.join("\n")
    );
    Ok(())
}

// Made-up inputs below.

const HEADER: &str = "| Old | State | New | Evidence |\n|---|---|---|---|\n";
const SPECIFICATION: &str = "# Knowledge\n\n- **KNO-001**: A rule.\n- **KNO-002**: Another rule.\n";
const OLD_SPEC: &str =
    "- **FR-001**: Old rule.\n- **FM-AUTH-002**: Old failure, see FR-001.\n\n| DM-003 | x |\n";
const VALID_ROWS: &str = "\
| FR-001 | kept | KNO-001 | `backend/src/lib.rs::proves_rule` |
| FM-AUTH-002 | replaced | KNO-001, KNO-002 | backend/src/lib.rs |
| DM-003 | not valid | The table was removed by 030 | |
| S-01 | kept | KNO-002 | docs/x.md |
";

fn made_up(rows: &str, complete: &str) -> Vec<String> {
    let path_exists = |path: &str| matches!(path, "backend/src/lib.rs" | "docs/x.md");
    check(&Inputs {
        tables: vec![(
            "099".to_owned(),
            format!("# Coverage of 099\n\n{HEADER}{rows}"),
        )],
        complete: complete.to_owned(),
        specification: SPECIFICATION.to_owned(),
        old_specifications: BTreeMap::from([("099".to_owned(), OLD_SPEC.to_owned())]),
        path_exists: &path_exists,
    })
}

fn assert_single(errors: &[String], expected: &str) -> Result<()> {
    ensure!(
        errors.len() == 1 && errors[0].contains(expected),
        "expected one error with {expected:?}, got {errors:?}"
    );
    Ok(())
}

#[test]
fn made_up_valid_complete_table_passes() -> Result<()> {
    let errors = made_up(VALID_ROWS, "099\n");
    ensure!(errors.is_empty(), "unexpected errors {errors:?}");
    Ok(())
}

#[test]
fn made_up_repeated_row_fails() -> Result<()> {
    let rows = format!("{VALID_ROWS}| FR-001 | not valid | Duplicate | |\n");
    assert_single(&made_up(&rows, ""), "FR-001: repeated row")
}

#[test]
fn made_up_unknown_state_fails() -> Result<()> {
    let rows = VALID_ROWS.replace("| DM-003 | not valid |", "| DM-003 | dropped |");
    assert_single(&made_up(&rows, ""), "DM-003: unknown state \"dropped\"")
}

#[test]
fn made_up_absent_evidence_path_fails() -> Result<()> {
    let rows = VALID_ROWS.replace("docs/x.md", "docs/missing.md");
    assert_single(
        &made_up(&rows, ""),
        "S-01: evidence path docs/missing.md does not exist",
    )?;
    let rows = VALID_ROWS.replace("| docs/x.md |", "| |");
    assert_single(&made_up(&rows, ""), "S-01: no evidence")
}

#[test]
fn made_up_new_identifier_absent_from_specification_fails() -> Result<()> {
    let rows = VALID_ROWS.replace("KNO-001, KNO-002", "KNO-001, KNO-003");
    assert_single(
        &made_up(&rows, ""),
        "FM-AUTH-002: new identifier KNO-003 is absent from docs/specification",
    )?;
    let rows = VALID_ROWS.replace("| S-01 | kept | KNO-002 |", "| S-01 | kept | FR-001 |");
    assert_single(
        &made_up(&rows, ""),
        "S-01: new identifier \"FR-001\" is not <MODULE>-<number>",
    )
}

#[test]
fn made_up_old_identifier_without_row_fails_only_when_complete() -> Result<()> {
    let rows: String = VALID_ROWS
        .lines()
        .filter(|line| !line.contains("FM-AUTH-002"))
        .map(|line| format!("{line}\n"))
        .collect();
    let open = made_up(&rows, "");
    ensure!(
        open.is_empty(),
        "a number outside complete.txt may be open: {open:?}"
    );
    assert_single(
        &made_up(&rows, "099\n"),
        "099.md: FM-AUTH-002 of the old specification has no row",
    )
}

#[test]
fn made_up_complete_number_without_table_or_specification_fails() -> Result<()> {
    assert_single(
        &made_up(VALID_ROWS, "098\n"),
        "complete.txt: no old specification 098",
    )?;
    let path_exists = |_: &str| true;
    let errors = check(&Inputs {
        tables: Vec::new(),
        complete: "099\n".to_owned(),
        specification: String::new(),
        old_specifications: BTreeMap::from([("099".to_owned(), OLD_SPEC.to_owned())]),
        path_exists: &path_exists,
    });
    assert_single(&errors, "complete.txt: no table 099.md")
}

#[test]
fn identifiers_are_recognised() {
    assert!(is_old_identifier("FR-001"));
    assert!(is_old_identifier("FM-DEPENDENCY-001"));
    assert!(!is_old_identifier("FR-SEC"));
    assert!(!is_old_identifier("SC-001"));
    assert!(is_new_identifier("IDA-12"));
    assert!(!is_new_identifier("ABC-1"));
    assert!(!is_new_identifier("KNO-"));
}
