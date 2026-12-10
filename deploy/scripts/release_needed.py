#!/usr/bin/env python3
"""Decide whether an application revision needs production release evaluation."""

from __future__ import annotations

import argparse
import json
from pathlib import Path
import re
import subprocess


def _can_skip_path(path: bytes) -> bool:
    # The app build context excludes the separate orchestration project.
    if path.startswith(b"agent-orchestration/"):
        return True
    # The release guide, this decision, and its tests are outside the image inputs.
    if path in {
        b"README.md",
        b"SPECKIT-UPGRADE.md",
        b"deploy/ansible/production-image-release.md",
        b"deploy/scripts/release_needed.py",
        b"deploy/scripts/test_release_needed.py",
    }:
        return True
    # The build copies contracts under specs/ into the web builder.
    return (
        path.startswith((b"docs/", b"specs/"))
        and path.endswith(b".md")
        and b"contracts" not in path.split(b"/")
    )


def release_needed(
    repo: Path,
    *,
    deployed_revision: str | None,
    target_revision: str,
    deployed_public_input_sha256: str | None,
    current_public_input_sha256: str | None,
) -> bool:
    """Only skip when confirmed deployment evidence and Git history prove a match.

    The caller supplies the last confirmed deployment and the current canonical
    public build-input fingerprint from candidate_manifest.public_input_fingerprint.
    """
    if not re.fullmatch(r"[0-9a-f]{64}", deployed_public_input_sha256 or ""):
        return True
    if deployed_public_input_sha256 != current_public_input_sha256:
        return True
    if not re.fullmatch(r"[0-9a-f]{40}", deployed_revision or ""):
        return True
    if not re.fullmatch(r"[0-9a-f]{40}", target_revision):
        return True

    git = ["git", "--no-replace-objects"]
    try:
        subprocess.run(
            [*git, "merge-base", "--is-ancestor", deployed_revision, target_revision],
            cwd=repo,
            capture_output=True,
            check=True,
        )
        # Represent renames as deletion + addition so both paths are classified.
        # NUL delimiters preserve paths containing newlines or non-UTF-8 bytes.
        diff = subprocess.run(
            [
                *git, "diff", "--name-only", "-z", "--no-renames", "--no-relative",
                "--ignore-submodules=none", deployed_revision, target_revision, "--",
            ],
            cwd=repo,
            capture_output=True,
            check=True,
        )
    except (OSError, subprocess.CalledProcessError):
        return True
    return any(not _can_skip_path(path) for path in diff.stdout.split(b"\0") if path)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repo", type=Path, default=Path.cwd())
    parser.add_argument("--deployed-revision")
    parser.add_argument("--target-revision", required=True)
    parser.add_argument("--deployed-public-input-sha256")
    parser.add_argument("--current-public-input-sha256")
    args = parser.parse_args()
    print(json.dumps({"release_needed": release_needed(**vars(args))}))


if __name__ == "__main__":
    main()
