#!/usr/bin/env python3
"""Resolve a production candidate's immutable source from a trusted checkout."""

from __future__ import annotations

import argparse
import json
from pathlib import Path
import re
import subprocess


class SourceResolutionError(ValueError):
    """GitHub and the local Git objects could not establish a current source."""


class MergePendingError(SourceResolutionError):
    """GitHub is still computing the synthetic merge."""


def _oid(value: object, field: str) -> str:
    if not isinstance(value, str) or not re.fullmatch(r"[0-9a-f]{40}", value):
        raise SourceResolutionError(f"Invalid {field} SHA")
    return value


def _github_bytes(endpoint: str, *options: str) -> bytes:
    try:
        return subprocess.run(
            ["gh", "api", "--hostname", "github.com", *options, endpoint],
            check=True, capture_output=True, timeout=30,
        ).stdout
    except (OSError, subprocess.SubprocessError) as exc:
        raise SourceResolutionError("Could not read GitHub source metadata") from exc


def _github_api(endpoint: str) -> dict:
    try:
        payload = json.loads(_github_bytes(endpoint))
    except ValueError as exc:
        raise SourceResolutionError("Could not read GitHub source metadata") from exc
    if not isinstance(payload, dict):
        raise SourceResolutionError("GitHub source metadata must be an object")
    return payload


def _main_tip(repository: str) -> str:
    ref = _github_api(f"repos/{repository}/git/ref/heads/main")
    try:
        if ref["ref"] != "refs/heads/main" or ref["object"]["type"] != "commit":
            raise SourceResolutionError("GitHub did not return the main commit ref")
        return _oid(ref["object"]["sha"], "main")
    except (KeyError, TypeError) as exc:
        raise SourceResolutionError("Incomplete GitHub main ref") from exc


def _pull_snapshot(repository: str, number: int, expected_head: str) -> tuple[str, str]:
    pr = _github_api(f"repos/{repository}/pulls/{number}")
    try:
        if pr["number"] != number or pr["state"] != "open" or pr["merged"] is not False:
            raise SourceResolutionError("Expected an open pull request")
        head, base = pr["head"], pr["base"]
        if (
            head["repo"]["full_name"] != repository
            or base["repo"]["full_name"] != repository
            or base["ref"] != "main"
        ):
            raise SourceResolutionError("Expected a same-repository pull request targeting main")
        if _oid(head["sha"], "PR head") != expected_head:
            raise SourceResolutionError("PR head changed from the expected SHA")
        if pr["mergeable"] is None:
            raise MergePendingError("GitHub has no ready synthetic merge for the pull request")
        if pr["mergeable"] is not True:
            raise SourceResolutionError("GitHub has no ready synthetic merge for the pull request")
        return _oid(base["sha"], "PR base"), _oid(pr["merge_commit_sha"], "synthetic merge")
    except (KeyError, TypeError) as exc:
        raise SourceResolutionError("Incomplete GitHub pull request metadata") from exc


def _fetch_commit(repo: Path, sha: str) -> tuple[str, list[bytes]]:
    try:
        subprocess.run(
            ["git", "--no-replace-objects", "fetch", "--no-tags", "--no-recurse-submodules",
             "--no-write-fetch-head", "origin", sha],
            cwd=repo, check=True, capture_output=True, timeout=120,
        )
    except (OSError, subprocess.SubprocessError) as exc:
        raise SourceResolutionError(f"Could not fetch source commit {sha}") from exc
    return _read_commit(repo, sha)


def _read_commit(repo: Path, sha: str) -> tuple[str, list[bytes]]:
    git = ["git", "--no-replace-objects"]
    try:
        kind = subprocess.check_output([*git, "cat-file", "-t", sha], cwd=repo, stderr=subprocess.PIPE)
        if kind != b"commit\n":
            raise SourceResolutionError("GitHub source SHA does not name a Git commit")
        content = subprocess.check_output(
            [*git, "cat-file", "commit", sha], cwd=repo, stderr=subprocess.PIPE,
        )
    except (OSError, subprocess.SubprocessError) as exc:
        raise SourceResolutionError(f"Could not read source commit {sha}") from exc

    # Read raw headers so shallow history and local grafts cannot hide parents.
    headers = content.split(b"\n\n", 1)[0].splitlines()
    tree = _oid(headers[0].removeprefix(b"tree ").decode("ascii", errors="replace"), "tree")
    parents = [line.removeprefix(b"parent ") for line in headers if line.startswith(b"parent ")]
    return tree, parents


def resolve_source(
    repo: Path, repository: str, *, pr_number: int | None = None, expected_head: str | None = None,
) -> dict:
    """Fetch by SHA from the trusted checkout's origin and return its source binding.

    Pass both PR inputs to build an open PR, or neither for exact-main recovery.
    The caller can check out the returned build_sha without resolving a moving ref.
    """
    if not re.fullmatch(r"[a-zA-Z0-9-]+/[a-zA-Z0-9_.-]+", repository):
        raise SourceResolutionError("Expected a GitHub repository in owner/name form")

    base_sha = None
    if pr_number is None:
        if expected_head is not None:
            raise SourceResolutionError("Exact-main recovery does not take an expected PR head")
        build_sha = _main_tip(repository)
        build_tree, _ = _fetch_commit(repo, build_sha)
        if _main_tip(repository) != build_sha:
            raise SourceResolutionError("Main changed while resolving recovery source")
    else:
        if type(pr_number) is not int or pr_number <= 0:
            raise SourceResolutionError("Expected a positive PR number")
        expected_head = _oid(expected_head, "expected PR head")
        base_sha, build_sha = _pull_snapshot(repository, pr_number, expected_head)
        build_tree, parents = _fetch_commit(repo, build_sha)
        if parents != [base_sha.encode("ascii"), expected_head.encode("ascii")]:
            raise SourceResolutionError("Synthetic merge parents do not match PR base and head")
        if _pull_snapshot(repository, pr_number, expected_head) != (base_sha, build_sha):
            raise SourceResolutionError("PR base or synthetic merge changed during resolution")
        if _main_tip(repository) != base_sha:
            raise SourceResolutionError("PR base does not match the current main tip")

    return {
        "repository": repository,
        "pr_number": pr_number,
        "head_sha": expected_head,
        "base_sha": base_sha,
        "build_sha": build_sha,
        "build_tree": build_tree,
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repo", type=Path, default=Path.cwd())
    parser.add_argument("--repository", required=True)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--pr-number", type=int)
    mode.add_argument("--exact-main", action="store_true")
    parser.add_argument("--expected-head")
    args = parser.parse_args()
    try:
        source = resolve_source(
            args.repo, args.repository, pr_number=args.pr_number, expected_head=args.expected_head,
        )
    except SourceResolutionError as exc:
        parser.error(str(exc))
    print(json.dumps(source))


if __name__ == "__main__":
    main()
