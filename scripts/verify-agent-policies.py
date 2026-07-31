#!/usr/bin/env python3
"""Deterministic verifier for the repository .agent/ policy package.

Checks package integrity and cross-field invariants. This is not a general
JSON Schema engine.
"""

from __future__ import annotations

import argparse
import json
import re
import sys
from pathlib import Path, PurePosixPath
from typing import Any

SUPPORTED_SCHEMA_VERSION = "1.0.0"
RULE_HEADING_RE = re.compile(
    r"^###\s+(RV-[A-Z]+-[0-9]{3})\s+[—-]\s+\S",
    re.MULTILINE,
)
RULE_ID_RE = re.compile(r"^RV-[A-Z]+-[0-9]{3}$")
SEMVER_RE = re.compile(
    r"^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)"
    r"(?:-((?:0|[1-9]\d*|\d*[a-zA-Z-][0-9a-zA-Z-]*)"
    r"(?:\.(?:0|[1-9]\d*|\d*[a-zA-Z-][0-9a-zA-Z-]*))*))?"
    r"(?:\+([0-9a-zA-Z-]+(?:\.[0-9a-zA-Z-]+)*))?$"
)
BLOCKING_SEVERITIES = frozenset({"critical", "high", "medium"})
NON_BLOCKING_SEVERITIES = frozenset({"low", "info"})
SOURCE_LIST_KEYS = (
    "authoritative_sources",
    "operational_sources",
    "derived_artifacts",
    "validation_gates",
)


class Diagnostic:
    __slots__ = ("path", "message")

    def __init__(self, path: str, message: str) -> None:
        self.path = path
        self.message = message

    def format(self) -> str:
        return f"{self.path}: {self.message}"


def find_repo_root(start: Path) -> Path:
    current = start.resolve()
    for candidate in (current, *current.parents):
        if (candidate / ".git").exists() and (candidate / "scripts").is_dir():
            return candidate
    raise SystemExit("unable to locate repository root from script location")


def rel_path(repo_root: Path, path: Path) -> str:
    try:
        return path.resolve().relative_to(repo_root.resolve()).as_posix()
    except ValueError:
        return path.as_posix()


def path_components(relative: str) -> tuple[str, ...]:
    """Normalized path components for hierarchy comparison (no string startswith)."""
    return tuple(part for part in PurePosixPath(relative).parts if part not in ("", "."))


def is_path_ancestor(ancestor: str, descendant: str) -> bool:
    """True when ancestor is a strict parent path of descendant by components."""
    left = path_components(ancestor)
    right = path_components(descendant)
    if len(left) >= len(right):
        return False
    return right[: len(left)] == left


def compute_canonical_repo_relative_path(relative: str) -> str | None:
    """Return canonical repository-relative POSIX path, or None if impossible.

    Canonical form:
    - repository-relative (no absolute / drive prefix)
    - POSIX '/' separators only (no backslash)
    - no '.' or '..' segments
    - no empty segments (no '//', no trailing '/')
    - no leading './'
    """
    if not isinstance(relative, str) or relative == "":
        return None
    if "\\" in relative:
        return None
    if relative.startswith("/") or re.match(r"^[A-Za-z]:[\\/]", relative):
        return None
    if relative.startswith("./"):
        # Leading ./ is non-canonical; caller compares input to canonical.
        stripped = relative[2:]
        if stripped == "" or stripped.startswith("/"):
            return None
        inner = compute_canonical_repo_relative_path(stripped)
        return inner
    parts = relative.split("/")
    canonical_parts: list[str] = []
    for part in parts:
        if part == "":
            # Duplicate separators or trailing slash → drop for canonical form.
            continue
        if part == ".":
            continue
        if part == "..":
            return None
        canonical_parts.append(part)
    if not canonical_parts:
        return None
    return "/".join(canonical_parts)


def resolve_repo_path(
    relative: Any,
    diagnostics: list[Diagnostic],
    entry_display: str,
    field_label: str,
    repo_root: Path,
) -> Path | None:
    """Validate a policy-set path and return a safe resolved Path, or None.

    On any failure a diagnostic is recorded and None is returned. Callers MUST
    use only the returned Path for subsequent filesystem operations — never the
    original relative string after a failure.
    """
    if not isinstance(relative, str) or not relative.strip():
        diagnostics.append(
            Diagnostic(entry_display, f"{field_label} must be a non-empty string")
        )
        return None

    if relative.startswith("/") or re.match(r"^[A-Za-z]:[\\/]", relative):
        diagnostics.append(
            Diagnostic(
                entry_display,
                f"{field_label} must be repository-relative; absolute path rejected: "
                f"{relative!r}",
            )
        )
        return None

    if "\\" in relative:
        diagnostics.append(
            Diagnostic(
                entry_display,
                f"{field_label} must use POSIX '/' separators; backslash rejected: "
                f"{relative!r}",
            )
        )
        return None

    posix = PurePosixPath(relative)
    if ".." in posix.parts:
        diagnostics.append(
            Diagnostic(
                entry_display,
                f"{field_label} must not contain '..' path segments: {relative!r}",
            )
        )
        return None

    if posix.is_absolute():
        diagnostics.append(
            Diagnostic(
                entry_display,
                f"{field_label} must be repository-relative; absolute path rejected: "
                f"{relative!r}",
            )
        )
        return None

    canonical = compute_canonical_repo_relative_path(relative)
    if canonical is None:
        diagnostics.append(
            Diagnostic(
                entry_display,
                f"{field_label} is not a concrete repository-relative path: "
                f"{relative!r}",
            )
        )
        return None

    if relative != canonical:
        diagnostics.append(
            Diagnostic(
                entry_display,
                f"{field_label} must be canonical repository-relative POSIX path; "
                f"got {relative!r}, expected {canonical!r}",
            )
        )
        return None

    repo_resolved = repo_root.resolve()
    resolved = (repo_resolved.joinpath(*canonical.split("/"))).resolve()
    try:
        resolved.relative_to(repo_resolved)
    except ValueError:
        diagnostics.append(
            Diagnostic(
                entry_display,
                f"{field_label} escapes repository root after resolve "
                f"(symlink or path escape): {relative!r}",
            )
        )
        return None

    return resolved


def read_text_file(
    path: Path,
    diagnostics: list[Diagnostic],
    repo_root: Path,
    *,
    label: str = "file",
) -> str | None:
    display = rel_path(repo_root, path)
    try:
        return path.read_text(encoding="utf-8")
    except UnicodeDecodeError as exc:
        diagnostics.append(
            Diagnostic(
                display,
                f"invalid UTF-8 in {label}: {exc.reason} at byte offset {exc.start}",
            )
        )
        return None
    except OSError as exc:
        diagnostics.append(Diagnostic(display, f"cannot read {label}: {exc}"))
        return None


def load_json(path: Path, diagnostics: list[Diagnostic], repo_root: Path) -> Any | None:
    display = rel_path(repo_root, path)
    text = read_text_file(path, diagnostics, repo_root, label="JSON file")
    if text is None:
        return None
    try:
        return json.loads(text)
    except json.JSONDecodeError as exc:
        diagnostics.append(
            Diagnostic(
                display,
                f"malformed JSON at line {exc.lineno} column {exc.colno}: {exc.msg}",
            )
        )
        return None
    except UnicodeDecodeError as exc:
        # json.loads on str should not raise this; keep as diagnostic safety net.
        diagnostics.append(
            Diagnostic(
                display,
                f"invalid UTF-8 while parsing JSON: {exc.reason}",
            )
        )
        return None


def extract_rule_ids(markdown: str) -> list[str]:
    return RULE_HEADING_RE.findall(markdown)


def collect_rule_ids(
    agent_dir: Path,
    policy_set: dict[str, Any],
    diagnostics: list[Diagnostic],
    repo_root: Path,
) -> dict[str, str]:
    """Return mapping rule_id -> policy path (repository-relative)."""
    rule_owners: dict[str, str] = {}
    seen_prefixes: dict[str, str] = {}
    seen_policy_ids: dict[str, str] = {}

    policies = policy_set.get("policies")
    if not isinstance(policies, list) or not policies:
        diagnostics.append(
            Diagnostic(
                rel_path(repo_root, agent_dir / "policy-set.json"),
                "policies must be a non-empty array",
            )
        )
        return rule_owners

    entry_path = rel_path(repo_root, agent_dir / "policy-set.json")
    for index, policy in enumerate(policies):
        if not isinstance(policy, dict):
            diagnostics.append(
                Diagnostic(entry_path, f"policies[{index}] must be an object")
            )
            continue

        policy_id = policy.get("id")
        prefix = policy.get("rule_id_prefix")
        relative = policy.get("path")
        if not isinstance(policy_id, str) or not policy_id:
            diagnostics.append(
                Diagnostic(entry_path, f"policies[{index}].id must be a non-empty string")
            )
            continue
        if policy_id in seen_policy_ids:
            diagnostics.append(
                Diagnostic(
                    entry_path,
                    f"duplicate policy id {policy_id!r} "
                    f"(also at {seen_policy_ids[policy_id]})",
                )
            )
        else:
            seen_policy_ids[policy_id] = f"policies[{index}]"

        if not isinstance(prefix, str) or not prefix:
            diagnostics.append(
                Diagnostic(
                    entry_path,
                    f"policies[{index}].rule_id_prefix must be a non-empty string",
                )
            )
            continue
        if prefix in seen_prefixes:
            diagnostics.append(
                Diagnostic(
                    entry_path,
                    f"duplicate rule_id_prefix {prefix!r} "
                    f"(also used by policy {seen_prefixes[prefix]!r})",
                )
            )
        else:
            seen_prefixes[prefix] = policy_id

        # Path policy already enforced in ensure_paths_exist; do not re-diagnose.
        policy_file = try_resolve_repo_path(relative, repo_root)
        if policy_file is None:
            continue

        display = rel_path(repo_root, policy_file)
        if not policy_file.is_file():
            continue

        text = read_text_file(
            policy_file, diagnostics, repo_root, label="policy markdown"
        )
        if text is None:
            continue
        rule_ids = extract_rule_ids(text)
        if not rule_ids:
            diagnostics.append(
                Diagnostic(display, "no rule IDs found (expected ### RV-…-NNN headings)")
            )
        for rule_id in rule_ids:
            if not rule_id.startswith(prefix + "-"):
                diagnostics.append(
                    Diagnostic(
                        display,
                        f"rule ID {rule_id} does not match policy prefix {prefix}",
                    )
                )
            if rule_id in rule_owners:
                diagnostics.append(
                    Diagnostic(
                        display,
                        f"duplicate rule ID {rule_id} "
                        f"(also defined in {rule_owners[rule_id]})",
                    )
                )
            else:
                rule_owners[rule_id] = display

    return rule_owners


def ensure_paths_exist(
    repo_root: Path,
    agent_dir: Path,
    policy_set: dict[str, Any],
    diagnostics: list[Diagnostic],
) -> None:
    entry = rel_path(repo_root, agent_dir / "policy-set.json")

    def check_list(key: str, path_key: str = "path") -> None:
        items = policy_set.get(key)
        if not isinstance(items, list):
            diagnostics.append(Diagnostic(entry, f"{key} must be an array"))
            return
        seen_ids: dict[str, int] = {}
        for index, item in enumerate(items):
            if not isinstance(item, dict):
                diagnostics.append(Diagnostic(entry, f"{key}[{index}] must be an object"))
                continue

            item_id = item.get("id")
            if isinstance(item_id, str) and item_id:
                if item_id in seen_ids:
                    diagnostics.append(
                        Diagnostic(
                            entry,
                            f"duplicate id {item_id!r} in {key} "
                            f"(also at {key}[{seen_ids[item_id]}])",
                        )
                    )
                else:
                    seen_ids[item_id] = index
            elif key in SOURCE_LIST_KEYS or key in {"policies", "schemas", "examples"}:
                diagnostics.append(
                    Diagnostic(
                        entry,
                        f"{key}[{index}].id must be a non-empty string",
                    )
                )

            target = resolve_repo_path(
                item.get(path_key),
                diagnostics,
                entry,
                f"{key}[{index}].{path_key}",
                repo_root,
            )
            if target is None:
                continue

            if not target.exists():
                diagnostics.append(
                    Diagnostic(
                        entry,
                        f"missing path from {key}: {rel_path(repo_root, target)}",
                    )
                )

    check_list("policies")
    check_list("schemas")
    check_list("examples")
    for key in SOURCE_LIST_KEYS:
        check_list(key)

    validate_source_class_separation(policy_set, diagnostics, entry, repo_root)


def _safe_source_path_for_class_check(
    relative: Any,
    repo_root: Path,
) -> str | None:
    """Return canonical relative path when resolve_repo_path would succeed."""
    probe: list[Diagnostic] = []
    resolved = resolve_repo_path(
        relative, probe, "policy-set.json", "path", repo_root
    )
    if resolved is None:
        return None
    return rel_path(repo_root, resolved)


def validate_source_class_separation(
    policy_set: dict[str, Any],
    diagnostics: list[Diagnostic],
    entry: str,
    repo_root: Path,
) -> None:
    class_paths: dict[str, set[str]] = {}
    for key in SOURCE_LIST_KEYS:
        items = policy_set.get(key)
        paths: set[str] = set()
        if isinstance(items, list):
            for item in items:
                if not isinstance(item, dict):
                    continue
                normalized = _safe_source_path_for_class_check(item.get("path"), repo_root)
                if normalized is None:
                    continue
                paths.add(normalized)
        class_paths[key] = paths

    authoritative = class_paths.get("authoritative_sources", set())
    derived = class_paths.get("derived_artifacts", set())

    for path in sorted(authoritative & derived):
        diagnostics.append(
            Diagnostic(
                entry,
                "path may not appear in both authoritative_sources and "
                f"derived_artifacts: {path}",
            )
        )

    for auth in sorted(authoritative):
        for der in sorted(derived):
            if is_path_ancestor(auth, der):
                diagnostics.append(
                    Diagnostic(
                        entry,
                        "authoritative_sources path must not be a parent of a "
                        f"derived_artifacts path: {auth} is parent of {der}",
                    )
                )
            if is_path_ancestor(der, auth):
                diagnostics.append(
                    Diagnostic(
                        entry,
                        "derived_artifacts path must not be a parent of an "
                        f"authoritative_sources path: {der} is parent of {auth}",
                    )
                )


def validate_command_evidence(
    commands: list[Any],
    diagnostics: list[Diagnostic],
    display: str,
    field_name: str,
) -> None:
    for index, command in enumerate(commands):
        if not isinstance(command, dict):
            diagnostics.append(
                Diagnostic(display, f"{field_name}[{index}] must be an object")
            )
            continue
        status = command.get("status")
        exit_code = command.get("exit_code")
        output_ref = command.get("output_ref")
        notes = command.get("notes")
        label = command.get("command", f"#{index}")

        if "required" not in command:
            diagnostics.append(
                Diagnostic(
                    display,
                    f"{field_name}[{index}] missing required boolean field 'required'",
                )
            )
        elif not isinstance(command.get("required"), bool):
            diagnostics.append(
                Diagnostic(
                    display,
                    f"{field_name}[{index}] field 'required' must be a boolean",
                )
            )

        if status == "passed":
            if not isinstance(exit_code, int):
                diagnostics.append(
                    Diagnostic(
                        display,
                        f"{field_name} entry {label!r} has status passed but "
                        f"exit_code is not an integer",
                    )
                )
            elif exit_code != 0:
                diagnostics.append(
                    Diagnostic(
                        display,
                        f"{field_name} entry {label!r} has status passed but "
                        f"exit_code {exit_code} is non-zero",
                    )
                )
            if not isinstance(output_ref, str) or not output_ref.strip():
                diagnostics.append(
                    Diagnostic(
                        display,
                        f"{field_name} entry {label!r} has status passed but "
                        f"output_ref must be a non-empty string",
                    )
                )
        elif status == "failed":
            if not isinstance(exit_code, int):
                diagnostics.append(
                    Diagnostic(
                        display,
                        f"{field_name} entry {label!r} has status failed but "
                        f"exit_code is not an integer",
                    )
                )
            elif exit_code == 0:
                diagnostics.append(
                    Diagnostic(
                        display,
                        f"{field_name} entry {label!r} has status failed but "
                        f"exit_code is 0",
                    )
                )
            if not isinstance(output_ref, str) or not output_ref.strip():
                diagnostics.append(
                    Diagnostic(
                        display,
                        f"{field_name} entry {label!r} has status failed but "
                        f"output_ref must be a non-empty string",
                    )
                )
        elif status == "not_run":
            if exit_code is not None:
                diagnostics.append(
                    Diagnostic(
                        display,
                        f"{field_name} entry {label!r} has status not_run but "
                        f"exit_code must be null",
                    )
                )
            if output_ref is not None:
                diagnostics.append(
                    Diagnostic(
                        display,
                        f"{field_name} entry {label!r} has status not_run but "
                        f"output_ref must be null",
                    )
                )
            if not isinstance(notes, str) or not notes.strip():
                diagnostics.append(
                    Diagnostic(
                        display,
                        f"{field_name} entry {label!r} has status not_run but "
                        f"notes must be a non-empty explanation",
                    )
                )


def try_resolve_repo_path(relative: Any, repo_root: Path) -> Path | None:
    """Resolve without emitting diagnostics (for re-use after ensure_paths_exist)."""
    probe: list[Diagnostic] = []
    return resolve_repo_path(relative, probe, "policy-set.json", "path", repo_root)


def validate_required_command_terminal_success(
    commands: list[Any],
    diagnostics: list[Diagnostic],
    display: str,
    field_name: str,
    context_label: str,
) -> None:
    """Require non-empty evidence with at least one required:true, all passed."""
    if len(commands) < 1:
        diagnostics.append(
            Diagnostic(
                display,
                f"{context_label} requires {field_name} to contain at least one "
                "command",
            )
        )
        return

    required_indexes: list[int] = []
    for index, command in enumerate(commands):
        if not isinstance(command, dict):
            continue
        # Absence / non-boolean already diagnosed in validate_command_evidence.
        if command.get("required") is True:
            required_indexes.append(index)

    if not required_indexes:
        diagnostics.append(
            Diagnostic(
                display,
                f"{context_label} requires at least one {field_name} entry with "
                "required: true",
            )
        )
        return

    for index in required_indexes:
        command = commands[index]
        assert isinstance(command, dict)
        cmd_status = command.get("status")
        if cmd_status == "failed":
            diagnostics.append(
                Diagnostic(
                    display,
                    f"{context_label} forbids required "
                    f"{field_name}[{index}] with status 'failed'",
                )
            )
        elif cmd_status == "not_run":
            diagnostics.append(
                Diagnostic(
                    display,
                    f"{context_label} forbids required "
                    f"{field_name}[{index}] with status 'not_run'",
                )
            )
        elif cmd_status != "passed":
            diagnostics.append(
                Diagnostic(
                    display,
                    f"{context_label} requires required {field_name}[{index}] "
                    f"to have status 'passed' (got {cmd_status!r})",
                )
            )


def validate_git_block(
    git_block: Any,
    diagnostics: list[Diagnostic],
    display: str,
) -> None:
    if not isinstance(git_block, dict):
        diagnostics.append(Diagnostic(display, "git must be an object"))
        return
    created = git_block.get("commit_created")
    sha = git_block.get("commit_sha")
    if created is True:
        if not isinstance(sha, str) or not sha.strip():
            diagnostics.append(
                Diagnostic(
                    display,
                    "git.commit_created is true but commit_sha is missing or empty",
                )
            )
    elif created is False:
        if sha not in (None, ""):
            diagnostics.append(
                Diagnostic(
                    display,
                    "git.commit_created is false but commit_sha is present",
                )
            )


def mapping_is_required(mapping: dict[str, Any]) -> bool:
    required = mapping.get("required")
    if required is None:
        return True
    return required is True


def validate_implementation_report(
    data: dict[str, Any],
    diagnostics: list[Diagnostic],
    display: str,
    known_rule_ids: set[str],
) -> None:
    schema_version = data.get("schema_version")
    if schema_version != SUPPORTED_SCHEMA_VERSION:
        diagnostics.append(
            Diagnostic(
                display,
                f"unsupported schema_version {schema_version!r}; "
                f"expected {SUPPORTED_SCHEMA_VERSION!r}",
            )
        )

    status = data.get("status")
    if status not in {"completed", "blocked"}:
        diagnostics.append(Diagnostic(display, f"invalid status {status!r}"))

    blockers = data.get("blockers")
    commands = data.get("commands")
    mappings = data.get("requirement_mapping")
    git_block = data.get("git")

    if isinstance(blockers, list):
        for index, blocker in enumerate(blockers):
            if not isinstance(blocker, dict):
                continue
            rule_id = blocker.get("rule_id")
            if isinstance(rule_id, str) and rule_id and rule_id not in known_rule_ids:
                diagnostics.append(
                    Diagnostic(
                        display,
                        f"blockers[{index}].rule_id {rule_id!r} is not a known rule ID",
                    )
                )
    else:
        diagnostics.append(Diagnostic(display, "blockers must be an array"))
        blockers = []

    if isinstance(commands, list):
        validate_command_evidence(commands, diagnostics, display, "commands")
    else:
        diagnostics.append(Diagnostic(display, "commands must be an array"))
        commands = []

    if not isinstance(mappings, list):
        diagnostics.append(Diagnostic(display, "requirement_mapping must be an array"))
        mappings = []

    validate_git_block(git_block, diagnostics, display)

    if status == "completed":
        if isinstance(blockers, list) and len(blockers) > 0:
            diagnostics.append(
                Diagnostic(
                    display,
                    "status completed requires blockers to be empty",
                )
            )
        validate_required_command_terminal_success(
            commands,
            diagnostics,
            display,
            "commands",
            "status completed",
        )
        for index, mapping in enumerate(mappings):
            if not isinstance(mapping, dict):
                continue
            satisfaction = mapping.get("satisfaction")
            if satisfaction == "blocked":
                diagnostics.append(
                    Diagnostic(
                        display,
                        "status completed forbids requirement_mapping["
                        f"{index}] with satisfaction 'blocked'",
                    )
                )
            elif satisfaction == "unsatisfied":
                diagnostics.append(
                    Diagnostic(
                        display,
                        "status completed forbids requirement_mapping["
                        f"{index}] with satisfaction 'unsatisfied'",
                    )
                )
            elif satisfaction == "partial" and mapping_is_required(mapping):
                diagnostics.append(
                    Diagnostic(
                        display,
                        "status completed forbids required requirement_mapping["
                        f"{index}] with satisfaction 'partial'",
                    )
                )

    if status == "blocked":
        if not isinstance(blockers, list) or len(blockers) < 1:
            diagnostics.append(
                Diagnostic(
                    display,
                    "status blocked requires at least one blockers entry",
                )
            )
        # Non-empty blockers documents the external/prerequisite/environment cause.
        # Examples also record a blocked required gate or requirement when applicable.
        if isinstance(git_block, dict) and git_block.get("commit_created") is not False:
            diagnostics.append(
                Diagnostic(
                    display,
                    "status blocked requires git.commit_created to remain false",
                )
            )


def finding_is_blocking(finding: dict[str, Any]) -> bool:
    return bool(finding.get("blocking"))


def validate_review_result(
    data: dict[str, Any],
    diagnostics: list[Diagnostic],
    display: str,
    known_rule_ids: set[str],
    expected_policy_version: str | None,
) -> None:
    schema_version = data.get("schema_version")
    if schema_version != SUPPORTED_SCHEMA_VERSION:
        diagnostics.append(
            Diagnostic(
                display,
                f"unsupported schema_version {schema_version!r}; "
                f"expected {SUPPORTED_SCHEMA_VERSION!r}",
            )
        )

    policy_version = data.get("policy_version")
    if not isinstance(policy_version, str) or not policy_version:
        diagnostics.append(Diagnostic(display, "policy_version must be a non-empty string"))
    else:
        if not SEMVER_RE.match(policy_version):
            diagnostics.append(
                Diagnostic(
                    display,
                    f"policy_version {policy_version!r} is not SemVer-compatible",
                )
            )
        if (
            expected_policy_version is not None
            and policy_version != expected_policy_version
        ):
            diagnostics.append(
                Diagnostic(
                    display,
                    "policy_version mismatch: expected "
                    f"{expected_policy_version!r} from policy-set.json, "
                    f"got {policy_version!r}",
                )
            )

    verdict = data.get("verdict")
    if verdict not in {"accepted", "changes_required", "blocked"}:
        diagnostics.append(Diagnostic(display, f"invalid verdict {verdict!r}"))

    findings = data.get("findings")
    if not isinstance(findings, list):
        diagnostics.append(Diagnostic(display, "findings must be an array"))
        findings = []

    scope_violations = data.get("scope_violations")
    if not isinstance(scope_violations, list):
        diagnostics.append(Diagnostic(display, "scope_violations must be an array"))
        scope_violations = []

    commands_reviewed = data.get("commands_reviewed")
    if not isinstance(commands_reviewed, list):
        diagnostics.append(Diagnostic(display, "commands_reviewed must be an array"))
        commands_reviewed = []
    else:
        validate_command_evidence(
            commands_reviewed, diagnostics, display, "commands_reviewed"
        )

    external_blockers = data.get("external_blockers")
    if external_blockers is None:
        external_blockers = []
    elif not isinstance(external_blockers, list):
        diagnostics.append(Diagnostic(display, "external_blockers must be an array"))
        external_blockers = []

    blocking_findings = []
    for index, finding in enumerate(findings):
        if not isinstance(finding, dict):
            diagnostics.append(
                Diagnostic(display, f"findings[{index}] must be an object")
            )
            continue
        rule_id = finding.get("rule_id")
        if not isinstance(rule_id, str) or not RULE_ID_RE.match(rule_id):
            diagnostics.append(
                Diagnostic(
                    display,
                    f"findings[{index}].rule_id is missing or malformed",
                )
            )
        elif rule_id not in known_rule_ids:
            diagnostics.append(
                Diagnostic(
                    display,
                    f"findings[{index}].rule_id {rule_id!r} is not a known rule ID",
                )
            )

        severity = finding.get("severity")
        blocking = finding.get("blocking")
        if severity in BLOCKING_SEVERITIES and blocking is not True:
            diagnostics.append(
                Diagnostic(
                    display,
                    f"findings[{index}] severity {severity!r} requires blocking: true",
                )
            )
        if severity in NON_BLOCKING_SEVERITIES and blocking is not False:
            diagnostics.append(
                Diagnostic(
                    display,
                    f"findings[{index}] severity {severity!r} requires blocking: false",
                )
            )
        if finding_is_blocking(finding):
            blocking_findings.append(finding)

    for index, blocker in enumerate(external_blockers):
        if not isinstance(blocker, dict):
            diagnostics.append(
                Diagnostic(display, f"external_blockers[{index}] must be an object")
            )
            continue
        for field in ("description", "category", "rule_id"):
            value = blocker.get(field)
            if not isinstance(value, str) or not value.strip():
                diagnostics.append(
                    Diagnostic(
                        display,
                        f"external_blockers[{index}].{field} must be a non-empty string",
                    )
                )
        rule_id = blocker.get("rule_id")
        if isinstance(rule_id, str) and rule_id and rule_id not in known_rule_ids:
            diagnostics.append(
                Diagnostic(
                    display,
                    f"external_blockers[{index}].rule_id {rule_id!r} "
                    "is not a known rule ID",
                )
            )

    if verdict == "accepted":
        if blocking_findings:
            diagnostics.append(
                Diagnostic(
                    display,
                    "verdict accepted must not contain blocking findings",
                )
            )
        if scope_violations:
            diagnostics.append(
                Diagnostic(
                    display,
                    "verdict accepted must not contain scope_violations",
                )
            )
        if external_blockers:
            diagnostics.append(
                Diagnostic(
                    display,
                    "verdict accepted must not contain external_blockers",
                )
            )
        validate_required_command_terminal_success(
            commands_reviewed,
            diagnostics,
            display,
            "commands_reviewed",
            "verdict accepted",
        )

    if verdict == "changes_required":
        if not blocking_findings:
            diagnostics.append(
                Diagnostic(
                    display,
                    "verdict changes_required requires at least one blocking finding",
                )
            )
        if external_blockers:
            diagnostics.append(
                Diagnostic(
                    display,
                    "verdict changes_required must not contain external_blockers",
                )
            )

    if verdict == "blocked":
        if not external_blockers:
            diagnostics.append(
                Diagnostic(
                    display,
                    "verdict blocked requires a non-empty external_blockers array",
                )
            )

    for index, violation in enumerate(scope_violations):
        if not isinstance(violation, dict):
            continue
        rule_id = violation.get("rule_id")
        if isinstance(rule_id, str) and rule_id and rule_id not in known_rule_ids:
            diagnostics.append(
                Diagnostic(
                    display,
                    f"scope_violations[{index}].rule_id {rule_id!r} "
                    "is not a known rule ID",
                )
            )


def validate_example_expectations(
    example_meta: dict[str, Any],
    data: dict[str, Any],
    diagnostics: list[Diagnostic],
    display: str,
    schema_id: str | None,
) -> None:
    if schema_id == "implementation-report":
        expected = example_meta.get("expected_status")
        if expected is not None and data.get("status") != expected:
            diagnostics.append(
                Diagnostic(
                    display,
                    f"example status {data.get('status')!r} does not match "
                    f"expected_status {expected!r}",
                )
            )
    elif schema_id == "review-result":
        expected = example_meta.get("expected_verdict")
        if expected is not None and data.get("verdict") != expected:
            diagnostics.append(
                Diagnostic(
                    display,
                    f"example verdict {data.get('verdict')!r} does not match "
                    f"expected_verdict {expected!r}",
                )
            )


def validate_schema_declarations(
    repo_root: Path,
    policy_set: dict[str, Any],
    diagnostics: list[Diagnostic],
) -> None:
    schemas = policy_set.get("schemas")
    if not isinstance(schemas, list):
        return
    for schema in schemas:
        if not isinstance(schema, dict):
            continue
        # Path policy already enforced in ensure_paths_exist; never read rejected paths.
        path = try_resolve_repo_path(schema.get("path"), repo_root)
        if path is None or not path.is_file():
            continue
        data = load_json(path, diagnostics, repo_root)
        if not isinstance(data, dict):
            continue
        draft = data.get("$schema")
        if draft != "https://json-schema.org/draft/2020-12/schema":
            diagnostics.append(
                Diagnostic(
                    rel_path(repo_root, path),
                    "schema must declare JSON Schema Draft 2020-12 via $schema",
                )
            )


def verify_agent_dir(agent_dir: Path, repo_root: Path | None = None) -> list[Diagnostic]:
    agent_dir = agent_dir.resolve()
    if repo_root is None:
        repo_root = agent_dir.parent
        try:
            real_root = find_repo_root(Path(__file__).resolve().parent)
            if agent_dir == (real_root / ".agent").resolve():
                repo_root = real_root
        except SystemExit:
            pass
    else:
        repo_root = repo_root.resolve()

    diagnostics: list[Diagnostic] = []
    policy_set_path = agent_dir / "policy-set.json"
    if not policy_set_path.is_file():
        diagnostics.append(
            Diagnostic(
                rel_path(repo_root, policy_set_path),
                "policy-set.json is missing",
            )
        )
        return sort_diagnostics(diagnostics)

    policy_set = load_json(policy_set_path, diagnostics, repo_root)
    if not isinstance(policy_set, dict):
        if not diagnostics:
            diagnostics.append(
                Diagnostic(
                    rel_path(repo_root, policy_set_path),
                    "policy-set.json must contain a JSON object",
                )
            )
        return sort_diagnostics(diagnostics)

    policy_set_display = rel_path(repo_root, policy_set_path)

    for field in (
        "schema_version",
        "policy_version",
        "policies",
        "schemas",
        "examples",
        *SOURCE_LIST_KEYS,
    ):
        if field not in policy_set:
            diagnostics.append(
                Diagnostic(
                    policy_set_display,
                    f"missing required field {field!r}",
                )
            )

    if policy_set.get("schema_version") != SUPPORTED_SCHEMA_VERSION:
        diagnostics.append(
            Diagnostic(
                policy_set_display,
                f"unsupported schema_version {policy_set.get('schema_version')!r}; "
                f"expected {SUPPORTED_SCHEMA_VERSION!r}",
            )
        )

    expected_policy_version = policy_set.get("policy_version")
    if not isinstance(expected_policy_version, str) or not expected_policy_version:
        diagnostics.append(
            Diagnostic(
                policy_set_display,
                "policy_version must be a non-empty string",
            )
        )
        expected_policy_version = None
    elif not SEMVER_RE.match(expected_policy_version):
        diagnostics.append(
            Diagnostic(
                policy_set_display,
                f"policy_version {expected_policy_version!r} is not SemVer-compatible",
            )
        )

    ensure_paths_exist(repo_root, agent_dir, policy_set, diagnostics)
    rule_owners = collect_rule_ids(agent_dir, policy_set, diagnostics, repo_root)
    known_rule_ids = set(rule_owners)

    validate_schema_declarations(repo_root, policy_set, diagnostics)

    examples = policy_set.get("examples")
    if isinstance(examples, list):
        for index, example in enumerate(examples):
            if not isinstance(example, dict):
                diagnostics.append(
                    Diagnostic(
                        policy_set_display,
                        f"examples[{index}] must be an object",
                    )
                )
                continue
            # Path policy already enforced in ensure_paths_exist; never read rejected paths.
            path = try_resolve_repo_path(example.get("path"), repo_root)
            if path is None or not path.is_file():
                continue
            display = rel_path(repo_root, path)
            data = load_json(path, diagnostics, repo_root)
            if not isinstance(data, dict):
                continue

            schema_id = example.get("schema_id")
            if not isinstance(schema_id, str):
                if "implementation-report" in display:
                    schema_id = "implementation-report"
                elif "review-result" in display:
                    schema_id = "review-result"
                else:
                    schema_id = None

            validate_example_expectations(
                example, data, diagnostics, display, schema_id
            )

            if schema_id == "implementation-report":
                validate_implementation_report(
                    data, diagnostics, display, known_rule_ids
                )
            elif schema_id == "review-result":
                validate_review_result(
                    data,
                    diagnostics,
                    display,
                    known_rule_ids,
                    expected_policy_version,
                )

            for key in ("deviations", "blockers", "residual_risks"):
                items = data.get(key)
                if not isinstance(items, list):
                    continue
                for item_index, item in enumerate(items):
                    if not isinstance(item, dict):
                        continue
                    rule_id = item.get("rule_id")
                    if (
                        isinstance(rule_id, str)
                        and rule_id
                        and rule_id not in known_rule_ids
                    ):
                        diagnostics.append(
                            Diagnostic(
                                display,
                                f"{key}[{item_index}].rule_id {rule_id!r} "
                                "is not a known rule ID",
                            )
                        )

    return sort_diagnostics(diagnostics)


def sort_diagnostics(diagnostics: list[Diagnostic]) -> list[Diagnostic]:
    return sorted(diagnostics, key=lambda item: (item.path, item.message))


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        description="Verify the .agent/ policy package invariants."
    )
    parser.add_argument(
        "--agent-dir",
        type=Path,
        default=None,
        help="Path to a .agent directory (default: <repo>/.agent)",
    )
    parser.add_argument(
        "--repo-root",
        type=Path,
        default=None,
        help="Repository root used to resolve policy-set paths "
        "(default: parent of --agent-dir, or detected repo root)",
    )
    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)

    script_dir = Path(__file__).resolve().parent
    detected_root = find_repo_root(script_dir)

    if args.agent_dir is None:
        agent_dir = detected_root / ".agent"
        repo_root = detected_root
    else:
        agent_dir = args.agent_dir.resolve()
        repo_root = args.repo_root.resolve() if args.repo_root else agent_dir.parent

    diagnostics = verify_agent_dir(agent_dir, repo_root=repo_root)
    if diagnostics:
        for item in diagnostics:
            print(item.format(), file=sys.stderr)
        print(
            f"verify-agent-policies: FAIL ({len(diagnostics)} issue(s))",
            file=sys.stderr,
        )
        return 1

    print("verify-agent-policies: PASS")
    return 0


if __name__ == "__main__":
    sys.exit(main())
