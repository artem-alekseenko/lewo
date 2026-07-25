#!/usr/bin/env python3
"""Shared constants and helpers for language-profile-onboarding task tooling."""

from __future__ import annotations

import errno
import os
import re
import stat
import sys
import tempfile
from dataclasses import dataclass
from pathlib import Path


FEATURE_DIR = Path("specs/001-language-profile-onboarding")
TASKS_DIR = FEATURE_DIR / "tasks"
MANIFEST = TASKS_DIR / "manifest.txt"
GENERATED = FEATURE_DIR / "tasks.generated.md"
COMPACT_TASKS = FEATURE_DIR / "tasks.md"
TOTAL_TASKS = 332
PHASE_COUNT = 26

PHASE_FILES: dict[int, str] = {
    1: "phase-01-repository-skeleton.md",
    2: "phase-02-dependency-gates.md",
    3: "phase-03-test-package-and-filter-registry.md",
    4: "phase-04-typespec-contract-validation.md",
    5: "phase-05-module-layers-and-architecture.md",
    6: "phase-06-runtime-building-blocks.md",
    7: "phase-07-postgresql-migrations-and-roles.md",
    8: "phase-08-language-catalogue-bootstrap.md",
    9: "phase-09-firebase-verification.md",
    10: "phase-10-identity-persistence.md",
    11: "phase-11-identity-use-cases.md",
    12: "phase-12-language-profile-mutation.md",
    13: "phase-13-guided-baseline-workflow.md",
    14: "phase-14-experiment-extension.md",
    15: "phase-15-event-ingestion-and-exposure.md",
    16: "phase-16-outbox-and-experiment-decisions.md",
    17: "phase-17-web-token-provider.md",
    18: "phase-18-vue-application-shell.md",
    19: "phase-19-offline-store-and-service-worker.md",
    20: "phase-20-accessibility-and-localization.md",
    21: "phase-21-event-route-limits.md",
    22: "phase-22-retention-observability-and-composition.md",
    23: "phase-23-container-compose-and-capacity.md",
    24: "phase-24-ci-and-security-scanning.md",
    25: "phase-25-acceptance-evidence.md",
    26: "phase-26-rollout-gates.md",
}

PHASE_FILE_TO_NUMBER = {filename: phase_num for phase_num, filename in PHASE_FILES.items()}

EXPECTED_MANIFEST_ENTRIES: tuple[str, ...] = (
    "overview.md",
    "conventions.md",
    *(PHASE_FILES[number] for number in range(1, PHASE_COUNT + 1)),
    "dependencies.md",
    "traceability.md",
    "summary.md",
)

PHASE_RANGES: dict[int, tuple[int, int]] = {
    1: (1, 13),
    2: (14, 24),
    3: (25, 30),
    4: (31, 34),
    5: (35, 40),
    6: (41, 46),
    7: (47, 53),
    8: (54, 64),
    9: (65, 70),
    10: (71, 82),
    11: (83, 93),
    12: (94, 118),
    13: (119, 146),
    14: (147, 156),
    15: (157, 168),
    16: (169, 185),
    17: (186, 189),
    18: (190, 224),
    19: (225, 235),
    20: (236, 245),
    21: (246, 249),
    22: (250, 283),
    23: (284, 297),
    24: (298, 306),
    25: (307, 324),
    26: (325, 332),
}

QUICKSTART_FILTERS = [
    "contract_",
    "architecture_",
    "auth_",
    "identity_",
    "eligibility_",
    "rate_limit_",
    "profile_domain_",
    "profile_postgres_",
    "profile_concurrency_",
    "operation_replay_",
    "operation_resurrection_",
    "screen_document_",
    "offline_sync_",
    "analytics_delivery_fault_",
    "experiment_assignment_",
    "exposure_timing_",
    "onboarding_event_idempotency_",
    "experiment_analysis_",
    "observability_",
    "fault_injection_",
    "owner_export_",
    "retention_",
    "deletion_contribution_",
]

TASK_LINE = re.compile(
    r"^- \[(?P<status>[ x])\] "
    r"T(?P<num>\d{3})"
    r"(?: (?P<parallel>\[P\]))?"
    r"(?: (?P<story>\[US[1-5]\]))?"
    r" "
)
DEPENDS = re.compile(r"\(depends:\s*([^)]+)\)")
PHASE_HEADER = re.compile(r"^## Phase (\d+):")
STORY_COUNTS = {"US1": 44, "US2": 3, "US3": 89, "US4": 15, "US5": 15}

STATUS_ROW = re.compile(r"^\| (?P<label>[^|]+?) \| (?P<value>[^|]+?) \|$")

# New generated documents use a normal non-executable repository file mode.
DEFAULT_NEW_FILE_MODE = 0o644


@dataclass(frozen=True)
class RepoPaths:
    repo_root: Path
    feature_dir: Path
    tasks_dir: Path
    manifest_path: Path
    generated_path: Path
    compact_tasks_path: Path


@dataclass(frozen=True)
class TaskStatusSnapshot:
    total: int
    completed_count: int
    incomplete_count: int
    completed_phases: str
    active_phase: str
    next_incomplete_task: str


def fail(message: str) -> None:
    print(f"error: {message}", file=sys.stderr)
    raise SystemExit(1)


def find_repo_root(start: Path) -> Path:
    current = start.resolve()
    for candidate in (current, *current.parents):
        if (candidate / ".git").exists() and (candidate / FEATURE_DIR).exists():
            return candidate
    fail("could not locate repository root")


def resolve_repo_paths(repo_root: Path) -> RepoPaths:
    return RepoPaths(
        repo_root=repo_root,
        feature_dir=repo_root / FEATURE_DIR,
        tasks_dir=repo_root / TASKS_DIR,
        manifest_path=repo_root / MANIFEST,
        generated_path=repo_root / GENERATED,
        compact_tasks_path=repo_root / COMPACT_TASKS,
    )


def relative_tasks_path(tasks_dir: Path, fragment_path: Path) -> str:
    return fragment_path.resolve().relative_to(tasks_dir.resolve()).as_posix()


def normalize_manifest_relative_path(relative: Path) -> Path:
    parts: list[str] = []
    for part in relative.parts:
        if part == ".":
            continue
        if part == "..":
            fail(f"manifest path escapes tasks directory: {relative.as_posix()!r}")
        parts.append(part)
    if not parts:
        fail("manifest entry must not be empty")
    return Path(*parts)


def physical_file_identity(path: Path) -> tuple[int, int]:
    stat = path.stat()
    return stat.st_dev, stat.st_ino


def repo_relative_path(repo_root: Path, path: Path) -> str:
    return path.relative_to(repo_root).as_posix()


def validate_path_components_without_symlinks(
    repo_root: Path,
    target_path: Path,
    *,
    description: str,
    allow_missing_leaf: bool = False,
) -> None:
    try:
        relative = target_path.relative_to(repo_root)
    except ValueError:
        fail(f"task tooling control path escapes repository root: {description}")

    current = repo_root
    parts = relative.parts
    for index, part in enumerate(parts):
        current = current / part
        is_leaf = index == len(parts) - 1
        if current.is_symlink():
            fail(
                "task tooling control path contains a symlink: "
                f"{repo_relative_path(repo_root, current)}"
            )
        if is_leaf and allow_missing_leaf and not current.exists():
            return
        if not current.exists():
            fail(
                "task tooling control path component missing: "
                f"{repo_relative_path(repo_root, current)}"
            )
        if not is_leaf and not current.is_dir():
            fail(
                "task tooling control path component is not a directory: "
                f"{repo_relative_path(repo_root, current)}"
            )


def validate_control_paths(repo_paths: RepoPaths, *, allow_missing_generated: bool = False) -> None:
    validate_path_components_without_symlinks(
        repo_paths.repo_root,
        repo_paths.feature_dir,
        description="feature directory",
    )
    if not repo_paths.feature_dir.is_dir():
        fail(f"feature directory is not a directory: {FEATURE_DIR}")

    validate_path_components_without_symlinks(
        repo_paths.repo_root,
        repo_paths.tasks_dir,
        description="tasks directory",
    )
    if not repo_paths.tasks_dir.is_dir():
        fail(f"tasks source directory is not a directory: {TASKS_DIR}")

    validate_path_components_without_symlinks(
        repo_paths.repo_root,
        repo_paths.manifest_path,
        description="manifest",
    )
    if not repo_paths.manifest_path.is_file():
        fail(f"manifest not found: {MANIFEST}")

    validate_path_components_without_symlinks(
        repo_paths.repo_root,
        repo_paths.generated_path,
        description="generated document",
        allow_missing_leaf=allow_missing_generated,
    )
    if repo_paths.generated_path.exists():
        if repo_paths.generated_path.is_dir() or not repo_paths.generated_path.is_file():
            fail("generated task document must be a regular file")
    elif not allow_missing_generated:
        fail(f"generated document not found: {GENERATED}")

    validate_path_components_without_symlinks(
        repo_paths.repo_root,
        repo_paths.compact_tasks_path,
        description="compact tasks",
    )
    if not repo_paths.compact_tasks_path.is_file():
        fail(f"compact tasks entry point not found: {COMPACT_TASKS}")


def validate_tasks_dir(tasks_dir: Path, repo_root: Path) -> None:
    validate_path_components_without_symlinks(
        repo_root,
        tasks_dir,
        description="tasks directory",
    )
    if not tasks_dir.is_dir():
        fail(f"tasks source directory is not a directory: {TASKS_DIR}")


def validate_manifest_path(manifest_path: Path, repo_root: Path) -> None:
    validate_path_components_without_symlinks(
        repo_root,
        manifest_path,
        description="manifest",
    )
    if not manifest_path.is_file():
        fail(f"manifest not found: {MANIFEST}")


def validate_generated_path(
    generated_path: Path,
    repo_root: Path,
    *,
    allow_missing: bool = False,
) -> None:
    validate_path_components_without_symlinks(
        repo_root,
        generated_path,
        description="generated document",
        allow_missing_leaf=allow_missing,
    )
    if generated_path.exists():
        if generated_path.is_dir() or not generated_path.is_file():
            fail("generated task document must be a regular file")
    elif not allow_missing:
        fail(f"generated document not found: {GENERATED}")


def verify_manifest_layout(encountered_manifest_entries: list[str]) -> None:
    expected = list(EXPECTED_MANIFEST_ENTRIES)
    for index, expected_entry in enumerate(expected):
        entry_number = index + 1
        if index >= len(encountered_manifest_entries):
            fail(
                f"manifest is incomplete at entry {entry_number}: "
                f"expected {expected_entry!r}"
            )
        actual_entry = encountered_manifest_entries[index]
        if actual_entry != expected_entry:
            fail(
                f"manifest order mismatch at entry {entry_number}: "
                f"expected {expected_entry!r}, found {actual_entry!r}"
            )
    if len(encountered_manifest_entries) > len(expected):
        extra_entry = encountered_manifest_entries[len(expected)]
        fail(
            f"manifest has unexpected entry {len(expected) + 1}: {extra_entry!r}"
        )


def scan_tasks_symlinks(tasks_dir: Path) -> None:
    for dirpath, dirnames, filenames in os.walk(tasks_dir, followlinks=False):
        current = Path(dirpath)
        for name in (*dirnames, *filenames):
            entry = current / name
            if entry.is_symlink():
                relative_name = entry.relative_to(tasks_dir).as_posix()
                fail(f"unexpected symlink under tasks/: tasks/{relative_name}")


def _write_all(fd: int, content: bytes) -> None:
    remaining = memoryview(content)
    while remaining:
        try:
            written = os.write(fd, remaining)
        except InterruptedError:
            continue
        if written <= 0:
            raise OSError("atomic temporary-file write made no progress")
        remaining = remaining[written:]


def _fsync_directory(directory: Path) -> None:
    dir_flags = os.O_RDONLY | getattr(os, "O_DIRECTORY", 0)
    directory_fd = os.open(directory, dir_flags)
    try:
        try:
            os.fsync(directory_fd)
        except OSError as exc:
            unsupported = {
                errno.ENOTSUP,
                errno.EOPNOTSUPP,
                getattr(errno, "ENOIOCTLCMD", None),
                getattr(errno, "EINVAL", None),
            }
            if exc.errno not in unsupported:
                raise
    finally:
        os.close(directory_fd)


def atomic_write_bytes(destination: Path, content: bytes) -> None:
    parent = destination.parent
    if not parent.exists():
        fail(f"generated document parent directory not found: {FEATURE_DIR}")
    if parent.is_symlink():
        fail("generated document parent directory must not be a symlink")
    if not parent.is_dir():
        fail(f"generated document parent is not a directory: {FEATURE_DIR}")

    if destination.is_symlink():
        fail("generated task document must not be a symlink")
    if destination.exists() and not destination.is_file():
        fail("generated task document must be a regular file")

    if destination.exists():
        target_mode = stat.S_IMODE(destination.stat().st_mode)
    else:
        target_mode = DEFAULT_NEW_FILE_MODE

    fd: int | None = None
    temp_path: Path | None = None
    try:
        fd, temp_name = tempfile.mkstemp(
            prefix=".tasks.generated.",
            suffix=".tmp",
            dir=parent,
        )
        temp_path = Path(temp_name)
        _write_all(fd, content)
        os.fchmod(fd, target_mode)
        os.fsync(fd)
        os.close(fd)
        fd = None
        if destination.is_symlink():
            fail("generated task document must not be a symlink")
        if destination.exists() and not destination.is_file():
            fail("generated task document must be a regular file")
        os.replace(temp_path, destination)
        temp_path = None
        _fsync_directory(parent)
    except BaseException:
        if fd is not None:
            os.close(fd)
        if temp_path is not None and temp_path.exists():
            temp_path.unlink()
        raise


def read_manifest(manifest_path: Path, tasks_dir: Path, repo_root: Path) -> list[Path]:
    validate_tasks_dir(tasks_dir, repo_root)
    validate_manifest_path(manifest_path, repo_root)

    resolved_tasks_dir = tasks_dir.resolve()
    entries: list[Path] = []
    encountered_manifest_entries: list[str] = []
    seen_relative_paths: set[Path] = set()
    seen_resolved_paths: set[Path] = set()
    seen_file_identities: set[tuple[int, int]] = set()
    resolved_path_to_entry: dict[Path, str] = {}
    identity_to_entry: dict[tuple[int, int], str] = {}

    for raw_line in manifest_path.read_text(encoding="utf-8").splitlines():
        line = raw_line.strip()
        if not line or line.startswith("#"):
            continue

        relative_path = Path(line)
        if relative_path.is_absolute():
            fail(f"manifest entry must be relative: {line!r}")
        if ".." in relative_path.parts:
            fail(f"manifest path escapes tasks directory: {line!r}")

        normalized_relative = normalize_manifest_relative_path(relative_path)
        if normalized_relative in seen_relative_paths:
            fail(f"duplicate manifest entry after normalization: {line!r}")
        seen_relative_paths.add(normalized_relative)
        encountered_manifest_entries.append(normalized_relative.as_posix())

        candidate = tasks_dir / normalized_relative
        current = tasks_dir
        for part in normalized_relative.parts:
            current = current / part
            if current.is_symlink():
                fail(f"manifest path contains a symlink: {line!r}")

        resolved_candidate = candidate.resolve()
        try:
            resolved_candidate.relative_to(resolved_tasks_dir)
        except ValueError:
            fail(f"manifest path escapes tasks directory: {line!r}")

        if resolved_candidate.is_dir():
            fail(f"manifest entry is a directory, expected regular file: {line!r}")
        if not resolved_candidate.is_file():
            fail(f"manifest entry not found: {line!r}")

        if resolved_candidate in seen_resolved_paths:
            prior_entry = resolved_path_to_entry[resolved_candidate]
            fail(
                "manifest entries resolve to the same source file: "
                f"{prior_entry!r} and {line!r}"
            )
        file_identity = physical_file_identity(resolved_candidate)
        if file_identity in seen_file_identities:
            prior_entry = identity_to_entry[file_identity]
            fail(
                "manifest entries resolve to the same source file: "
                f"{prior_entry!r} and {line!r}"
            )
        seen_resolved_paths.add(resolved_candidate)
        resolved_path_to_entry[resolved_candidate] = line
        seen_file_identities.add(file_identity)
        identity_to_entry[file_identity] = line

        entries.append(resolved_candidate)

    verify_manifest_layout(encountered_manifest_entries)
    return entries


def format_completed_phases(completed_phase_numbers: list[int]) -> str:
    if not completed_phase_numbers:
        return "none"
    if completed_phase_numbers == list(range(1, PHASE_COUNT + 1)):
        return f"1–{PHASE_COUNT}"

    ranges: list[tuple[int, int]] = []
    start = completed_phase_numbers[0]
    previous = start
    for phase_num in completed_phase_numbers[1:]:
        if phase_num == previous + 1:
            previous = phase_num
            continue
        ranges.append((start, previous))
        start = phase_num
        previous = phase_num
    ranges.append((start, previous))

    parts: list[str] = []
    for start, end in ranges:
        if start == end:
            parts.append(str(start))
        else:
            parts.append(f"{start}–{end}")
    return ", ".join(parts)


def compute_task_status(tasks: dict[int, dict]) -> TaskStatusSnapshot:
    completed_count = sum(1 for meta in tasks.values() if meta["status"] == "x")
    incomplete_count = sum(1 for meta in tasks.values() if meta["status"] == " ")
    completed_phase_numbers: list[int] = []

    for phase_num, (start, end) in PHASE_RANGES.items():
        phase_tasks = [tasks[task_id] for task_id in range(start, end + 1)]
        if all(meta["status"] == "x" for meta in phase_tasks):
            completed_phase_numbers.append(phase_num)

    active_phase = "none"
    for phase_num, (start, end) in PHASE_RANGES.items():
        if any(tasks[task_id]["status"] == " " for task_id in range(start, end + 1)):
            active_phase = str(phase_num)
            break

    incomplete_ids = [task_id for task_id, meta in tasks.items() if meta["status"] == " "]
    next_incomplete_task = "none" if not incomplete_ids else f"T{min(incomplete_ids):03d}"

    return TaskStatusSnapshot(
        total=TOTAL_TASKS,
        completed_count=completed_count,
        incomplete_count=incomplete_count,
        completed_phases=format_completed_phases(completed_phase_numbers),
        active_phase=active_phase,
        next_incomplete_task=next_incomplete_task,
    )


def parse_compact_status_table(compact_tasks_path: Path) -> dict[str, str]:
    if not compact_tasks_path.is_file():
        fail(f"compact tasks entry point not found: {COMPACT_TASKS}")

    lines = compact_tasks_path.read_text(encoding="utf-8").splitlines()
    status_section_count = sum(
        1 for line in lines if line.strip() == "## Current status"
    )
    if status_section_count > 1:
        fail("tasks.md contains duplicate status section: '## Current status'")

    in_status_section = False
    parsed: dict[str, str] = {}
    for line in lines:
        if line.strip() == "## Current status":
            in_status_section = True
            continue
        if in_status_section and line.startswith("## "):
            break
        if not in_status_section:
            continue
        match = STATUS_ROW.match(line)
        if not match:
            continue
        label = match.group("label").strip()
        if label in parsed:
            fail(f"tasks.md status table contains duplicate row: {label!r}")
        parsed[label] = match.group("value").strip()

    required = {
        "Completed phases",
        "Completed tasks",
        "Active phase",
        "Next incomplete task",
    }
    missing = required - parsed.keys()
    if missing:
        fail(
            "tasks.md status table missing required rows: "
            + ", ".join(sorted(missing))
        )
    return parsed


def parse_task_id(token: str) -> int | None:
    token = token.strip()
    if token.lower() == "none":
        return None
    match = re.fullmatch(r"T(\d{3})", token)
    if not match:
        return None
    return int(match.group(1))


def assemble_document(manifest_path: Path, tasks_dir: Path, repo_root: Path) -> bytes:
    parts = [
        fragment.read_bytes()
        for fragment in read_manifest(manifest_path, tasks_dir, repo_root)
    ]
    return b"".join(parts)
