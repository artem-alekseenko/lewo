"""Resolve recorded GitHub metadata against a real, local Git history."""

from contextlib import redirect_stdout
import io
import json
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import call, patch

from resolve_candidate_source import SourceResolutionError, main, resolve_source


FIXTURES = Path(__file__).with_name("fixtures") / "candidate-source"
REPOSITORY = "example/lewo"
PR_ENDPOINT = f"repos/{REPOSITORY}/pulls/17"
MAIN_ENDPOINT = f"repos/{REPOSITORY}/git/ref/heads/main"


def git(repo, *args, stdin=None):
    return subprocess.run(
        ["git", *args], cwd=repo, input=stdin, capture_output=True, check=True, text=True,
    ).stdout.strip()


def fixture_commit(repo, name, *parents):
    blob = git(repo, "hash-object", "-w", "--stdin", stdin=f"{name}\n")
    tree = git(repo, "mktree", stdin=f"100644 blob {blob}\tapp.txt\n")
    parent_headers = "".join(f"parent {parent}\n" for parent in parents)
    identity = "Release Fixture <release@example.invalid> 1700000000 +0000"
    return git(
        repo, "hash-object", "-w", "-t", "commit", "--stdin",
        stdin=f"tree {tree}\n{parent_headers}author {identity}\ncommitter {identity}\n\n{name}\n",
    )


class ResolveCandidateSourceTests(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.remote = Path(temp.name) / "origin.git"
        self.remote.mkdir()
        self.repo = Path(temp.name) / "checkout"
        self.repo.mkdir()
        git(self.remote, "init", "--quiet", "--bare", "--object-format=sha1")
        root = fixture_commit(self.remote, "root")
        self.base = fixture_commit(self.remote, "base", root)
        self.head = fixture_commit(self.remote, "head", root)
        self.merge = fixture_commit(self.remote, "merge", self.base, self.head)
        self.current_main = fixture_commit(self.remote, "main", self.base)
        self.reversed_merge = fixture_commit(self.remote, "reversed", self.head, self.base)
        for ref, sha in (
            ("refs/heads/main", self.base),
            ("refs/heads/feature", self.head),
            ("refs/pull/17/merge", self.merge),
            ("refs/pull/18/merge", self.reversed_merge),
        ):
            git(self.remote, "update-ref", ref, sha)
        git(self.repo, "init", "--quiet", "--object-format=sha1")
        git(self.repo, "remote", "add", "origin", self.remote.as_uri())
        git(self.repo, "fetch", "--quiet", "--depth=1", "origin", self.base)
        git(self.repo, "switch", "--quiet", "--detach", self.base)

        responses = json.loads((FIXTURES / "github-responses.json").read_bytes())
        self.pr = responses["open_pr"]
        self.pr_main = responses["pr_main"]
        self.advanced_main = responses["advanced_main"]
        self.assertEqual(self.pr["head"]["sha"], self.head)
        self.assertEqual(self.pr["base"]["sha"], self.base)
        self.assertEqual(self.pr["merge_commit_sha"], self.merge)
        self.assertEqual(self.advanced_main["object"]["sha"], self.current_main)

    def resolve_pr(self):
        return resolve_source(self.repo, REPOSITORY, pr_number=17, expected_head=self.head)

    def test_pr_binds_synthetic_merge_and_tree(self):
        with patch("resolve_candidate_source._github_api", side_effect=[
            self.pr, self.pr, self.pr_main,
        ]) as api:
            source = self.resolve_pr()
        self.assertEqual(api.call_args_list, [call(PR_ENDPOINT), call(PR_ENDPOINT), call(MAIN_ENDPOINT)])
        self.assertEqual(source, {
            "repository": REPOSITORY,
            "pr_number": 17,
            "head_sha": self.head,
            "base_sha": self.base,
            "build_sha": self.merge,
            "build_tree": git(self.repo, "rev-parse", f"{self.merge}^{{tree}}"),
        })
        self.assertEqual(git(self.repo, "rev-parse", "HEAD"), self.base)

    def test_rejects_merge_parents_in_wrong_order(self):
        with patch(
            "resolve_candidate_source._github_api",
            return_value=self.pr | {"merge_commit_sha": self.reversed_merge},
        ):
            with self.assertRaisesRegex(SourceResolutionError, "parents do not match"):
                self.resolve_pr()

    def test_rejects_closed_foreign_or_unready_pr(self):
        for invalid, error in (
            ({"state": "closed"}, "open pull request"),
            ({"head": self.pr["head"] | {"repo": {"full_name": "fork/lewo"}}}, "same-repository"),
            ({"base": self.pr["base"] | {"ref": "test"}}, "targeting main"),
            ({"mergeable": None}, "no ready synthetic merge"),
        ):
            with self.subTest(invalid=invalid), patch(
                "resolve_candidate_source._github_api", return_value=self.pr | invalid,
            ) as api:
                with self.assertRaisesRegex(SourceResolutionError, error):
                    self.resolve_pr()
                api.assert_called_once_with(PR_ENDPOINT)

    def test_rejects_pr_that_changes_during_fetch(self):
        for changed, error in (
            ({"head": self.pr["head"] | {"sha": self.current_main}}, "head changed"),
            ({"state": "closed"}, "open pull request"),
            ({"base": self.pr["base"] | {"sha": self.current_main}}, "base or synthetic merge changed"),
        ):
            with self.subTest(changed=changed), patch(
                "resolve_candidate_source._github_api", side_effect=[self.pr, self.pr | changed],
            ):
                with self.assertRaisesRegex(SourceResolutionError, error):
                    self.resolve_pr()

    def test_rejects_stale_base_even_with_consistent_pr_metadata(self):
        git(self.remote, "update-ref", "refs/heads/main", self.current_main)
        with patch("resolve_candidate_source._github_api", side_effect=[
            self.pr, self.pr, self.advanced_main,
        ]):
            with self.assertRaisesRegex(SourceResolutionError, "current main tip"):
                self.resolve_pr()

    def test_exact_main_recovery_cli_uses_live_commit_independent_of_event_sha(self):
        git(self.remote, "update-ref", "refs/heads/main", self.current_main)
        argv = ["resolve_candidate_source.py", "--repo", str(self.repo), "--repository",
                REPOSITORY, "--exact-main"]
        output = io.StringIO()
        with (
            patch.object(sys, "argv", argv),
            patch.dict("os.environ", {"GITHUB_SHA": self.base}),
            patch("resolve_candidate_source._github_api", return_value=self.advanced_main) as api,
            redirect_stdout(output),
        ):
            main()
        self.assertEqual(api.call_args_list, [call(MAIN_ENDPOINT), call(MAIN_ENDPOINT)])
        self.assertEqual(json.loads(output.getvalue()), {
            "repository": REPOSITORY,
            "pr_number": None,
            "head_sha": None,
            "base_sha": None,
            "build_sha": self.current_main,
            "build_tree": git(self.repo, "rev-parse", f"{self.current_main}^{{tree}}"),
        })
        self.assertEqual(git(self.repo, "rev-parse", "HEAD"), self.base)

    def test_exact_main_recovery_rejects_a_tip_that_moves_during_fetch(self):
        def main_snapshots():
            yield self.pr_main
            git(self.remote, "update-ref", "refs/heads/main", self.current_main)
            yield self.advanced_main

        with patch("resolve_candidate_source._github_api", side_effect=main_snapshots()):
            with self.assertRaisesRegex(SourceResolutionError, "Main changed"):
                resolve_source(self.repo, REPOSITORY)


if __name__ == "__main__":
    unittest.main()
