#!/usr/bin/env python3
"""Unit tests for git_target_ref_validate.py (TA013.2 Git ref safety)."""
from __future__ import annotations

import importlib.util
import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

MODULE = Path(__file__).with_name("git_target_ref_validate.py")
spec = importlib.util.spec_from_file_location("git_target_ref_validate", MODULE)
validator = importlib.util.module_from_spec(spec)
assert spec.loader is not None
spec.loader.exec_module(validator)


VALID = [
    "refs/heads/main",
    "refs/heads/release/v1",
]

INVALID = [
    "refs/heads/../config",
    "refs/heads/../../config",
    "refs/heads//main",
    "refs/heads/./main",
    "refs/heads/main.lock",
    "refs/heads/foo/../main",
    "refs/heads/",
]


class GitTargetRefLexicalTests(unittest.TestCase):
    def test_valid_matrix(self):
        for ref in VALID:
            with self.subTest(ref=ref):
                self.assertEqual(validator.validate_ref_lexical(ref), ref)
                self.assertEqual(
                    validator.main(["--lexical-only", "--ref", ref]),
                    0,
                )

    def test_invalid_matrix(self):
        for ref in INVALID:
            with self.subTest(ref=ref):
                with self.assertRaises(ValueError):
                    validator.validate_ref_lexical(ref)
                with self.assertRaises(ValueError):
                    validator.main(["--lexical-only", "--ref", ref])


class GitTargetRefResolveTests(unittest.TestCase):
    def _git(self, repo: Path, *args: str) -> str:
        proc = subprocess.run(
            ["git", "-C", str(repo), *args],
            check=True,
            capture_output=True,
            text=True,
            env={
                **os.environ,
                "GIT_AUTHOR_NAME": "t",
                "GIT_AUTHOR_EMAIL": "t@example.invalid",
                "GIT_COMMITTER_NAME": "t",
                "GIT_COMMITTER_EMAIL": "t@example.invalid",
            },
        )
        return proc.stdout.strip()

    def _init_repo(self, tmp: Path) -> Path:
        repo = tmp / "repo"
        repo.mkdir()
        self._git(repo, "init", "--initial-branch=main")
        (repo / "seed.txt").write_text("seed\n", encoding="utf-8")
        self._git(repo, "add", "seed.txt")
        self._git(repo, "commit", "-m", "seed")
        return repo

    def test_existing_loose_target_accepted(self):
        with tempfile.TemporaryDirectory() as tmp:
            repo = self._init_repo(Path(tmp))
            plan = validator.resolve_target_ref(str(repo), "refs/heads/main")
            self.assertEqual(plan["mode"], "loose")
            self.assertFalse(plan["create_loose_ref"])
            self.assertTrue(Path(plan["ref_file"]).is_file())
            self.assertFalse(Path(plan["ref_file"]).is_symlink())

    def test_packed_only_target_accepted_without_creating_loose(self):
        with tempfile.TemporaryDirectory() as tmp:
            repo = self._init_repo(Path(tmp))
            oid = self._git(repo, "rev-parse", "refs/heads/main")
            self._git(repo, "pack-refs", "--all")
            loose = repo / ".git" / "refs" / "heads" / "main"
            self.assertFalse(loose.exists(), "pack-refs should remove loose main")
            plan = validator.resolve_target_ref(str(repo), "refs/heads/main")
            self.assertEqual(plan["mode"], "packed_only")
            self.assertEqual(plan["oid"], oid)
            self.assertFalse(plan["create_loose_ref"])
            self.assertFalse(loose.exists(), "validator must not invent empty loose ref")

    def test_packed_only_refs_symlink_missing_heads_rejected(self):
        """Packed-only + .git/refs -> outside + missing heads must fail closed."""
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            repo = self._init_repo(base)
            self._git(repo, "pack-refs", "--all")
            loose = repo / ".git" / "refs" / "heads" / "main"
            self.assertFalse(loose.exists())

            outside = base / "outside-empty"
            outside.mkdir()
            refs = repo / ".git" / "refs"
            shutil.rmtree(refs)
            refs.symlink_to(outside)

            with self.assertRaises(ValueError) as ctx:
                validator.resolve_target_ref(str(repo), "refs/heads/main")
            self.assertIn("symlink", str(ctx.exception).lower())
            self.assertFalse(
                (outside / "heads").exists(),
                "validator/deploy must not create outside/heads",
            )

    def test_packed_only_logs_symlink_missing_descendants_rejected(self):
        """Packed-only + .git/logs -> outside + missing descendants must fail closed."""
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            repo = self._init_repo(base)
            self._git(repo, "pack-refs", "--all")
            self.assertFalse((repo / ".git" / "refs" / "heads" / "main").exists())

            outside = base / "outside-logs-empty"
            outside.mkdir()
            logs = repo / ".git" / "logs"
            if logs.exists() or logs.is_symlink():
                if logs.is_symlink() or logs.is_file():
                    logs.unlink()
                else:
                    shutil.rmtree(logs)
            logs.symlink_to(outside)

            with self.assertRaises(ValueError) as ctx:
                validator.resolve_target_ref(str(repo), "refs/heads/main")
            self.assertIn("symlink", str(ctx.exception).lower())
            self.assertFalse(
                (outside / "refs" / "heads").exists(),
                "validator/deploy must not create outside/refs/heads",
            )

    def test_nested_branch_ancestor_symlink_rejected(self):
        """Symlink anywhere in refs/heads/release chain is rejected even if leaf absent."""
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            repo = self._init_repo(base)
            self._git(repo, "branch", "release/v1")
            self._git(repo, "pack-refs", "--all")
            nested_loose = repo / ".git" / "refs" / "heads" / "release" / "v1"
            self.assertFalse(nested_loose.exists())

            # Symlink the nested parent directory while the final loose ref is absent.
            release_dir = repo / ".git" / "refs" / "heads" / "release"
            if release_dir.exists():
                shutil.rmtree(release_dir)
            outside = base / "outside-release"
            outside.mkdir()
            release_dir.symlink_to(outside)

            with self.assertRaises(ValueError) as ctx:
                validator.resolve_target_ref(str(repo), "refs/heads/release/v1")
            self.assertIn("symlink", str(ctx.exception).lower())
            self.assertFalse((outside / "v1").exists())

    def test_missing_target_fail_closed(self):
        with tempfile.TemporaryDirectory() as tmp:
            repo = self._init_repo(Path(tmp))
            with self.assertRaises(ValueError) as ctx:
                validator.resolve_target_ref(str(repo), "refs/heads/does-not-exist")
            self.assertIn("does not resolve", str(ctx.exception))

    def test_symlink_target_fail_closed(self):
        with tempfile.TemporaryDirectory() as tmp:
            repo = self._init_repo(Path(tmp))
            loose = repo / ".git" / "refs" / "heads" / "main"
            payload = loose.read_text(encoding="utf-8")
            loose.unlink()
            target = repo / ".git" / "refs" / "heads" / "main.real"
            target.write_text(payload, encoding="utf-8")
            loose.symlink_to(target.name)
            # Git may still resolve via symlink; OS policy must reject.
            with self.assertRaises(ValueError) as ctx:
                validator.resolve_target_ref(str(repo), "refs/heads/main")
            self.assertIn("symlink", str(ctx.exception).lower())

    def test_corrupt_target_fail_closed(self):
        with tempfile.TemporaryDirectory() as tmp:
            repo = self._init_repo(Path(tmp))
            loose = repo / ".git" / "refs" / "heads" / "main"
            loose.write_text("not-a-commit-oid\n", encoding="utf-8")
            with self.assertRaises(ValueError) as ctx:
                validator.resolve_target_ref(str(repo), "refs/heads/main")
            self.assertIn("does not resolve", str(ctx.exception))

    def test_main_json_roundtrip_loose(self):
        with tempfile.TemporaryDirectory() as tmp:
            repo = self._init_repo(Path(tmp))
            rc = validator.main(
                ["--repository", str(repo), "--ref", "refs/heads/main"]
            )
            self.assertEqual(rc, 0)


if __name__ == "__main__":
    unittest.main()
