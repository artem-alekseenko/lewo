#!/usr/bin/env python3
"""Validate LEWO_COMMIT_TARGET_REF before any filesystem path derivation / DAC.

Order is fail-closed:
  1. starts with refs/heads/
  2. no control characters / spaces
  3. no empty / '.' / ".." components; no .lock suffix/component
  4. git check-ref-format succeeds (authoritative Git ref grammar)
  5. only then derive paths and prove canonical containment under
     <repo>/.git/refs/heads and <repo>/.git/logs/refs/heads
  6. git rev-parse --verify <ref>^{commit} must succeed
  7. classify loose vs packed-only; never invent an empty loose ref

Symlink policy: walk every derived path toward .git regardless of whether the
final component exists. Every existing ancestor is lstat'd; symlinks fail closed.
Missing descendants are allowed only after existing ancestors are proven
non-symlink. realpath containment is pinned to realpath(.git), not to a
possibly-symlinked refs/logs prefix.
"""
from __future__ import annotations

import argparse
import json
import os
import stat
import subprocess
import sys
from typing import Any

HEADS_PREFIX = "refs/heads/"


def fail(message: str) -> None:
    raise ValueError(message)


def _git_env() -> dict[str, str]:
    env = {
        "PATH": os.environ.get("PATH", "/usr/bin:/bin"),
        "LANG": "C",
        "LC_ALL": "C",
        "GIT_TERMINAL_PROMPT": "0",
        "GIT_CONFIG_NOSYSTEM": "1",
        "GIT_CONFIG_GLOBAL": "/dev/null",
        "GIT_CONFIG_SYSTEM": "/dev/null",
    }
    home = os.environ.get("HOME")
    if home:
        env["HOME"] = home
    return env


def _has_control_or_space(value: str) -> bool:
    for ch in value:
        code = ord(ch)
        if code < 0x20 or code == 0x7F or ch == " ":
            return True
    return False


def validate_ref_lexical(ref: str) -> str:
    """Lexical + Git format validation. Does not touch the repository."""
    if not isinstance(ref, str) or ref != ref.strip() or not ref:
        fail("target ref must be a non-empty trimmed string")
    if not ref.startswith(HEADS_PREFIX):
        fail("target ref must start with refs/heads/")
    if len(ref) <= len(HEADS_PREFIX):
        fail("target ref must include a branch path under refs/heads/")
    if _has_control_or_space(ref):
        fail("target ref contains whitespace or control characters")

    for component in ref.split("/"):
        if component == "":
            fail("target ref has empty path component")
        if component in (".", ".."):
            fail("target ref has '.' or '..' path component")
        if component.endswith(".lock"):
            fail("target ref has .lock suffix/component")

    # Git is authoritative for the rest of the ref grammar.
    proc = subprocess.run(
        ["git", "check-ref-format", ref],
        capture_output=True,
        text=True,
        env=_git_env(),
        check=False,
    )
    if proc.returncode != 0:
        fail("git check-ref-format rejected target ref")
    return ref


def _is_strictly_beneath(candidate: str, root: str) -> bool:
    """Fail-closed containment using normpath (no symlink resolution)."""
    norm_candidate = os.path.normpath(candidate)
    norm_root = os.path.normpath(root)
    if norm_candidate == norm_root:
        return False
    try:
        return os.path.commonpath([norm_candidate, norm_root]) == norm_root
    except ValueError:
        return False


def _is_beneath_or_equal(candidate: str, root: str) -> bool:
    norm_candidate = os.path.normpath(candidate)
    norm_root = os.path.normpath(root)
    if norm_candidate == norm_root:
        return True
    try:
        return os.path.commonpath([norm_candidate, norm_root]) == norm_root
    except ValueError:
        return False


def _reject_symlink_in_chain(path: str, stop_at: str) -> None:
    """Reject symlink on path or any existing ancestor down to stop_at.

    Always walks toward stop_at even when the final component is absent.
    Missing descendants are allowed only when every existing ancestor has been
    proven non-symlink via lstat.
    """
    stop = os.path.normpath(stop_at)
    cursor = os.path.normpath(path)
    while True:
        if os.path.lexists(cursor):
            st = os.lstat(cursor)
            if stat.S_ISLNK(st.st_mode):
                fail(f"symlink forbidden on target-ref path component: {cursor}")
        if cursor == stop:
            break
        parent = os.path.dirname(cursor)
        if parent == cursor:
            fail(f"path chain escaped stop boundary: {path}")
        cursor = parent


def _assert_realpath_contained(
    candidate: str,
    trusted_root: str,
    *,
    allow_equal: bool,
    what: str,
) -> None:
    """Containment via realpath(candidate) against a git-pinned trusted root.

    trusted_root must already be constructed under realpath(.git) without
    following a possibly-symlinked refs/logs prefix. Works when candidate (or
    a trailing suffix) does not exist yet: realpath resolves existing
    intermediate symlinks and appends the missing suffix.
    """
    real_candidate = os.path.realpath(candidate)
    trusted = os.path.normpath(trusted_root)
    if allow_equal and real_candidate == trusted:
        return
    if allow_equal:
        if not _is_beneath_or_equal(real_candidate, trusted):
            fail(f"realpath of {what} escapes {trusted}")
        return
    if not _is_strictly_beneath(real_candidate, trusted):
        fail(f"realpath of {what} escapes {trusted}")


def derive_contained_paths(repository: str, ref: str) -> dict[str, Any]:
    """Derive ref/reflog paths only after lexical/Git validation."""
    repo = os.path.abspath(repository)
    if not os.path.isdir(repo):
        fail("repository root must be a directory")
    if os.path.islink(repo):
        fail("repository root must not be a symbolic link")

    git_dir = os.path.join(repo, ".git")
    if not os.path.isdir(git_dir) or os.path.islink(git_dir):
        fail("repository .git must be a real directory")

    heads_root = os.path.join(git_dir, "refs", "heads")
    logs_heads_root = os.path.join(git_dir, "logs", "refs", "heads")
    ref_file = os.path.join(git_dir, ref)
    reflog_file = os.path.join(git_dir, "logs", ref)

    if not _is_strictly_beneath(ref_file, heads_root):
        fail("derived ref path escapes <repo>/.git/refs/heads")
    if not _is_strictly_beneath(reflog_file, logs_heads_root):
        fail("derived reflog path escapes <repo>/.git/logs/refs/heads")

    ref_leaf_dir = os.path.dirname(ref_file)
    reflog_leaf_dir = os.path.dirname(reflog_file)
    # For refs/heads/main, leaf == heads_root (allowed).
    # For refs/heads/release/v1, leaf is heads/release (strictly beneath heads).
    if ref_leaf_dir != heads_root and not _is_strictly_beneath(
        ref_leaf_dir, heads_root
    ):
        fail("derived ref leaf directory escapes <repo>/.git/refs/heads")
    if reflog_leaf_dir != logs_heads_root and not _is_strictly_beneath(
        reflog_leaf_dir, logs_heads_root
    ):
        fail("derived reflog leaf directory escapes <repo>/.git/logs/refs/heads")

    # Parents that may need to exist before DAC (never invent ref state).
    ref_parents = [
        os.path.join(git_dir, "refs"),
        heads_root,
        os.path.join(git_dir, "logs"),
        os.path.join(git_dir, "logs", "refs"),
        logs_heads_root,
    ]
    if ref_leaf_dir not in ref_parents:
        ref_parents.append(ref_leaf_dir)
    if reflog_leaf_dir not in ref_parents:
        ref_parents.append(reflog_leaf_dir)

    return {
        "repository": repo,
        "git_dir": git_dir,
        "ref_file": ref_file,
        "reflog_file": reflog_file,
        "ref_leaf_dir": ref_leaf_dir,
        "reflog_leaf_dir": reflog_leaf_dir,
        "heads_root": heads_root,
        "logs_heads_root": logs_heads_root,
        "ref_parents": ref_parents,
    }


def _assert_no_symlink_escape(paths: dict[str, Any]) -> None:
    """Walk every derived path to .git; reject symlinks even if leaf is absent."""
    git_dir = paths["git_dir"]
    derived = (
        paths["heads_root"],
        paths["logs_heads_root"],
        paths["ref_leaf_dir"],
        paths["reflog_leaf_dir"],
        paths["ref_file"],
        paths["reflog_file"],
        os.path.join(git_dir, "refs"),
        os.path.join(git_dir, "logs"),
        os.path.join(git_dir, "logs", "refs"),
    )
    for path in derived:
        _reject_symlink_in_chain(path, git_dir)

    # Pin trusted roots to realpath(.git)/… so intermediate refs/logs symlinks
    # cannot redefine the containment root.
    git_real = os.path.realpath(git_dir)
    trusted_heads = os.path.join(git_real, "refs", "heads")
    trusted_logs_heads = os.path.join(git_real, "logs", "refs", "heads")

    _assert_realpath_contained(
        paths["heads_root"],
        trusted_heads,
        allow_equal=True,
        what="refs/heads root",
    )
    _assert_realpath_contained(
        paths["logs_heads_root"],
        trusted_logs_heads,
        allow_equal=True,
        what="logs/refs/heads root",
    )
    _assert_realpath_contained(
        paths["ref_leaf_dir"],
        trusted_heads,
        allow_equal=True,
        what="target-ref leaf directory",
    )
    _assert_realpath_contained(
        paths["reflog_leaf_dir"],
        trusted_logs_heads,
        allow_equal=True,
        what="target reflog leaf directory",
    )
    _assert_realpath_contained(
        paths["ref_file"],
        trusted_heads,
        allow_equal=False,
        what="target ref file",
    )
    _assert_realpath_contained(
        paths["reflog_file"],
        trusted_logs_heads,
        allow_equal=False,
        what="target reflog file",
    )


def resolve_target_ref(repository: str, ref: str) -> dict[str, Any]:
    """Full deploy preflight: validate, contain, resolve commit, classify loose/packed."""
    validated = validate_ref_lexical(ref)
    paths = derive_contained_paths(repository, validated)

    # Always walk ancestor chains (do not gate on lexists of the final component).
    _assert_no_symlink_escape(paths)

    proc = subprocess.run(
        [
            "git",
            "-C",
            paths["repository"],
            "rev-parse",
            "--verify",
            f"{validated}^{{commit}}",
        ],
        capture_output=True,
        text=True,
        env=_git_env(),
        check=False,
    )
    if proc.returncode != 0:
        fail(
            "target ref does not resolve to a commit "
            "(missing, corrupt, or not a commit)"
        )
    oid = proc.stdout.strip()
    if not oid or any(c not in "0123456789abcdef" for c in oid) or len(oid) not in (
        40,
        64,
    ):
        fail("git rev-parse returned a non-commit object id")

    mode: str
    if os.path.lexists(paths["ref_file"]):
        # Chain already checked; re-assert leaf type for loose classification.
        st = os.lstat(paths["ref_file"])
        if stat.S_ISLNK(st.st_mode):
            fail("target loose ref must not be a symlink")
        if not stat.S_ISREG(st.st_mode):
            fail("target loose ref must be a regular non-symlink file")
        git_real = os.path.realpath(paths["git_dir"])
        trusted_heads = os.path.join(git_real, "refs", "heads")
        _assert_realpath_contained(
            paths["ref_file"],
            trusted_heads,
            allow_equal=False,
            what="loose target ref",
        )
        mode = "loose"
    else:
        # Git resolved the ref (packed-refs or elsewhere). Do not create an empty loose ref.
        mode = "packed_only"

    reflog_present = False
    if os.path.lexists(paths["reflog_file"]):
        st = os.lstat(paths["reflog_file"])
        if stat.S_ISLNK(st.st_mode) or not stat.S_ISREG(st.st_mode):
            fail("target reflog must be a regular non-symlink file when present")
        git_real = os.path.realpath(paths["git_dir"])
        trusted_logs_heads = os.path.join(git_real, "logs", "refs", "heads")
        _assert_realpath_contained(
            paths["reflog_file"],
            trusted_logs_heads,
            allow_equal=False,
            what="target reflog",
        )
        reflog_present = True

    return {
        "ref": validated,
        "oid": oid,
        "mode": mode,
        "create_loose_ref": False,
        "create_reflog": False,
        "reflog_present": reflog_present,
        **paths,
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--ref", required=True, help="Fully-qualified refs/heads/…")
    parser.add_argument(
        "--repository",
        help="Absolute Git repository root (required for resolve mode)",
    )
    parser.add_argument(
        "--lexical-only",
        action="store_true",
        help="Only run lexical + git check-ref-format (no repository)",
    )
    args = parser.parse_args(argv)

    if args.lexical_only:
        validate_ref_lexical(args.ref)
        print(json.dumps({"ref": args.ref, "lexical": True}, sort_keys=True))
        return 0

    if not args.repository:
        fail("--repository is required unless --lexical-only is set")
    plan = resolve_target_ref(args.repository, args.ref)
    print(json.dumps(plan, sort_keys=True))
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except ValueError as exc:
        print(f"git_target_ref_validate: {exc}", file=sys.stderr)
        raise SystemExit(2) from exc
