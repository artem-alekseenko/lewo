#!/usr/bin/env python3
"""Verify split task source structure for language-profile-onboarding."""

from __future__ import annotations

import sys
from collections import defaultdict
from pathlib import Path

from language_profile_onboarding_tasks_common import (
    DEPENDS,
    GENERATED,
    PHASE_FILE_TO_NUMBER,
    PHASE_FILES,
    PHASE_HEADER,
    PHASE_RANGES,
    QUICKSTART_FILTERS,
    STORY_COUNTS,
    TASK_LINE,
    TOTAL_TASKS,
    TaskStatusSnapshot,
    assemble_document,
    compute_task_status,
    fail,
    find_repo_root,
    parse_compact_status_table,
    parse_task_id,
    read_manifest,
    relative_tasks_path,
    resolve_repo_paths,
    scan_tasks_symlinks,
    validate_control_paths,
    validate_generated_path,
)


def display_fragment(tasks_dir: Path, fragment_path: Path) -> str:
    return f"tasks/{relative_tasks_path(tasks_dir, fragment_path)}"


def verify_unmanifested_markdown(tasks_dir: Path, manifest_fragments: list[Path]) -> None:
    scan_tasks_symlinks(tasks_dir)
    manifest_names = {relative_tasks_path(tasks_dir, fragment) for fragment in manifest_fragments}
    allowed_unmanifested = {"README.md"}

    for markdown_path in sorted(tasks_dir.rglob("*.md")):
        relative_name = markdown_path.relative_to(tasks_dir).as_posix()
        if relative_name in allowed_unmanifested:
            continue
        if relative_name not in manifest_names:
            fail(
                f"unexpected canonical markdown fragment not listed in manifest: "
                f"tasks/{relative_name}"
            )


def verify_generated_document(
    manifest_path: Path,
    tasks_dir: Path,
    generated_path: Path,
    repo_root: Path,
) -> None:
    validate_generated_path(generated_path, repo_root, allow_missing=False)
    assembled = assemble_document(manifest_path, tasks_dir, repo_root)
    generated = generated_path.read_bytes()
    if assembled != generated:
        fail("assembled source fragments do not match tasks.generated.md")


def scan_task_sources(
    manifest_fragments: list[Path],
    tasks_dir: Path,
) -> tuple[dict[int, dict], list[int]]:
    tasks: dict[int, dict] = {}
    encountered_task_ids: list[int] = []
    declared_phase_numbers: dict[int, str] = {}

    for fragment_path in manifest_fragments:
        relative_name = relative_tasks_path(tasks_dir, fragment_path)
        expected_phase_number = PHASE_FILE_TO_NUMBER.get(relative_name)
        is_phase_file = expected_phase_number is not None
        phase_headers_in_file: list[int] = []

        for line_no, line in enumerate(
            fragment_path.read_text(encoding="utf-8").splitlines(),
            start=1,
        ):
            header_match = PHASE_HEADER.match(line)
            if header_match:
                phase_number = int(header_match.group(1))
                phase_headers_in_file.append(phase_number)
                if not is_phase_file:
                    fail(
                        f"{display_fragment(tasks_dir, fragment_path)}:{line_no} "
                        f"contains phase header Phase {phase_number} outside a phase file"
                    )
                continue

            task_match = TASK_LINE.match(line)
            if not task_match:
                continue

            task_id = int(task_match.group("num"))
            if not is_phase_file:
                fail(
                    f"{display_fragment(tasks_dir, fragment_path)}:{line_no} "
                    f"contains task definition T{task_id:03d} outside a phase file"
                )
            if task_id in tasks:
                fail(
                    f"duplicate task definition T{task_id:03d} in "
                    f"{display_fragment(tasks_dir, fragment_path)}:{line_no}"
                )

            tasks[task_id] = {
                "status": task_match.group("status"),
                "parallel": task_match.group("parallel") is not None,
                "story": task_match.group("story"),
                "line": line,
                "file": relative_name,
                "line_no": line_no,
            }
            encountered_task_ids.append(task_id)

        if is_phase_file:
            if len(phase_headers_in_file) != 1:
                fail(
                    f"{relative_name} must contain exactly one phase header; "
                    f"found {len(phase_headers_in_file)}"
                )
            declared_phase = phase_headers_in_file[0]
            if declared_phase != expected_phase_number:
                fail(
                    f"{relative_name} declares Phase {declared_phase}; "
                    f"expected Phase {expected_phase_number}"
                )
            declared_phase_numbers[declared_phase] = relative_name

    for phase_num in range(1, 27):
        if phase_num not in declared_phase_numbers:
            fail(f"Phase {phase_num} is not declared in any phase file")

    return tasks, encountered_task_ids


def verify_task_inventory(tasks: dict[int, dict], encountered_task_ids: list[int], tasks_dir: Path) -> None:
    if len(tasks) != TOTAL_TASKS:
        fail(f"expected {TOTAL_TASKS} task definitions, found {len(tasks)}")

    expected_ids = list(range(1, TOTAL_TASKS + 1))
    if set(tasks.keys()) != set(expected_ids):
        fail("task IDs are not exactly T001–T332")

    if encountered_task_ids != expected_ids:
        limit = min(len(encountered_task_ids), len(expected_ids))
        for index in range(limit):
            expected = expected_ids[index]
            actual = encountered_task_ids[index]
            if actual != expected:
                meta = tasks.get(actual)
                location = (
                    f" in tasks/{meta['file']}:{meta['line_no']}"
                    if meta
                    else ""
                )
                fail(
                    "task order mismatch at definition "
                    f"{index + 1}: expected T{expected:03d}, found T{actual:03d}{location}"
                )
        if len(encountered_task_ids) != len(expected_ids):
            fail(
                "task order mismatch: expected "
                f"{len(expected_ids)} definitions, found {len(encountered_task_ids)}"
            )


def verify_phase_ranges(tasks: dict[int, dict]) -> None:
    for phase_num, (start, end) in PHASE_RANGES.items():
        expected = set(range(start, end + 1))
        phase_file = PHASE_FILES[phase_num]
        actual = {
            task_id
            for task_id, meta in tasks.items()
            if meta["file"] == phase_file
        }
        if actual != expected:
            missing = sorted(expected - actual)
            extra = sorted(actual - expected)
            fail(
                f"Phase {phase_num} task range mismatch in {phase_file}: "
                f"missing={missing[:5]} extra={extra[:5]}"
            )


def verify_dependencies(tasks: dict[int, dict]) -> None:
    graph: dict[int, list[int]] = defaultdict(list)

    for task_id in sorted(tasks):
        meta = tasks[task_id]
        depends_match = DEPENDS.search(meta["line"])
        if not depends_match:
            fail(f"T{task_id:03d} missing depends clause")
        raw = depends_match.group(1)
        for token in raw.split(","):
            dep_id = parse_task_id(token)
            if dep_id is None:
                if token.strip().lower() != "none":
                    fail(f"T{task_id:03d} has invalid dependency token: {token.strip()!r}")
                continue
            if dep_id not in tasks:
                fail(f"T{task_id:03d} depends on missing task T{dep_id:03d}")
            if dep_id >= task_id:
                fail(f"T{task_id:03d} depends on non-predecessor T{dep_id:03d}")
            graph[task_id].append(dep_id)

    visiting: set[int] = set()
    visited: set[int] = set()

    def visit(node: int) -> None:
        if node in visiting:
            fail("dependency graph contains a cycle")
        if node in visited:
            return
        visiting.add(node)
        for dep in graph[node]:
            visit(dep)
        visiting.remove(node)
        visited.add(node)

    for task_id in tasks:
        visit(task_id)


def verify_summary(repo_paths, tasks: dict[int, dict]) -> None:
    summary = (repo_paths.tasks_dir / "summary.md").read_text(encoding="utf-8")
    parallel_count = sum(1 for meta in tasks.values() if meta["parallel"])
    if parallel_count != 122:
        fail(f"expected 122 [P] tasks, found {parallel_count}")

    story_counts: dict[str, int] = defaultdict(int)
    for meta in tasks.values():
        if meta["story"]:
            story_counts[meta["story"].strip("[]")] += 1
    for story, expected in STORY_COUNTS.items():
        if story_counts[story] != expected:
            fail(f"expected {expected} {story} tasks, found {story_counts[story]}")

    required_summary_values = [
        "**Total** | **T001–T332** | **332**",
        "**`[P]` tasks**: 122",
        "US1 44 · US2 3 · US3 89 · US4 15 · US5 15",
    ]
    for value in required_summary_values:
        if value not in summary:
            fail(f"summary.md missing expected value: {value}")

    traceability = (repo_paths.tasks_dir / "traceability.md").read_text(encoding="utf-8")
    for filt in QUICKSTART_FILTERS:
        if f"`{filt}`" not in traceability:
            fail(f"traceability quickstart filter missing: {filt}")


def verify_compact_status(repo_paths, snapshot: TaskStatusSnapshot) -> None:
    parsed = parse_compact_status_table(repo_paths.compact_tasks_path)
    expected_rows = {
        "Completed phases": snapshot.completed_phases,
        "Completed tasks": f"{snapshot.completed_count} / {snapshot.total}",
        "Active phase": snapshot.active_phase,
        "Next incomplete task": snapshot.next_incomplete_task,
    }
    for label, expected in expected_rows.items():
        actual = parsed[label]
        if actual != expected:
            fail(
                f"tasks.md status mismatch for {label}: "
                f"expected {expected!r}, found {actual!r}"
            )


def main() -> int:
    repo_paths = resolve_repo_paths(find_repo_root(Path.cwd()))
    validate_control_paths(repo_paths, allow_missing_generated=False)
    manifest_fragments = read_manifest(
        repo_paths.manifest_path,
        repo_paths.tasks_dir,
        repo_paths.repo_root,
    )
    verify_unmanifested_markdown(repo_paths.tasks_dir, manifest_fragments)
    verify_generated_document(
        repo_paths.manifest_path,
        repo_paths.tasks_dir,
        repo_paths.generated_path,
        repo_paths.repo_root,
    )

    tasks, encountered_task_ids = scan_task_sources(manifest_fragments, repo_paths.tasks_dir)
    verify_task_inventory(tasks, encountered_task_ids, repo_paths.tasks_dir)
    verify_phase_ranges(tasks)
    verify_dependencies(tasks)
    verify_summary(repo_paths, tasks)

    snapshot = compute_task_status(tasks)
    verify_compact_status(repo_paths, snapshot)

    print("task source structure verification passed")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
