#!/usr/bin/env python3
"""Generate the full tasks document from split source fragments."""

from __future__ import annotations

import argparse
import hashlib
import sys
from pathlib import Path

from language_profile_onboarding_tasks_common import (
    GENERATED,
    assemble_document,
    atomic_write_bytes,
    fail,
    find_repo_root,
    resolve_repo_paths,
    validate_control_paths,
    validate_generated_path,
)


def bounded_diff(original: bytes, generated: bytes, limit: int = 5) -> str:
    if original == generated:
        return "documents match"

    messages: list[str] = []
    if len(original) != len(generated):
        messages.append(
            f"length mismatch: committed={len(original)} generated={len(generated)}"
        )

    diff_count = 0
    max_index = max(len(original), len(generated))
    for index in range(max_index):
        orig_byte = original[index] if index < len(original) else None
        gen_byte = generated[index] if index < len(generated) else None
        if orig_byte == gen_byte:
            continue
        diff_count += 1
        if diff_count <= limit:
            messages.append(
                f"byte {index}: committed={orig_byte!r} generated={gen_byte!r}"
            )

    if diff_count > limit:
        messages.append(f"... and {diff_count - limit} more byte differences")
    return "; ".join(messages)


def main() -> int:
    parser = argparse.ArgumentParser(
        description="Generate specs/001-language-profile-onboarding/tasks.generated.md"
    )
    parser.add_argument(
        "--check",
        action="store_true",
        help="Compare generated output with committed tasks.generated.md without writing files",
    )
    args = parser.parse_args()

    paths = resolve_repo_paths(find_repo_root(Path.cwd()))
    validate_control_paths(paths, allow_missing_generated=not args.check)
    generated = assemble_document(
        paths.manifest_path,
        paths.tasks_dir,
        paths.repo_root,
    )

    if args.check:
        validate_generated_path(
            paths.generated_path,
            paths.repo_root,
            allow_missing=False,
        )
        committed = paths.generated_path.read_bytes()
        if committed != generated:
            print(
                "error: tasks.generated.md is out of date with task source fragments",
                file=sys.stderr,
            )
            print(bounded_diff(committed, generated), file=sys.stderr)
            print(
                f"committed sha256={hashlib.sha256(committed).hexdigest()}",
                file=sys.stderr,
            )
            print(
                f"generated sha256={hashlib.sha256(generated).hexdigest()}",
                file=sys.stderr,
            )
            return 1
        print("tasks.generated.md matches task source fragments")
        return 0

    validate_generated_path(
        paths.generated_path,
        paths.repo_root,
        allow_missing=True,
    )
    atomic_write_bytes(paths.generated_path, generated)
    print(f"Wrote {GENERATED} ({len(generated)} bytes)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
