//! Source-policy helpers for `architecture_*` integration suites.
//!
//! Shared test-only source-policy engine used by
//! `lewo_tests/tests/architecture_module_boundaries.rs`,
//! `lewo_tests/tests/architecture_schema_sql_boundaries.rs`, and
//! `lewo_tests/tests/architecture_composition_boundaries.rs`.
//! Production crates must not depend on this module; it is not a production architecture
//! framework. Phase 5 enforces source dependency and SQL/schema-reference policies only;
//! it is not a complete Cargo dependency-graph verifier. The T146 SQLx row-type rule is
//! part of the same composition scanner, not a second policy engine.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

/// Stable, bounded policy violation for architecture reporting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchitectureViolation {
    pub rule: String,
    pub path: String,
    pub line: usize,
    pub token: String,
    pub owning_module: Option<String>,
}

impl ArchitectureViolation {
    #[must_use]
    pub fn format_report(&self) -> String {
        match &self.owning_module {
            Some(module) => format!(
                "rule={}; path={}; line={}; token={}; owning_module={}",
                self.rule, self.path, self.line, self.token, module
            ),
            None => format!(
                "rule={}; path={}; line={}; token={}",
                self.rule, self.path, self.line, self.token
            ),
        }
    }
}

const BUSINESS_CRATES: &[&str] = &[
    "identity_access",
    "language_profile",
    "onboarding",
    "account_policy",
    "knowledge",
    "learning",
];

/// Locate the repository root via deterministic ancestor search.
pub fn find_repo_root() -> Result<PathBuf> {
    let start = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut current = start.clone();
    loop {
        if current.join("backend/Cargo.toml").is_file()
            && current
                .join("specs/001-language-profile-onboarding")
                .is_dir()
        {
            return Ok(current);
        }
        if !current.pop() {
            bail!("repository root not found from {}", start.display());
        }
    }
}

/// Collect `.rs` files under `root` (relative to repo), sorted for stable output.
pub fn collect_rust_sources(repo_root: &Path, relative_root: &str) -> Result<Vec<PathBuf>> {
    let abs = repo_root.join(relative_root);
    if !abs.is_dir() {
        bail!("expected directory {}", relative_root);
    }
    let mut out = Vec::new();
    collect_rust_sources_rec(&abs, &mut out)?;
    out.sort();
    Ok(out)
}

/// Discover every application-layer Rust source under `backend/crates/*/src/application/`.
///
/// Enumeration is deterministic: crate directories and file paths are sorted. Hidden and
/// `target` directories are ignored. Crates without an application directory are skipped.
pub fn discover_application_sources(repo_root: &Path) -> Result<Vec<PathBuf>> {
    let crates_root = repo_root.join("backend/crates");
    if !crates_root.is_dir() {
        bail!("expected directory backend/crates");
    }
    let mut crate_dirs: Vec<_> = fs::read_dir(&crates_root)
        .with_context(|| format!("read {}", crates_root.display()))?
        .collect::<Result<Vec<_>, _>>()?;
    crate_dirs.sort_by_key(|e| e.file_name());

    let mut out = Vec::new();
    for entry in crate_dirs {
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !path.is_dir() || name == "target" || name.starts_with('.') {
            continue;
        }
        let application = path.join("src/application");
        if !application.is_dir() {
            continue;
        }
        collect_rust_sources_rec(&application, &mut out)?;
    }
    out.sort();
    Ok(out)
}

/// Extract `<crate-name>` from a repository-relative path `backend/crates/<crate-name>/...`.
#[must_use]
pub fn crate_name_from_repo_path(path: &str) -> Option<String> {
    let normalized = path.replace('\\', "/");
    let mut parts = normalized.split('/');
    if parts.next()? != "backend" || parts.next()? != "crates" {
        return None;
    }
    let name = parts.next()?;
    if name.is_empty() || name == "target" || name.starts_with('.') {
        return None;
    }
    Some(name.to_owned())
}

/// Discover repository-relative application source paths (sorted).
pub fn discover_application_source_rels(repo_root: &Path) -> Result<Vec<String>> {
    let files = discover_application_sources(repo_root)?;
    let mut rels = Vec::with_capacity(files.len());
    for path in files {
        rels.push(repo_relative(repo_root, &path)?);
    }
    Ok(rels)
}

fn collect_rust_sources_rec(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    let mut entries: Vec<_> = fs::read_dir(dir)
        .with_context(|| format!("read {}", dir.display()))?
        .collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name == "target" || name.starts_with('.') {
            continue;
        }
        if path.is_dir() {
            collect_rust_sources_rec(&path, out)?;
            continue;
        }
        if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            out.push(path);
        }
    }
    Ok(())
}

/// Repository-relative path using forward slashes.
pub fn repo_relative(repo_root: &Path, path: &Path) -> Result<String> {
    Ok(path
        .strip_prefix(repo_root)
        .with_context(|| format!("strip prefix {}", repo_root.display()))?
        .to_string_lossy()
        .replace('\\', "/"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LexMode {
    /// Blank comments and literal contents; keep lifetimes/labels as code.
    CodeTokens,
    /// Blank comments only; preserve string literal contents (for SQL schema scans).
    CommentsOnly,
}

#[derive(Debug, Clone)]
struct StringLiteral {
    /// Byte offset of the first content byte (after opening delimiter).
    content_start: usize,
    content: String,
    /// Raw / raw-byte strings are inspected without escape decoding.
    is_raw: bool,
}

#[derive(Debug, Clone)]
struct LexResult {
    /// Transformed source with the same length and newline positions.
    view: String,
    /// String/byte-string literal contents extracted from the original source.
    strings: Vec<StringLiteral>,
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn is_ident_continue(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn blank_byte(b: u8) -> u8 {
    if b == b'\n' {
        b'\n'
    } else if b == b'\t' {
        b'\t'
    } else {
        b' '
    }
}

fn push_blank_range(out: &mut Vec<u8>, bytes: &[u8], start: usize, end: usize) {
    for &b in &bytes[start..end] {
        out.push(blank_byte(b));
    }
}

fn try_raw_string_hashes(bytes: &[u8], mut j: usize) -> Option<(usize, usize)> {
    let mut hashes = 0usize;
    while j < bytes.len() && bytes[j] == b'#' {
        hashes += 1;
        j += 1;
    }
    if j < bytes.len() && bytes[j] == b'"' {
        Some((hashes, j))
    } else {
        None
    }
}

/// Lightweight Rust lexical transform preserving byte offsets / newlines.
fn lex_transform(source: &str, mode: LexMode) -> LexResult {
    let bytes = source.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut strings = Vec::new();
    let mut i = 0;

    while i < bytes.len() {
        // Line comment
        if bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            let start = i;
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            push_blank_range(&mut out, bytes, start, i);
            continue;
        }

        // Nested block comment
        if bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            let start = i;
            i += 2;
            let mut depth = 1usize;
            while i + 1 < bytes.len() && depth > 0 {
                if bytes[i] == b'/' && bytes[i + 1] == b'*' {
                    depth += 1;
                    i += 2;
                    continue;
                }
                if bytes[i] == b'*' && bytes[i + 1] == b'/' {
                    depth -= 1;
                    i += 2;
                    continue;
                }
                i += 1;
            }
            push_blank_range(&mut out, bytes, start, i);
            continue;
        }

        // Byte raw string br#"..."# / br"..."
        if bytes[i] == b'b'
            && i + 1 < bytes.len()
            && bytes[i + 1] == b'r'
            && let Some((hashes, quote_idx)) = try_raw_string_hashes(bytes, i + 2)
        {
            let prefix_start = i;
            emit_raw_string(
                bytes,
                &mut out,
                &mut strings,
                &mut i,
                prefix_start,
                quote_idx,
                hashes,
                mode,
            );
            continue;
        }

        // Raw string r#"..."# / r"..."
        if bytes[i] == b'r'
            && let Some((hashes, quote_idx)) = try_raw_string_hashes(bytes, i + 1)
        {
            let prefix_start = i;
            emit_raw_string(
                bytes,
                &mut out,
                &mut strings,
                &mut i,
                prefix_start,
                quote_idx,
                hashes,
                mode,
            );
            continue;
        }

        // Byte string b"..."
        if bytes[i] == b'b' && i + 1 < bytes.len() && bytes[i + 1] == b'"' {
            let prefix_start = i;
            let quote_idx = i + 1;
            emit_normal_string(
                bytes,
                &mut out,
                &mut strings,
                &mut i,
                prefix_start,
                quote_idx,
                mode,
            );
            continue;
        }

        // Normal string "..."
        if bytes[i] == b'"' {
            let prefix_start = i;
            emit_normal_string(
                bytes,
                &mut out,
                &mut strings,
                &mut i,
                prefix_start,
                prefix_start,
                mode,
            );
            continue;
        }

        // Byte char b'x' or lifetime/char starting with '
        if bytes[i] == b'b' && i + 1 < bytes.len() && bytes[i + 1] == b'\'' {
            // Always a byte character literal.
            let start = i;
            i += 2;
            consume_char_body(bytes, &mut i);
            push_blank_range(&mut out, bytes, start, i);
            continue;
        }

        if bytes[i] == b'\'' {
            let start = i;
            i += 1;
            if i >= bytes.len() {
                out.push(b' ');
                break;
            }

            // Escape => character literal
            if bytes[i] == b'\\' {
                i += 1;
                consume_char_escape_tail(bytes, &mut i);
                if i < bytes.len() && bytes[i] == b'\'' {
                    i += 1;
                }
                push_blank_range(&mut out, bytes, start, i);
                continue;
            }

            // Decide lifetime/label vs character literal.
            if is_ident_start(bytes[i]) {
                let ident_start = i;
                i += 1;
                while i < bytes.len() && is_ident_continue(bytes[i]) {
                    i += 1;
                }
                let ident_len = i - ident_start;
                if ident_len == 1 && i < bytes.len() && bytes[i] == b'\'' {
                    // `'x'` character literal
                    i += 1;
                    push_blank_range(&mut out, bytes, start, i);
                } else {
                    // Lifetime or label: keep apostrophe + identifier as code.
                    out.extend_from_slice(&bytes[start..i]);
                }
                continue;
            }

            // Non-identifier character literal body (rare printable).
            let body_start = i;
            i += 1;
            if i < bytes.len() && bytes[i] == b'\'' && i - body_start == 1 {
                i += 1;
                push_blank_range(&mut out, bytes, start, i);
            } else {
                // Not a well-formed char; keep as code to avoid swallowing source.
                out.extend_from_slice(&bytes[start..i]);
            }
            continue;
        }

        out.push(bytes[i]);
        i += 1;
    }

    LexResult {
        view: String::from_utf8(out).unwrap_or_else(|_| source.to_owned()),
        strings,
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_raw_string(
    bytes: &[u8],
    out: &mut Vec<u8>,
    strings: &mut Vec<StringLiteral>,
    i: &mut usize,
    prefix_start: usize,
    quote_idx: usize,
    hashes: usize,
    mode: LexMode,
) {
    let content_start = quote_idx + 1;
    let closing = {
        let mut c = vec![b'"'];
        c.extend(std::iter::repeat_n(b'#', hashes));
        c
    };

    match mode {
        LexMode::CodeTokens => {
            push_blank_range(out, bytes, prefix_start, content_start);
        }
        LexMode::CommentsOnly => {
            out.extend_from_slice(&bytes[prefix_start..content_start]);
        }
    }

    *i = content_start;
    let mut content = Vec::new();
    while *i < bytes.len() {
        if bytes[*i..].starts_with(&closing) {
            match mode {
                LexMode::CodeTokens => {
                    out.extend(std::iter::repeat_n(b' ', closing.len()));
                }
                LexMode::CommentsOnly => {
                    out.extend_from_slice(&closing);
                }
            }
            strings.push(StringLiteral {
                content_start,
                content: String::from_utf8_lossy(&content).into_owned(),
                is_raw: true,
            });
            *i += closing.len();
            return;
        }
        match mode {
            LexMode::CodeTokens => out.push(blank_byte(bytes[*i])),
            LexMode::CommentsOnly => out.push(bytes[*i]),
        }
        content.push(bytes[*i]);
        *i += 1;
    }
    strings.push(StringLiteral {
        content_start,
        content: String::from_utf8_lossy(&content).into_owned(),
        is_raw: true,
    });
}

fn emit_normal_string(
    bytes: &[u8],
    out: &mut Vec<u8>,
    strings: &mut Vec<StringLiteral>,
    i: &mut usize,
    prefix_start: usize,
    quote_idx: usize,
    mode: LexMode,
) {
    let content_start = quote_idx + 1;
    match mode {
        LexMode::CodeTokens => push_blank_range(out, bytes, prefix_start, content_start),
        LexMode::CommentsOnly => out.extend_from_slice(&bytes[prefix_start..content_start]),
    }
    *i = content_start;
    let mut content = Vec::new();
    while *i < bytes.len() {
        if bytes[*i] == b'\\' && *i + 1 < bytes.len() {
            match mode {
                LexMode::CodeTokens => {
                    out.push(b' ');
                    out.push(b' ');
                }
                LexMode::CommentsOnly => {
                    out.push(bytes[*i]);
                    out.push(bytes[*i + 1]);
                }
            }
            content.push(bytes[*i]);
            content.push(bytes[*i + 1]);
            *i += 2;
            continue;
        }
        if bytes[*i] == b'"' {
            match mode {
                LexMode::CodeTokens => out.push(b' '),
                LexMode::CommentsOnly => out.push(b'"'),
            }
            *i += 1;
            break;
        }
        match mode {
            LexMode::CodeTokens => out.push(blank_byte(bytes[*i])),
            LexMode::CommentsOnly => out.push(bytes[*i]),
        }
        content.push(bytes[*i]);
        *i += 1;
    }
    strings.push(StringLiteral {
        content_start,
        content: String::from_utf8_lossy(&content).into_owned(),
        is_raw: false,
    });
}

fn consume_char_body(bytes: &[u8], i: &mut usize) {
    if *i >= bytes.len() {
        return;
    }
    if bytes[*i] == b'\\' {
        *i += 1;
        consume_char_escape_tail(bytes, i);
    } else {
        *i += 1;
    }
    if *i < bytes.len() && bytes[*i] == b'\'' {
        *i += 1;
    }
}

fn consume_char_escape_tail(bytes: &[u8], i: &mut usize) {
    if *i >= bytes.len() {
        return;
    }
    match bytes[*i] {
        b'u' => {
            *i += 1;
            if *i < bytes.len() && bytes[*i] == b'{' {
                *i += 1;
                while *i < bytes.len() && bytes[*i] != b'}' {
                    *i += 1;
                }
                if *i < bytes.len() {
                    *i += 1;
                }
            }
        }
        b'x' => {
            *i += 1;
            for _ in 0..2 {
                if *i < bytes.len() && bytes[*i].is_ascii_hexdigit() {
                    *i += 1;
                }
            }
        }
        _ => {
            *i += 1;
        }
    }
}

/// Blank comments and string/char literal contents; keep lifetimes and labels.
#[must_use]
pub fn blank_comments_and_literals(source: &str) -> String {
    lex_transform(source, LexMode::CodeTokens).view
}

/// Blank only comments; preserve string contents (including `//` / `/*` inside strings).
#[must_use]
pub fn blank_comments_only(source: &str) -> String {
    lex_transform(source, LexMode::CommentsOnly).view
}

/// True when executable source declares `pub mod <name>;` (comments/literals ignored).
#[must_use]
pub fn has_pub_mod_declaration(source: &str, name: &str) -> bool {
    let code = blank_comments_and_literals(source);
    let bytes = code.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if match_at(bytes, i, b"pub") {
            let mut j = i + 3;
            skip_ws(bytes, &mut j);
            if match_at(bytes, j, b"mod") {
                j += 3;
                skip_ws(bytes, &mut j);
                if match_at(bytes, j, name.as_bytes()) {
                    j += name.len();
                    skip_ws(bytes, &mut j);
                    if j < bytes.len() && bytes[j] == b';' {
                        return true;
                    }
                }
            }
        }
        i += 1;
    }
    false
}

fn skip_ws(bytes: &[u8], i: &mut usize) {
    while *i < bytes.len() && bytes[*i].is_ascii_whitespace() {
        *i += 1;
    }
}

fn line_of(source: &str, byte_offset: usize) -> usize {
    source[..byte_offset.min(source.len())]
        .bytes()
        .filter(|b| *b == b'\n')
        .count()
        + 1
}

fn bounded_token(source: &str, start: usize) -> String {
    let slice = &source[start..];
    let end = slice
        .char_indices()
        .take(64)
        .map(|(i, c)| i + c.len_utf8())
        .last()
        .unwrap_or(0)
        .min(slice.len());
    let mut token = slice[..end]
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_owned();
    if token.len() > 48 {
        token.truncate(48);
    }
    token
}

fn is_ident_byte(b: u8) -> bool {
    is_ident_continue(b)
}

fn match_at(hay: &[u8], idx: usize, needle: &[u8]) -> bool {
    if idx + needle.len() > hay.len() {
        return false;
    }
    if &hay[idx..idx + needle.len()] != needle {
        return false;
    }
    if idx > 0 && is_ident_byte(hay[idx - 1]) {
        return false;
    }
    let after = idx + needle.len();
    after >= hay.len() || !is_ident_byte(hay[after])
}

fn find_matches(source: &str, needles: &[&str]) -> Vec<(usize, String)> {
    let hay = source.as_bytes();
    let mut out = Vec::new();
    for needle in needles {
        let n = needle.as_bytes();
        let mut idx = 0;
        while idx + n.len() <= hay.len() {
            if match_at(hay, idx, n) {
                out.push((idx, (*needle).to_owned()));
                idx += n.len();
            } else {
                idx += 1;
            }
        }
    }
    out.sort_by_key(|(i, _)| *i);
    out
}

fn find_serde_wire_matches(source: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    for (idx, _) in find_matches(source, &["serde"]) {
        let after = idx + "serde".len();
        let rest = source.get(after..).unwrap_or("").trim_start();
        let is_use = source[..idx].ends_with("use ") || source[..idx].ends_with("use\t");
        if rest.starts_with("::") || is_use {
            out.push((idx, "serde".into()));
        }
    }
    for derive_name in ["Serialize", "Deserialize"] {
        for (idx, _) in find_matches(source, &[derive_name]) {
            let window_start = idx.saturating_sub(96);
            let window = &source[window_start..idx];
            if window.contains("derive") {
                out.push((idx, derive_name.to_owned()));
            }
        }
    }
    out.sort_by_key(|(i, _)| *i);
    out.dedup_by_key(|(i, _)| *i);
    out
}

/// Parse simple `use crate as alias;` maps for the schema-owning business crates.
fn business_crate_aliases(code: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for crate_name in BUSINESS_CRATES {
        map.insert((*crate_name).to_owned(), (*crate_name).to_owned());
    }
    let bytes = code.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if match_at(bytes, i, b"use") {
            let mut j = i + 3;
            skip_ws(bytes, &mut j);
            if let Some((name, next)) = read_ident(bytes, j)
                && BUSINESS_CRATES.contains(&name.as_str())
            {
                let mut k = next;
                skip_ws(bytes, &mut k);
                if match_at(bytes, k, b"as") {
                    k += 2;
                    skip_ws(bytes, &mut k);
                    if let Some((alias, after_alias)) = read_ident(bytes, k) {
                        let mut end = after_alias;
                        skip_ws(bytes, &mut end);
                        if end < bytes.len() && bytes[end] == b';' {
                            map.insert(alias, name);
                        }
                    }
                }
            }
        }
        i += 1;
    }
    map
}

fn read_ident(bytes: &[u8], start: usize) -> Option<(String, usize)> {
    if start >= bytes.len() || !is_ident_start(bytes[start]) {
        return None;
    }
    let mut i = start + 1;
    while i < bytes.len() && is_ident_continue(bytes[i]) {
        i += 1;
    }
    Some((String::from_utf8_lossy(&bytes[start..i]).into_owned(), i))
}

#[derive(Debug, Clone)]
struct InfraAccess {
    offset: usize,
    token: String,
    crate_name: String,
}

/// Skip whitespace in a comment/literal-stripped code view.
fn skip_ws_code(bytes: &[u8], i: &mut usize) {
    skip_ws(bytes, i);
}

/// Consume a `::` path separator that may be surrounded by whitespace/newlines.
fn consume_path_sep(bytes: &[u8], i: &mut usize) -> bool {
    skip_ws_code(bytes, i);
    if *i + 1 < bytes.len() && bytes[*i] == b':' && bytes[*i + 1] == b':' {
        *i += 2;
        skip_ws_code(bytes, i);
        true
    } else {
        false
    }
}

/// Parse `ident (:: ident)*` starting at `start`. Whitespace around `::` is insignificant.
fn parse_path_segments_from(bytes: &[u8], start: usize) -> Option<(Vec<String>, usize)> {
    let (first, mut i) = read_ident(bytes, start)?;
    let mut segs = vec![first];
    loop {
        let before_sep = i;
        let mut tmp = i;
        if !consume_path_sep(bytes, &mut tmp) {
            break;
        }
        if let Some((seg, n)) = read_ident(bytes, tmp) {
            segs.push(seg);
            i = n;
        } else {
            // Trailing `::` before `{` / `*` / end — keep position before the separator.
            i = before_sep;
            break;
        }
    }
    Some((segs, i))
}

/// After a local `crate` / `self` / one-or-more `super` prefix, find a forbidden layer segment.
fn local_path_forbidden_layer(segments: &[String], layers: &[&str]) -> Option<String> {
    if segments.is_empty() {
        return None;
    }
    let mut rest = 0usize;
    match segments[0].as_str() {
        "crate" | "self" => rest = 1,
        "super" => {
            while rest < segments.len() && segments[rest] == "super" {
                rest += 1;
            }
        }
        _ => return None,
    }
    for seg in &segments[rest..] {
        if layers.contains(&seg.as_str()) {
            return Some(seg.clone());
        }
    }
    None
}

fn path_forbidden_layer(
    segments: &[String],
    head: &str,
    layers: &[&str],
    is_local_head: bool,
) -> Option<String> {
    if is_local_head {
        return local_path_forbidden_layer(segments, layers);
    }
    if segments.first().map(String::as_str) != Some(head) {
        return None;
    }
    for seg in segments.iter().skip(1) {
        if layers.contains(&seg.as_str()) {
            return Some(seg.clone());
        }
    }
    None
}

/// Detect adapter-layer access via direct, spaced, aliased, local, and grouped paths.
///
/// When `local_crate` is set, `crate` / `self` / `super` heads resolve to that crate.
/// Local paths may repeat `super` (and may interleave `self::super::...`) before a
/// forbidden layer; the layer need not be the immediately following segment.
fn find_adapter_layer_accesses(
    code: &str,
    layers: &[&str],
    local_crate: Option<&str>,
) -> Vec<InfraAccess> {
    let aliases = business_crate_aliases(code);
    let bytes = code.as_bytes();
    let mut out = Vec::new();

    let mut heads: Vec<(String, String, bool)> = aliases
        .into_iter()
        .map(|(alias, crate_name)| (alias, crate_name, false))
        .collect();
    if let Some(local) = local_crate {
        for head in ["crate", "self", "super"] {
            heads.push((head.to_owned(), local.to_owned(), true));
        }
    }
    heads.sort_by(|a, b| a.0.cmp(&b.0));

    for (head, crate_name, is_local) in &heads {
        let mut i = 0;
        while i < bytes.len() {
            if match_at(bytes, i, head.as_bytes())
                && let Some((segments, end)) = parse_path_segments_from(bytes, i)
                && let Some(layer) = path_forbidden_layer(&segments, head, layers, *is_local)
            {
                out.push(InfraAccess {
                    offset: i,
                    token: format!("{crate_name}::{layer}"),
                    crate_name: crate_name.clone(),
                });
                i = end.max(i + 1);
                continue;
            }
            i += 1;
        }
    }

    // Grouped use: use head::{ ... layer ... } with optional repeated `::` segments.
    let mut i = 0;
    while i < bytes.len() {
        if match_at(bytes, i, b"use") {
            let mut j = i + 3;
            skip_ws_code(bytes, &mut j);
            if let Some((head, next)) = read_ident(bytes, j) {
                let resolved = heads
                    .iter()
                    .find(|(h, _, _)| h == &head)
                    .map(|(_, c, local)| (c.clone(), *local));
                let mut k = next;
                skip_ws_code(bytes, &mut k);
                // Optional `::` (and further segments, including repeated `super`) before `{`
                if k + 1 < bytes.len() && bytes[k] == b':' && bytes[k + 1] == b':' {
                    let mut tmp = k;
                    if consume_path_sep(bytes, &mut tmp) {
                        k = tmp;
                        while k < bytes.len() && bytes[k] != b'{' && bytes[k] != b';' {
                            if let Some((_, n)) = read_ident(bytes, k) {
                                k = n;
                                skip_ws_code(bytes, &mut k);
                                let mut tmp2 = k;
                                if consume_path_sep(bytes, &mut tmp2) {
                                    k = tmp2;
                                    continue;
                                }
                            }
                            break;
                        }
                    }
                }
                skip_ws_code(bytes, &mut k);
                if k < bytes.len()
                    && bytes[k] == b'{'
                    && let Some((crate_name, _)) = resolved
                {
                    let group_start = k;
                    if let Some(group_end) = find_matching_brace(bytes, group_start) {
                        let group = &code[group_start + 1..group_end];
                        for layer in layers {
                            if grouped_contains_layer(group, layer) {
                                out.push(InfraAccess {
                                    offset: group_start,
                                    token: format!("{crate_name}::{{{layer}}}"),
                                    crate_name: crate_name.clone(),
                                });
                            }
                        }
                        i = group_end;
                        continue;
                    }
                }
            }
        }
        i += 1;
    }

    out.sort_by_key(|a| a.offset);
    out.dedup_by(|a, b| a.offset == b.offset && a.token == b.token);
    out
}

fn find_matching_brace(bytes: &[u8], open_idx: usize) -> Option<usize> {
    if open_idx >= bytes.len() || bytes[open_idx] != b'{' {
        return None;
    }
    let mut depth = 0usize;
    let mut i = open_idx;
    while i < bytes.len() {
        match bytes[i] {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn grouped_contains_layer(group: &str, layer: &str) -> bool {
    // Split top-level comma items (no nested braces expected for our cases, but handle them).
    let bytes = group.as_bytes();
    let mut start = 0usize;
    let mut depth = 0usize;
    let mut i = 0usize;
    while i <= bytes.len() {
        let at_end = i == bytes.len();
        let ch = if at_end { b',' } else { bytes[i] };
        match ch {
            b'{' if !at_end => depth += 1,
            b'}' if !at_end => depth = depth.saturating_sub(1),
            b',' if depth == 0 => {
                let item = group[start..i].trim();
                if item_imports_layer(item, layer) {
                    return true;
                }
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    false
}

fn item_imports_layer(item: &str, layer: &str) -> bool {
    let item = item.trim();
    if item.is_empty() {
        return false;
    }
    // infrastructure / super::super::infrastructure::Foo / infrastructure as adapters
    let bytes = item.as_bytes();
    let mut i = 0;
    skip_ws_code(bytes, &mut i);
    let Some((segments, _)) = parse_path_segments_from(bytes, i) else {
        return false;
    };
    if let Some(found) = local_path_forbidden_layer(&segments, &[layer]) {
        return found == layer;
    }
    segments.iter().any(|seg| seg == layer)
}

/// Decode common Rust string escapes for SQL grammar inspection (non-raw strings).
fn decode_rust_string_escapes(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            match bytes[i + 1] {
                b'n' => {
                    out.push('\n');
                    i += 2;
                }
                b'r' => {
                    out.push('\r');
                    i += 2;
                }
                b't' => {
                    out.push('\t');
                    i += 2;
                }
                b'\\' => {
                    out.push('\\');
                    i += 2;
                }
                b'"' => {
                    out.push('"');
                    i += 2;
                }
                b'\'' => {
                    out.push('\'');
                    i += 2;
                }
                b'x' if i + 3 < bytes.len()
                    && bytes[i + 2].is_ascii_hexdigit()
                    && bytes[i + 3].is_ascii_hexdigit() =>
                {
                    let hi = hex_val(bytes[i + 2]);
                    let lo = hex_val(bytes[i + 3]);
                    out.push(char::from(hi * 16 + lo));
                    i += 4;
                }
                b'u' if i + 2 < bytes.len() && bytes[i + 2] == b'{' => {
                    // Minimal `\u{...}` decoding for ASCII punctuation/identifiers.
                    let mut j = i + 3;
                    let mut value = 0u32;
                    let mut digits = 0usize;
                    while j < bytes.len() && bytes[j].is_ascii_hexdigit() && digits < 6 {
                        value = (value << 4) | u32::from(hex_val(bytes[j]));
                        j += 1;
                        digits += 1;
                    }
                    if digits > 0 && j < bytes.len() && bytes[j] == b'}' {
                        if let Some(ch) = char::from_u32(value) {
                            out.push(ch);
                        }
                        i = j + 1;
                    } else {
                        out.push('\\');
                        out.push('u');
                        i += 2;
                    }
                }
                b'\n' => {
                    // Escaped newline continuation: discard backslash, newline, and
                    // following whitespace.
                    i += 2;
                    while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\r' | b'\n') {
                        i += 1;
                    }
                }
                other => {
                    out.push('\\');
                    out.push(char::from(other));
                    i += 2;
                }
            }
            continue;
        }
        out.push(char::from(bytes[i]));
        i += 1;
    }
    out
}

fn hex_val(b: u8) -> u8 {
    match b {
        b'0'..=b'9' => b - b'0',
        b'a'..=b'f' => b - b'a' + 10,
        b'A'..=b'F' => b - b'A' + 10,
        _ => 0,
    }
}

fn literal_text_for_sql(lit: &StringLiteral) -> String {
    if lit.is_raw {
        lit.content.clone()
    } else {
        decode_rust_string_escapes(&lit.content)
    }
}

/// High-confidence SQL grammar detection on a text fragment.
fn find_sql_grammar(text: &str) -> Option<&'static str> {
    let compact = collapse_ws(&text.to_ascii_lowercase());

    let patterns: &[(&str, &str)] = &[
        ("select ", " from "),
        ("insert into ", ""),
        ("update ", " set "),
        ("delete from ", ""),
        ("merge into ", ""),
        ("create table ", ""),
        ("alter table ", ""),
        ("drop table ", ""),
        ("create schema ", ""),
        ("alter schema ", ""),
        ("create role ", ""),
        ("alter role ", ""),
    ];
    for (left, right) in patterns {
        if let Some(pos) = compact.find(left) {
            if right.is_empty() {
                return Some(left.trim());
            }
            if compact[pos + left.len()..].contains(right) {
                return Some(left.trim());
            }
        }
    }
    // GRANT / REVOKE as SQL verbs followed by privilege-like tokens or ON
    for verb in ["grant ", "revoke "] {
        if let Some(pos) = compact.find(verb) {
            let rest = &compact[pos + verb.len()..];
            if rest.contains(" on ")
                || rest.starts_with("select")
                || rest.starts_with("insert")
                || rest.starts_with("update")
                || rest.starts_with("delete")
                || rest.starts_with("all")
                || rest.starts_with("usage")
            {
                return Some(verb.trim());
            }
        }
    }
    None
}

fn collapse_ws(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_space = false;
    for ch in s.chars() {
        if ch.is_whitespace() {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(ch);
            prev_space = false;
        }
    }
    out
}

fn find_schema_qualified_sql(text: &str, owned_schema: Option<&str>) -> Option<(usize, String)> {
    for (_, schema) in schema_owners() {
        if owned_schema == Some(*schema) {
            continue;
        }
        let needle = format!("{schema}.");
        let lower = text.to_ascii_lowercase();
        let needle_l = needle.to_ascii_lowercase();
        let mut idx = 0usize;
        while let Some(rel) = lower[idx..].find(&needle_l) {
            let at = idx + rel;
            let bytes = text.as_bytes();
            let before_ok = at == 0 || !is_ident_byte(bytes[at - 1]);
            let after = at + needle.len();
            if before_ok && after < bytes.len() && is_ident_byte(bytes[after]) {
                return Some((at, bounded_token(text, at)));
            }
            idx = at + 1;
        }
    }
    None
}

fn detect_include_str_sql(code: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let bytes = code.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if match_at(bytes, i, b"include_str") {
            let mut j = i + "include_str".len();
            skip_ws(bytes, &mut j);
            if j < bytes.len() && bytes[j] == b'!' {
                j += 1;
                skip_ws(bytes, &mut j);
                if j < bytes.len() && bytes[j] == b'(' {
                    let slice = &code[j..];
                    if let Some(end) = slice.find(')') {
                        let args = &slice[..=end];
                        if args.to_ascii_lowercase().contains(".sql") {
                            out.push((i, "include_str!(...sql)".into()));
                        }
                        i = j + end + 1;
                        continue;
                    }
                }
            }
        }
        i += 1;
    }
    out
}

/// Collect literal-only `concat!(...)` joins (no general constant evaluation).
fn collect_concat_literal_joins(code: &str, strings: &[StringLiteral]) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let bytes = code.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if match_at(bytes, i, b"concat") {
            let mut j = i + "concat".len();
            skip_ws(bytes, &mut j);
            if j < bytes.len() && bytes[j] == b'!' {
                j += 1;
                skip_ws(bytes, &mut j);
                if j < bytes.len()
                    && bytes[j] == b'('
                    && let Some(end) = find_matching_paren(bytes, j)
                {
                    // Join nearby string literals whose content_start is inside the macro.
                    let mut joined = String::new();
                    for lit in strings {
                        if lit.content_start > j && lit.content_start < end {
                            joined.push_str(&literal_text_for_sql(lit));
                        }
                    }
                    if !joined.is_empty() {
                        out.push((i, joined));
                    }
                    i = end + 1;
                    continue;
                }
            }
        }
        i += 1;
    }
    out
}

fn detect_concat_sql(code: &str, strings: &[StringLiteral]) -> Vec<(usize, String)> {
    collect_concat_literal_joins(code, strings)
        .into_iter()
        .filter(|(_, joined)| find_sql_grammar(joined).is_some())
        .map(|(idx, _)| (idx, "concat!(sql)".into()))
        .collect()
}

fn find_matching_paren(bytes: &[u8], open_idx: usize) -> Option<usize> {
    if open_idx >= bytes.len() || bytes[open_idx] != b'(' {
        return None;
    }
    let mut depth = 0usize;
    let mut i = open_idx;
    while i < bytes.len() {
        match bytes[i] {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn push_unique(violations: &mut Vec<ArchitectureViolation>, v: ArchitectureViolation) {
    if !violations
        .iter()
        .any(|e| e.rule == v.rule && e.path == v.path && e.line == v.line && e.token == v.token)
    {
        violations.push(v);
    }
}

/// Domain-layer forbidden dependency policy.
pub fn evaluate_domain_source(
    path: &str,
    source: &str,
    owning_module: &str,
) -> Vec<ArchitectureViolation> {
    let code = blank_comments_and_literals(source);
    let mut violations = Vec::new();

    let framework = [
        ("axum", "domain_forbids_axum"),
        ("sqlx", "domain_forbids_sqlx"),
        ("tokio_postgres", "domain_forbids_tokio_postgres"),
        ("opentelemetry", "domain_forbids_opentelemetry"),
        ("api_runtime", "domain_forbids_api_runtime"),
    ];
    for (needle, rule) in framework {
        for (idx, token) in find_matches(&code, &[needle]) {
            push_unique(
                &mut violations,
                ArchitectureViolation {
                    rule: rule.into(),
                    path: path.into(),
                    line: line_of(&code, idx),
                    token,
                    owning_module: Some(owning_module.into()),
                },
            );
        }
    }

    for (idx, _) in find_matches(&code, &["postgres"]) {
        let after = idx + "postgres".len();
        let rest = code.get(after..).unwrap_or("").trim_start();
        let is_use = code[..idx].ends_with("use ") || code[..idx].ends_with("use\t");
        if rest.starts_with("::") || is_use {
            push_unique(
                &mut violations,
                ArchitectureViolation {
                    rule: "domain_forbids_postgres_client".into(),
                    path: path.into(),
                    line: line_of(&code, idx),
                    token: "postgres".into(),
                    owning_module: Some(owning_module.into()),
                },
            );
        }
    }

    for needle in ["firebase", "firebase_admin", "firebaserust"] {
        for (idx, token) in find_matches(&code, &[needle]) {
            push_unique(
                &mut violations,
                ArchitectureViolation {
                    rule: "domain_forbids_firebase".into(),
                    path: path.into(),
                    line: line_of(&code, idx),
                    token,
                    owning_module: Some(owning_module.into()),
                },
            );
        }
    }

    for access in
        find_adapter_layer_accesses(&code, &["infrastructure", "interface"], Some(owning_module))
    {
        push_unique(
            &mut violations,
            ArchitectureViolation {
                rule: "domain_forbids_module_adapter_import".into(),
                path: path.into(),
                line: line_of(&code, access.offset),
                token: access.token,
                owning_module: Some(owning_module.into()),
            },
        );
    }

    for (idx, token) in find_serde_wire_matches(&code) {
        push_unique(
            &mut violations,
            ArchitectureViolation {
                rule: "domain_forbids_serde_wire_models".into(),
                path: path.into(),
                line: line_of(&code, idx),
                token,
                owning_module: Some(owning_module.into()),
            },
        );
    }

    violations.sort_by(|a, b| {
        (&a.path, a.line, &a.rule, &a.token).cmp(&(&b.path, b.line, &b.rule, &b.token))
    });
    violations
}

/// Application-layer SQL / driver prohibition.
pub fn evaluate_application_sql_source(
    path: &str,
    source: &str,
    owning_module: &str,
) -> Vec<ArchitectureViolation> {
    let lex = lex_transform(source, LexMode::CodeTokens);
    let code = &lex.view;
    // For SQL string contents, re-lex preserving strings via CommentsOnly strings list
    // extracted from the original using CodeTokens' string extraction (contents retained).
    let strings = lex_transform(source, LexMode::CommentsOnly).strings;
    let mut violations = Vec::new();

    let forbidden = [
        ("sqlx", "application_forbids_sqlx"),
        ("PgPool", "application_forbids_pg_pool"),
        ("PgConnection", "application_forbids_pg_connection"),
        ("PgTransaction", "application_forbids_pg_transaction"),
        ("tokio_postgres", "application_forbids_tokio_postgres"),
        ("Migrator", "application_forbids_migration_api"),
        ("migrate!", "application_forbids_migration_api"),
        ("query!", "application_forbids_sqlx_query_macro"),
        ("query_as!", "application_forbids_sqlx_query_macro"),
        ("query_scalar!", "application_forbids_sqlx_query_macro"),
    ];
    for (needle, rule) in forbidden {
        for (idx, token) in find_matches(code, &[needle]) {
            push_unique(
                &mut violations,
                ArchitectureViolation {
                    rule: rule.into(),
                    path: path.into(),
                    line: line_of(code, idx),
                    token,
                    owning_module: Some(owning_module.into()),
                },
            );
        }
    }

    for (idx, _) in find_matches(code, &["postgres"]) {
        let after = idx + "postgres".len();
        let rest = code.get(after..).unwrap_or("").trim_start();
        if rest.starts_with("::") || code[..idx].ends_with("use ") {
            push_unique(
                &mut violations,
                ArchitectureViolation {
                    rule: "application_forbids_postgres_client".into(),
                    path: path.into(),
                    line: line_of(code, idx),
                    token: "postgres".into(),
                    owning_module: Some(owning_module.into()),
                },
            );
        }
    }

    // Any infrastructure dependency from application is forbidden (own, foreign, local).
    for access in find_adapter_layer_accesses(code, &["infrastructure"], Some(owning_module)) {
        push_unique(
            &mut violations,
            ArchitectureViolation {
                rule: "application_forbids_infrastructure_dependency".into(),
                path: path.into(),
                line: line_of(code, access.offset),
                token: access.token.clone(),
                owning_module: Some(owning_module.into()),
            },
        );
        if access.crate_name != owning_module {
            push_unique(
                &mut violations,
                ArchitectureViolation {
                    rule: "application_forbids_foreign_persistence".into(),
                    path: path.into(),
                    line: line_of(code, access.offset),
                    token: access.token,
                    owning_module: Some(owning_module.into()),
                },
            );
        }
    }

    // SQL knowledge in string literals
    for lit in &strings {
        let text = literal_text_for_sql(lit);
        if let Some(kind) = find_sql_grammar(&text) {
            push_unique(
                &mut violations,
                ArchitectureViolation {
                    rule: "application_forbids_sql_literal".into(),
                    path: path.into(),
                    line: line_of(source, lit.content_start),
                    token: kind.into(),
                    owning_module: Some(owning_module.into()),
                },
            );
        }
        if let Some((rel, token)) = find_schema_qualified_sql(&text, None) {
            push_unique(
                &mut violations,
                ArchitectureViolation {
                    rule: "application_forbids_schema_sql_knowledge".into(),
                    path: path.into(),
                    line: line_of(source, lit.content_start + rel),
                    token,
                    owning_module: Some(owning_module.into()),
                },
            );
        }
    }

    // include_str! path arguments live in string literals; inspect a comments-only view.
    let comments_only = blank_comments_only(source);
    for (idx, token) in detect_include_str_sql(&comments_only) {
        push_unique(
            &mut violations,
            ArchitectureViolation {
                rule: "application_forbids_include_str_sql".into(),
                path: path.into(),
                line: line_of(&comments_only, idx),
                token,
                owning_module: Some(owning_module.into()),
            },
        );
    }

    for (idx, token) in detect_concat_sql(code, &strings) {
        push_unique(
            &mut violations,
            ArchitectureViolation {
                rule: "application_forbids_sql_literal".into(),
                path: path.into(),
                line: line_of(code, idx),
                token,
                owning_module: Some(owning_module.into()),
            },
        );
    }

    violations.sort_by(|a, b| {
        (&a.path, a.line, &a.rule, &a.token).cmp(&(&b.path, b.line, &b.rule, &b.token))
    });
    violations
}

/// Schema ownership map: module crate name → owned PostgreSQL schema name.
#[must_use]
pub fn schema_owners() -> &'static [(&'static str, &'static str)] {
    &[
        ("identity_access", "identity_access"),
        ("language_profile", "language_profile"),
        ("onboarding", "onboarding"),
        ("account_policy", "account_policy"),
        ("knowledge", "knowledge"),
        ("learning", "learning"),
    ]
}

/// Schema `knowledge` and the tables it owns (`specs/018-vocabulary-core/data-model.md`).
///
/// `learning` must not name any of these in a string literal (FR-021).
#[must_use]
pub fn knowledge_sql_names() -> &'static [&'static str] {
    &[
        "knowledge",
        "source_declarations",
        "source_versions",
        "l0_entry_senses",
        "l0_translations",
        "lexemes",
        "concepts",
        "senses",
        "provenance_entries",
        "lookup_records",
        "source_quota_ledger",
        "sense_references",
        "inbox_processed_events",
    ]
}

fn push_foreign_schema_hits(
    text: &str,
    line_source: &str,
    // When set, every hit reports this source offset (decoded/joined text).
    // When `None`, each hit uses its byte index inside `text` (source-aligned view).
    fixed_line_offset: Option<usize>,
    path: &str,
    owning_module: &str,
    owned_schema: &str,
    violations: &mut Vec<ArchitectureViolation>,
) {
    let owned_l = owned_schema.to_ascii_lowercase();
    let lower = text.to_ascii_lowercase();
    for (_, schema) in schema_owners() {
        let schema_l = schema.to_ascii_lowercase();
        if schema_l == owned_l {
            continue;
        }
        let needle = format!("{schema_l}.");
        let n = needle.as_bytes();
        let hay = lower.as_bytes();
        let mut idx = 0;
        while idx + n.len() < hay.len() {
            if hay[idx..].starts_with(n)
                && (idx == 0 || !is_ident_byte(hay[idx - 1]))
                && is_ident_byte(hay[idx + n.len()])
            {
                let line_offset = fixed_line_offset.unwrap_or(idx);
                push_unique(
                    violations,
                    ArchitectureViolation {
                        rule: "schema_ownership_forbids_foreign_schema".into(),
                        path: path.into(),
                        line: line_of(line_source, line_offset.min(line_source.len())),
                        token: bounded_token(text, idx),
                        owning_module: Some(owning_module.into()),
                    },
                );
                idx += n.len();
            } else {
                idx += 1;
            }
        }
    }
}

/// Source-aligned view that keeps only raw-string literal contents.
///
/// Rust code is blanked so ordinary identifiers that share a schema name (for example a
/// `learning` variable followed by a method call) are not mistaken for SQL.
fn raw_literals_view(source: &str, strings: &[StringLiteral]) -> String {
    let mut out: Vec<u8> = source.bytes().map(blank_byte).collect();
    for lit in strings.iter().filter(|lit| lit.is_raw) {
        let end = lit.content_start + lit.content.len();
        if let Some(slot) = out.get_mut(lit.content_start..end) {
            slot.copy_from_slice(lit.content.as_bytes());
        }
    }
    String::from_utf8(out).unwrap_or_default()
}

/// Reject foreign schema-qualified SQL references (`other_schema.table`).
///
/// Inspects raw string contents (undecoded), decoded normal/byte string contents, and
/// literal-only `concat!` joins. Rust code outside literals is not SQL and is skipped.
pub fn evaluate_schema_ownership_source(
    path: &str,
    source: &str,
    owning_module: &str,
) -> Vec<ArchitectureViolation> {
    let lexed = lex_transform(source, LexMode::CommentsOnly);
    let code = lexed.view;
    let raw_view = raw_literals_view(source, &lexed.strings);
    let owned = schema_owners()
        .iter()
        .find(|(module, _)| *module == owning_module)
        .map(|(_, schema)| *schema)
        .unwrap_or(owning_module);

    let mut violations = Vec::new();
    // Raw-string appearances at their exact source offsets.
    push_foreign_schema_hits(
        &raw_view,
        &raw_view,
        None,
        path,
        owning_module,
        owned,
        &mut violations,
    );

    // Normalized normal/byte string contents (escape decoding, including `\u{...}`).
    for lit in &lexed.strings {
        if lit.is_raw {
            continue;
        }
        let text = decode_rust_string_escapes(&lit.content);
        push_foreign_schema_hits(
            &text,
            source,
            Some(lit.content_start),
            path,
            owning_module,
            owned,
            &mut violations,
        );
    }

    // Literal-only concat! joins (schema-qualified fragments across arguments).
    for (idx, joined) in collect_concat_literal_joins(&code, &lexed.strings) {
        push_foreign_schema_hits(
            &joined,
            &code,
            Some(idx),
            path,
            owning_module,
            owned,
            &mut violations,
        );
    }

    violations.sort_by(|a, b| {
        (&a.path, a.line, &a.rule, &a.token).cmp(&(&b.path, b.line, &b.rule, &b.token))
    });
    violations
}

/// Reject string literals that name a schema or table owned by another module.
///
/// The rule is explicit and does not guess whether a literal is SQL: every raw string,
/// decoded normal/byte string and literal-only `concat!` join is checked, and each
/// foreign name matches case-insensitively as a whole identifier. This covers every
/// statement form (`SET search_path TO knowledge`, `TRUNCATE senses`, quoted
/// `"knowledge"."senses"`). Rust code outside literals is never inspected.
pub fn evaluate_foreign_sql_name_source(
    path: &str,
    source: &str,
    owning_module: &str,
    foreign_names: &[&str],
) -> Vec<ArchitectureViolation> {
    let lexed = lex_transform(source, LexMode::CommentsOnly);
    let mut texts: Vec<(usize, String)> = lexed
        .strings
        .iter()
        .map(|lit| (lit.content_start, literal_text_for_sql(lit)))
        .collect();
    texts.extend(collect_concat_literal_joins(&lexed.view, &lexed.strings));

    let mut violations = Vec::new();
    for (offset, text) in texts {
        let lower = text.to_ascii_lowercase();
        for (_, token) in find_matches(&lower, foreign_names) {
            push_unique(
                &mut violations,
                ArchitectureViolation {
                    rule: "schema_ownership_forbids_foreign_sql_name".into(),
                    path: path.into(),
                    line: line_of(source, offset.min(source.len())),
                    token,
                    owning_module: Some(owning_module.into()),
                },
            );
        }
    }
    violations.sort_by(|a, b| {
        (&a.path, a.line, &a.rule, &a.token).cmp(&(&b.path, b.line, &b.rule, &b.token))
    });
    violations
}

/// Read a file and reject string literals naming the given foreign schemas or tables.
pub fn scan_foreign_sql_name_file(
    repo_root: &Path,
    path: &Path,
    owning_module: &str,
    foreign_names: &[&str],
) -> Result<Vec<ArchitectureViolation>> {
    let rel = repo_relative(repo_root, path)?;
    let source = fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    Ok(evaluate_foreign_sql_name_source(
        &rel,
        &source,
        owning_module,
        foreign_names,
    ))
}

/// Reject composition imports of another module's private infrastructure namespace
/// or SQLx row types (`FromRow`, `PgRow`).
///
/// Generic SQLx pool/migrator APIs and `sqlx::Row` ledger access remain allowed so
/// composition can wire schema-scoped pools and apply reviewed migrations without
/// mapping another module's private table rows.
pub fn evaluate_composition_source(path: &str, source: &str) -> Vec<ArchitectureViolation> {
    let code = blank_comments_and_literals(source);
    let mut violations = Vec::new();
    for access in find_adapter_layer_accesses(&code, &["infrastructure"], None) {
        push_unique(
            &mut violations,
            ArchitectureViolation {
                rule: "composition_forbids_module_infrastructure_import".into(),
                path: path.into(),
                line: line_of(&code, access.offset),
                token: access.token,
                owning_module: None,
            },
        );
    }
    for (idx, token) in find_matches(&code, &["FromRow", "PgRow"]) {
        push_unique(
            &mut violations,
            ArchitectureViolation {
                rule: "composition_forbids_sqlx_row_type".into(),
                path: path.into(),
                line: line_of(&code, idx),
                token,
                owning_module: None,
            },
        );
    }
    violations.sort_by(|a, b| {
        (&a.path, a.line, &a.rule, &a.token).cmp(&(&b.path, b.line, &b.rule, &b.token))
    });
    violations
}

/// Infer owning module crate name from a repository-relative path.
///
/// Known schema-owning crates keep their schema-owner identity. Any other path under
/// `backend/crates/<crate-name>/` derives the owner from that directory name so
/// application policy is not limited to the schema ownership map.
#[must_use]
pub fn owning_module_from_path(path: &str) -> Option<String> {
    let crate_name = crate_name_from_repo_path(path)?;
    for (module, _) in schema_owners() {
        if *module == crate_name {
            return Some((*module).to_owned());
        }
    }
    Some(crate_name)
}

/// Read a file and evaluate domain policy.
pub fn scan_domain_file(repo_root: &Path, path: &Path) -> Result<Vec<ArchitectureViolation>> {
    let rel = repo_relative(repo_root, path)?;
    let owning = owning_module_from_path(&rel).context("domain file outside known modules")?;
    let source = fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    Ok(evaluate_domain_source(&rel, &source, &owning))
}

/// Read a file and evaluate application SQL policy.
pub fn scan_application_file(repo_root: &Path, path: &Path) -> Result<Vec<ArchitectureViolation>> {
    let rel = repo_relative(repo_root, path)?;
    let owning = owning_module_from_path(&rel).context("application file outside known modules")?;
    let source = fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    Ok(evaluate_application_sql_source(&rel, &source, &owning))
}

/// Read a file and evaluate schema ownership policy.
pub fn scan_schema_ownership_file(
    repo_root: &Path,
    path: &Path,
) -> Result<Vec<ArchitectureViolation>> {
    let rel = repo_relative(repo_root, path)?;
    let owning = owning_module_from_path(&rel).context("file outside known modules")?;
    let source = fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    Ok(evaluate_schema_ownership_source(&rel, &source, &owning))
}

/// Read a composition file and evaluate infrastructure-import and SQLx row-type policy.
pub fn scan_composition_file(repo_root: &Path, path: &Path) -> Result<Vec<ArchitectureViolation>> {
    let rel = repo_relative(repo_root, path)?;
    let source = fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    Ok(evaluate_composition_source(&rel, &source))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blanking_preserves_newlines_and_drops_comment_tokens() {
        let src = "use std::fmt;\n// sqlx is fine in comments\nuse shared_kernel::ProductUserId;\n";
        let blanked = blank_comments_and_literals(src);
        assert!(blanked.contains("use std::fmt;"));
        assert!(!blanked.contains("sqlx"));
        assert_eq!(blanked.lines().count(), src.lines().count());
    }

    #[test]
    fn lifetimes_are_not_treated_as_char_literals() {
        let src = "fn sample<'a>() { sqlx::query!(\"SELECT 1\"); }\n";
        let blanked = blank_comments_and_literals(src);
        assert!(blanked.contains("sqlx"));
        assert!(blanked.contains("<'a>"));
    }
}
