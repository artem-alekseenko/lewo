"""Exercise candidate readiness offline against Git objects and GitHub fixtures."""

from dataclasses import replace
from datetime import datetime, timezone
import json
import os
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

import candidate_readiness as readiness
from candidate_manifest import CandidateManifest
from test_resolve_candidate_source import fixture_commit, git


FIXTURES = Path(__file__).with_name("fixtures")
REPOSITORY = readiness.REPOSITORY
NOW = datetime(2026, 12, 4, 10, tzinfo=timezone.utc)
REQUEST_URL = f"https://github.com/{REPOSITORY}/actions/runs/1/attempts/1"


class CandidateReadinessTests(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.repo = Path(temp.name)
        git(self.repo, "init", "--quiet", "--object-format=sha1")
        git(self.repo, "remote", "add", "origin", self.repo.as_uri())
        self.deployed = fixture_commit(self.repo, "deployed")
        self.base = fixture_commit(self.repo, "current main", self.deployed)
        self.head = fixture_commit(self.repo, "PR head", self.base)
        self.merge = fixture_commit(self.repo, "synthetic merge", self.base, self.head)
        git(self.repo, "update-ref", "refs/pull/17/merge", self.merge)
        git(self.repo, "switch", "--quiet", "--detach", self.base)
        fixtures = json.loads((FIXTURES / "candidate-source/github-responses.json").read_bytes())
        self.pr = fixtures["open_pr"] | {"merge_commit_sha": self.merge}
        self.pr["head"].update(sha=self.head, repo={"full_name": REPOSITORY})
        self.pr["base"].update(sha=self.base, repo={"full_name": REPOSITORY})
        self.main = fixtures["pr_main"]
        self.main["object"]["sha"] = self.base
        manifest = CandidateManifest.from_json((FIXTURES / "candidate-manifest-v2/manifest.json").read_bytes())
        self.manifest = replace(
            manifest, pr_number=17, head_sha=self.head, base_sha=self.base, workflow_sha=self.base,
            build_sha=self.merge, build_tree=git(self.repo, "rev-parse", f"{self.merge}^{{tree}}"),
        )
        self.completed = {"workflow_run": {"id": manifest.run_id, "run_attempt": manifest.run_attempt}}
        self.run_record = self.completed["workflow_run"] | {
            "status": "completed", "conclusion": "success", "event": "workflow_dispatch",
            "head_branch": "main", "head_sha": self.base,
            "path": ".github/workflows/production-candidate.yml@main",
            "repository": {"full_name": REPOSITORY}, "head_repository": {"full_name": REPOSITORY},
        }
        self.api = self.enterContext(patch("resolve_candidate_source._github_api", side_effect=self.github))
        self.enterContext(patch("candidate_readiness._github_api", side_effect=self.github))
        self.enterContext(patch("candidate_readiness.Path.cwd", return_value=self.repo))
        self.status = self.enterContext(patch("candidate_readiness._post_status"))
        self.dispatch = self.enterContext(patch("candidate_readiness._dispatch"))
        self.load_manifest = self.enterContext(patch("candidate_readiness._load_manifest", return_value=self.manifest))
        self.enterContext(patch.dict("os.environ", {"CONFIRMED_PRODUCTION": ""}))

    def github(self, endpoint):
        return {
            f"repos/{REPOSITORY}/pulls/17": self.pr,
            f"repos/{REPOSITORY}/git/ref/heads/main": self.main,
            f"repos/{REPOSITORY}/actions/runs/{self.manifest.run_id}": self.run_record,
        }[endpoint]

    def synchronize(self):
        readiness.request("pull_request_target", {"action": "synchronize", "pull_request": self.pr}, REQUEST_URL)

    def manual_refresh(self, expected_head):
        readiness.request("workflow_dispatch", {
            "inputs": {"pr_number": "17", "expected_head": expected_head},
        }, REQUEST_URL)

    def test_synchronize_waits_for_merge_metadata_and_requests_the_new_head(self):
        with (
            patch("resolve_candidate_source._github_api", side_effect=[
                self.pr | {"mergeable": None}, self.pr, self.pr, self.main, self.pr, self.main,
            ]),
            patch("candidate_readiness.sleep") as wait,
        ):
            self.synchronize()
        wait.assert_called_once_with(2)
        self.dispatch.assert_called_once_with(17, self.head)
        self.status.assert_called_once_with(self.head, "pending", "Preparing production candidate", REQUEST_URL)
        self.assertEqual(git(self.repo, "rev-parse", "HEAD"), self.base)

    def test_fork_creates_neither_request_nor_status(self):
        self.pr["head"]["repo"]["full_name"] = "fork/lewo"
        self.synchronize()
        self.api.assert_not_called()
        with self.assertRaisesRegex(ValueError, "same-repository"):
            self.manual_refresh(self.head)
        self.dispatch.assert_not_called()
        self.status.assert_not_called()

    def merge_adding(self, path):
        # A real merge tree with only one added file relative to main.
        git(self.repo, "read-tree", self.base)
        blob = git(self.repo, "hash-object", "-w", "--stdin", stdin="Added file\n")
        git(self.repo, "update-index", "--add", "--cacheinfo", f"100644,{blob},{path}")
        tree = git(self.repo, "write-tree")
        commit = git(
            self.repo, "-c", "user.name=Fixture", "-c", "user.email=release@example.invalid",
            "commit-tree", tree, "-p", self.base, "-p", self.head, "-m", "Docs merge",
        )
        git(self.repo, "update-ref", "refs/pull/17/merge", commit)
        self.pr["merge_commit_sha"] = commit
        return tree

    def configure_fingerprint(self):
        """Confirm the current main with configured versions that differ from the default builder."""
        inputs = json.loads((FIXTURES / "candidate-manifest-v2/public-inputs.json").read_bytes())
        tools = TemporaryDirectory()
        self.addCleanup(tools.cleanup)
        docker = Path(tools.name) / "docker"
        docker.write_text(
            "#!/bin/sh\n[ \"$2\" = version ] && echo 'buildx v9.9.9' || echo 'BuildKit version: v9.9.9'\n"
        )
        docker.chmod(0o700)
        self.enterContext(patch.dict("os.environ", inputs["build_args"] | {
            "PATH": f"{tools.name}:{os.environ['PATH']}",
            "LEWO_PROD_BUILDX_VERSION": inputs["buildx_version"],
            "LEWO_PROD_BUILDKIT_VERSION": inputs["buildkit_version"],
            "CONFIRMED_PRODUCTION": json.dumps({
                "revision": self.base, "public_input_sha256": self.manifest.public_input_sha256,
            }),
        }))

    def assert_candidate_requested(self):
        self.dispatch.assert_called_once_with(17, self.head)
        self.status.assert_called_once_with(self.head, "pending", "Preparing production candidate", REQUEST_URL)

    def test_docs_only_ignores_the_versions_of_the_default_builder(self):
        self.configure_fingerprint()
        tree = self.merge_adding("docs/guide.md")
        self.synchronize()
        self.dispatch.assert_not_called()
        self.status.assert_called_once_with(
            self.head, "success", f"No production release needed (tree {tree})", REQUEST_URL,
        )

    def test_missing_builder_version_requires_a_candidate(self):
        self.configure_fingerprint()
        self.merge_adding("docs/guide.md")
        for name in ("LEWO_PROD_BUILDX_VERSION", "LEWO_PROD_BUILDKIT_VERSION"):
            with self.subTest(missing=name), patch.dict("os.environ", {name: ""}):
                self.dispatch.reset_mock()
                self.status.reset_mock()
                self.synchronize()
                self.assert_candidate_requested()

    def test_application_code_requires_a_candidate(self):
        self.configure_fingerprint()
        self.merge_adding("web/src/main.ts")
        self.synchronize()
        self.assert_candidate_requested()

    def test_request_job_receives_the_configured_builder_versions(self):
        workflow = Path(readiness.__file__).parents[2] / ".github/workflows/production-candidate-readiness.yml"
        request = workflow.read_text().split("\n  request:\n", 1)[1].split("\n  ready:\n", 1)[0]
        for name in ("LEWO_PROD_BUILDX_VERSION", "LEWO_PROD_BUILDKIT_VERSION"):
            self.assertIn(f"          {name}: ${{{{ vars.{name} }}}}\n", request)

    def test_docs_only_requires_confirmed_deploy_and_matching_inputs(self):
        tree = self.merge_adding("README.md")
        fingerprint = self.manifest.public_input_sha256
        # Pending app changes from the deployed SHA force a build even for this docs PR.
        for deployed, current, expected_skip in (
            (self.deployed, fingerprint, False), (self.base, "a" * 64, False), (self.base, fingerprint, True),
        ):
            with self.subTest(deployed=deployed, current=current):
                self.dispatch.reset_mock()
                self.status.reset_mock()
                # Resolve the PR and run the real classifier with fixture fingerprints.
                with patch("candidate_readiness._confirmed_fingerprint", return_value=(deployed, fingerprint, current)):
                    self.synchronize()
                if expected_skip:
                    self.dispatch.assert_not_called()
                    self.status.assert_called_once_with(
                        self.head, "success", f"No production release needed (tree {tree})", REQUEST_URL,
                    )
                else:
                    self.dispatch.assert_called_once_with(17, self.head)
                    self.assertEqual(self.status.call_args.args[1], "pending")

    def test_manual_refresh_requires_current_head_and_links_successful_attempt(self):
        with self.assertRaisesRegex(ValueError, "head changed"):
            self.manual_refresh(self.base)
        self.dispatch.assert_not_called()
        self.status.assert_not_called()

        self.manual_refresh(self.head)
        self.dispatch.assert_called_once_with(17, self.head)
        self.assertEqual(self.status.call_args.args[1], "pending")
        readiness.ready(self.completed, NOW)
        attempt_url = f"https://github.com/{REPOSITORY}/actions/runs/{self.manifest.run_id}/attempts/2"
        self.status.assert_called_with(
            self.head, "success", f"Production candidate ready (tree {self.manifest.build_tree})", attempt_url,
        )

    def test_new_base_with_same_head_cannot_receive_old_readiness(self):
        new_base = fixture_commit(self.repo, "advanced main", self.base)
        new_merge = fixture_commit(self.repo, "synthetic merge", new_base, self.head)
        git(self.repo, "update-ref", "refs/pull/17/merge", new_merge)
        self.pr["merge_commit_sha"] = new_merge
        self.pr["base"]["sha"] = self.main["object"]["sha"] = new_base
        self.assertEqual(git(self.repo, "rev-parse", f"{new_merge}^{{tree}}"), self.manifest.build_tree)
        with self.assertRaisesRegex(ValueError, "superseded by a different base or tree"):
            readiness.ready(self.completed, NOW)
        self.status.assert_not_called()

    def test_failed_or_mismatched_evidence_cannot_publish_readiness(self):
        self.run_record["conclusion"] = "failure"
        with self.assertRaisesRegex(ValueError, "successful attempt"):
            readiness.ready(self.completed, NOW)
        self.load_manifest.assert_not_called()
        self.run_record["conclusion"] = "success"
        self.load_manifest.return_value = replace(self.manifest, build_tree="f" * 40)
        with self.assertRaisesRegex(ValueError, "superseded by a different base or tree"):
            readiness.ready(self.completed, NOW)
        self.status.assert_not_called()



class DispatchTokenTests(unittest.TestCase):
    def test_dispatch_uses_the_app_token_not_the_workflow_token(self):
        env = {"GH_TOKEN": "workflow-token", "DISPATCH_TOKEN": "app-token"}
        with patch.dict("os.environ", env), patch("candidate_readiness.subprocess.run") as run:
            readiness._dispatch(17, "a" * 40)
        args, kwargs = run.call_args
        self.assertEqual(args[0][:3], ["gh", "workflow", "run"])
        self.assertEqual(kwargs["env"]["GH_TOKEN"], "app-token")

    def test_dispatch_without_app_token_never_calls_github(self):
        with patch.dict("os.environ", {"DISPATCH_TOKEN": ""}), patch("candidate_readiness.subprocess.run") as run:
            with self.assertRaisesRegex(ValueError, "DISPATCH_TOKEN"):
                readiness._dispatch(17, "a" * 40)
        run.assert_not_called()


if __name__ == "__main__":
    unittest.main()
