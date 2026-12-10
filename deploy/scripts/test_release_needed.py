"""Offline Git history fixtures for the production release-needed decision."""

import json
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest

from candidate_manifest import public_input_fingerprint
from release_needed import release_needed


class ReleaseNeededTests(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.repo = Path(temp.name)
        self.git("init", "--quiet")
        self.git("config", "user.name", "Release Fixture")
        self.git("config", "user.email", "release-fixture@example.invalid")
        self.git("config", "commit.gpgSign", "false")
        self.git("config", "core.hooksPath", ".git/fixture-hooks")
        self.write("README.md")
        self.write("web/src/app.ts")
        self.deployed = self.commit("Confirmed deployment")

        fixtures = Path(__file__).with_name("fixtures") / "candidate-manifest-v2"
        inputs = json.loads((fixtures / "public-inputs.json").read_bytes())
        self.build_args = inputs["build_args"]
        self.builder = {key: inputs[key] for key in ("buildx_version", "buildkit_version")}
        self.fingerprint = public_input_fingerprint(self.build_args, **self.builder)

    def git(self, *args):
        return subprocess.run(
            ["git", *args], cwd=self.repo, check=True, capture_output=True, text=True
        ).stdout.strip()

    def write(self, path, contents="fixture\n"):
        file = self.repo / path
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text(contents, encoding="utf-8")

    def commit(self, message):
        self.git("add", "--all")
        self.git("commit", "--quiet", "-m", message)
        return self.git("rev-parse", "HEAD")

    def classify(self, target_revision, **overrides):
        inputs = {
            "deployed_revision": self.deployed,
            "target_revision": target_revision,
            "deployed_public_input_sha256": self.fingerprint,
            "current_public_input_sha256": self.fingerprint,
        }
        return release_needed(self.repo, **(inputs | overrides))

    def test_docs_only_can_skip_with_matching_inputs(self):
        self.write("README.md", "updated documentation\n")
        self.write("specs/001-example/quickstart.md")
        target = self.commit("Document the app")
        self.assertFalse(self.classify(target))

        changed_args = self.build_args | {"VITE_FIREBASE_APP_ID": "1:0:web:different"}
        changed = public_input_fingerprint(changed_args, **self.builder)
        self.assertTrue(self.classify(target, current_public_input_sha256=changed))

    def test_release_runbook_and_decision_changes_can_skip_with_matching_inputs(self):
        self.write("deploy/ansible/production-image-release.md")
        self.commit("Update the release runbook")
        self.write("deploy/scripts/release_needed.py")
        self.write("deploy/scripts/test_release_needed.py")
        target = self.commit("Update the release-needed decision")
        self.assertFalse(self.classify(target))
        self.assertTrue(self.classify(target, current_public_input_sha256="f" * 64))

    def test_orchestrator_only_can_skip_with_matching_inputs(self):
        self.write("agent-orchestration/src/worker.ts")
        target = self.commit("Update the development worker")
        self.assertFalse(self.classify(target))

        changed = public_input_fingerprint(
            self.build_args, **(self.builder | {"buildkit_version": "v0.26.3"})
        )
        self.assertTrue(self.classify(target, current_public_input_sha256=changed))
        self.assertTrue(self.classify(target, current_public_input_sha256=None))
        self.assertTrue(self.classify(target, deployed_public_input_sha256=None))
        self.assertTrue(self.classify(
            target, deployed_public_input_sha256="invalid", current_public_input_sha256="invalid"
        ))

    def test_docs_after_failed_release_still_needs_evaluation(self):
        self.write("web/src/app.ts", "pending application change\n")
        pending = self.commit("Change web app without a successful deployment")
        self.write("deploy/ansible/production-image-release.md", "documentation follow-up\n")
        target = self.commit("Document the change")
        self.assertTrue(self.classify(target))
        self.assertFalse(self.classify(target, deployed_revision=pending))

    def test_deletion_and_rename_include_both_sides(self):
        for old, new in (
            ("web/src/app.ts", None),
            ("web/src/app.ts", "docs/old-app\nsource.md"),
            ("README.md", "web/src/help.md"),
        ):
            with self.subTest(old=old, new=new):
                self.git("switch", "--quiet", "--detach", self.deployed)
                if new is None:
                    (self.repo / old).unlink()
                else:
                    (self.repo / new).parent.mkdir(parents=True, exist_ok=True)
                    (self.repo / old).rename(self.repo / new)
                self.assertTrue(self.classify(self.commit("Remove or move a file")))

    def test_build_release_and_unknown_paths_need_evaluation(self):
        for path in (
            "deploy/Containerfile", ".dockerignore", "compose.yaml", "rust-toolchain.toml",
            "backend/Cargo.lock", "web/package-lock.json",
            "specs/001-example/contracts/README.md", "deploy/scripts/release.py",
            ".agent/policies/release.md", ".github/workflows/candidate.yml",
            "deploy/SECURITY_SCAN_POLICY.md", "deploy/ansible/other-runbook.md",
            "unclassified.md",
        ):
            with self.subTest(path=path):
                self.git("switch", "--quiet", "--detach", self.deployed)
                self.write(path)
                self.assertTrue(self.classify(self.commit("Change " + path)))

    def test_missing_or_unrelated_history_needs_evaluation(self):
        self.write("README.md", "unreleased documentation\n")
        target = self.commit("Document the app")
        self.assertTrue(self.classify(target, deployed_revision=None))
        self.assertTrue(self.classify(target, deployed_revision="f" * 40))
        self.assertTrue(self.classify("f" * 40))

        with TemporaryDirectory() as clone:
            self.git("clone", "--quiet", "--depth=1", self.repo.as_uri(), clone)
            self.assertTrue(release_needed(
                Path(clone),
                deployed_revision=self.deployed,
                target_revision=target,
                deployed_public_input_sha256=self.fingerprint,
                current_public_input_sha256=self.fingerprint,
            ))

        self.git("switch", "--quiet", "--detach", self.deployed)
        self.write("README.md", "independent documentation\n")
        diverged = self.commit("Independent change")
        self.assertTrue(self.classify(target, deployed_revision=diverged))

    def test_cli_prints_decision(self):
        command = [
            sys.executable, str(Path(__file__).with_name("release_needed.py")),
            "--repo", str(self.repo), "--target-revision", self.deployed,
            "--deployed-revision", self.deployed,
            "--current-public-input-sha256", self.fingerprint,
            "--deployed-public-input-sha256", self.fingerprint,
        ]
        result = subprocess.run(command, check=True, capture_output=True)
        self.assertEqual(json.loads(result.stdout), {"release_needed": False})
        result = subprocess.run(command[:-2], check=True, capture_output=True)
        self.assertEqual(json.loads(result.stdout), {"release_needed": True})


if __name__ == "__main__":
    unittest.main()
