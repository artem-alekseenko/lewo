"""Exercise promotion verification with Git objects and offline API fixtures."""

from contextlib import contextmanager, redirect_stdout
from dataclasses import replace
from datetime import datetime, timezone
import hashlib
from io import BytesIO, StringIO
import json
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch
from zipfile import ZipFile

from candidate_evidence import policy_fingerprint
from candidate_manifest import CandidateManifest
from candidate_readiness import _run_url
from test_resolve_candidate_source import fixture_commit, git
import verify_production_candidate as verifier


FIXTURES = Path(__file__).with_name("fixtures") / "candidate-manifest-v2"
NOW = datetime(2026, 12, 4, 10, tzinfo=timezone.utc)
REPOSITORY = verifier.REPOSITORY


class VerifyProductionCandidateTests(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.repo = Path(temp.name)
        git(self.repo, "init", "--quiet", "--object-format=sha1")
        git(self.repo, "remote", "add", "origin", self.repo.as_uri())
        self.base = fixture_commit(self.repo, "main before PR")
        self.head = fixture_commit(self.repo, "PR head", self.base)
        self.build = fixture_commit(self.repo, "candidate content", self.base, self.head)
        self.tree = git(self.repo, "rev-parse", f"{self.build}^{{tree}}")
        git(self.repo, "update-ref", "refs/pull/17/merge", self.build)
        self.manifest = replace(
            CandidateManifest.from_json((FIXTURES / "manifest.json").read_bytes()),
            pr_number=17, base_sha=self.base, head_sha=self.head, build_sha=self.build,
            build_tree=self.tree, workflow_sha=self.base, policy_sha256=policy_fingerprint(self.repo, self.base),
        )
        self.sbom = (FIXTURES / "application-image.cdx.json").read_bytes()

        self.run_path = f"actions/runs/{self.manifest.run_id}"
        self.attempt_path = f"{self.run_path}/attempts/{self.manifest.run_attempt}"
        repository = {"full_name": REPOSITORY, "id": 678}
        self.run = {
            "id": self.manifest.run_id, "run_attempt": self.manifest.run_attempt, "status": "completed",
            "conclusion": "success", "event": "workflow_dispatch", "head_branch": "main", "head_sha": self.base,
            "repository": repository, "head_repository": repository,
            "path": ".github/workflows/production-candidate.yml@main",
        }
        successful = {"status": "completed", "conclusion": "success"}
        upload = successful | {
            "name": "Upload promotable candidate evidence", "started_at": "2026-12-04T09:01:00Z",
            "completed_at": "2026-12-04T09:01:05Z",
        }
        self.jobs = [
            successful | {"name": name, "run_id": self.run["id"], "head_sha": self.base}
            for name in (
                "resolve", "Check candidate dependencies", "Build and publish verified candidate / Build production image",
                "Build and publish verified candidate / Build and check image",
            )
        ]
        self.jobs[-1]["steps"] = [upload]
        self.artifact = {
            "id": 540, "name": "production-candidate-2", "expired": False,
            "created_at": "2026-12-04T09:01:02Z",
            "workflow_run": {"id": self.run["id"], "head_branch": "main", "head_sha": self.base,
                             "repository_id": repository["id"], "head_repository_id": repository["id"]},
        }
        self.image = {
            "Descriptor": {"digest": self.manifest.registry_manifest_digest,
                           "platform": {"architecture": "amd64", "os": "linux"}},
            "OCIManifest": {"config": {"digest": self.manifest.local_config_id}},
        }
        self.enterContext(patch("resolve_candidate_source._github_bytes", side_effect=self.github))
        self.enterContext(patch("verify_production_candidate._github_bytes", side_effect=self.github))
        check_output = subprocess.check_output

        def process(argv, **kwargs):
            if argv[0] == "docker":
                self.assertEqual(argv[:4], ["docker", "manifest", "inspect", "--verbose"])
                self.assertEqual(argv[4], f"ghcr.io/{REPOSITORY}@{self.manifest.registry_manifest_digest}")
                return json.dumps(self.image).encode()
            return check_output(argv, **kwargs)

        self.enterContext(patch("verify_production_candidate.subprocess.check_output", side_effect=process))
        self.responses = {}
        self.set_destination(self.build)

    def set_destination(self, destination):
        self.destination = destination
        git(self.repo, "update-ref", "refs/heads/main", destination)
        status = {
            "context": "production-candidate/readiness", "state": "success",
            "target_url": _run_url(self.manifest.run_id, self.manifest.run_attempt),
        }
        self.pr = {
            "number": 17, "merged": True, "state": "closed", "merge_commit_sha": destination,
            "base": {"ref": "main", "repo": {"full_name": REPOSITORY}},
            "head": {"sha": self.head, "repo": {"full_name": REPOSITORY}},
        }
        self.responses.update({
            f"commits/{destination}/pulls?per_page=100": [[{"number": 17}]],
            "pulls/17": self.pr,
            f"commits/{self.head}/statuses?per_page=100": [[status]],
            "git/ref/heads/main": {"ref": "refs/heads/main", "object": {"type": "commit", "sha": destination}},
            self.run_path: self.run, self.attempt_path: self.run,
        })

    def github(self, endpoint, *options):
        path = endpoint.removeprefix(f"repos/{REPOSITORY}/")
        self.assertNotEqual(path, endpoint)
        self.assertEqual(options, ("--paginate", "--slurp") if path.endswith("?per_page=100") else ())
        if path == f"actions/artifacts/{self.artifact['id']}/zip":
            return self.archive
        return json.dumps(self.responses[path]).encode()

    @contextmanager
    def serve_evidence(self):
        stream = BytesIO()
        with ZipFile(stream, "w") as archive:
            archive.writestr("manifest.json", self.manifest.to_json())
            archive.writestr("application-image.cdx.json", self.sbom)
        self.archive = stream.getvalue()
        artifact = {"digest": f"sha256:{hashlib.sha256(self.archive).hexdigest()}",
                    "size_in_bytes": len(self.archive)} | self.artifact
        self.responses.setdefault(f"{self.run_path}/artifacts?per_page=100", [{"artifacts": [artifact]}])
        self.responses[f"{self.attempt_path}/jobs?per_page=100"] = [{"jobs": self.jobs}]
        try:
            yield
        finally:
            self.responses.pop(f"{self.run_path}/artifacts?per_page=100")

    def verify(self, *, recovery=None, now=NOW, fingerprint=None):
        with self.serve_evidence():
            return verifier.verify_candidate(
                self.repo, self.destination, fingerprint or self.manifest.public_input_sha256,
                recovery=recovery, now=now,
            )

    def test_merge_squash_and_rebase_bind_the_same_full_tree(self):
        squash = fixture_commit(self.repo, "candidate content", self.base)
        rebased_parent = fixture_commit(self.repo, "rebased first commit", self.base)
        rebase = fixture_commit(self.repo, "candidate content", rebased_parent)
        for strategy, destination in (("merge", self.build), ("squash", squash), ("rebase", rebase)):
            with self.subTest(strategy=strategy):
                self.set_destination(destination)
                self.assertEqual(self.verify(), {
                    "destination_sha": destination, "run_id": self.run["id"], "run_attempt": 2,
                    "registry_manifest_digest": self.manifest.registry_manifest_digest,
                })

    def test_multi_pr_push_requires_the_final_tree_and_an_unambiguous_pr(self):
        earlier = self.pr.copy()
        final = fixture_commit(self.repo, "another PR changed the tree", self.build)
        self.set_destination(final)
        self.responses["pulls/16"] = earlier | {"number": 16}
        self.responses[f"commits/{final}/pulls?per_page=100"] = [[{"number": 16}], [{"number": 17}]]
        with self.assertRaisesRegex(ValueError, "full destination tree"):
            self.verify()
        self.responses["pulls/16"]["merge_commit_sha"] = final
        with self.assertRaisesRegex(ValueError, "Expected one merged"):
            self.verify()

    def test_newest_readiness_controls_selection_even_with_older_success(self):
        path = f"commits/{self.head}/statuses?per_page=100"
        success = self.responses[path][0][0]
        older = success | {"target_url": _run_url(99, 1)}
        self.responses[path] = [[{"context": "other-check"}], [success, older]]
        self.assertEqual(self.verify()["run_id"], self.run["id"])
        self.responses[path][0].append(success | {"state": "pending"})
        with self.assertRaisesRegex(ValueError, "Missing successful readiness status"):
            self.verify()

    def test_status_pointer_cannot_promote_a_stale_head_or_another_attempt(self):
        self.pr["head"]["sha"] = self.base
        self.responses[f"commits/{self.base}/statuses?per_page=100"] = self.responses[
            f"commits/{self.head}/statuses?per_page=100"
        ]
        with self.assertRaisesRegex(ValueError, "final head"):
            self.verify()
        self.pr["head"]["sha"] = self.head
        self.responses[self.run_path] = self.run | {"run_attempt": 3}
        with self.assertRaisesRegex(ValueError, "successful attempt"):
            self.verify()

    def test_rejects_wrong_workflow_missing_job_or_artifact(self):
        self.responses[self.attempt_path] = self.run | {"path": ".github/workflows/check-image.yml@main"}
        with self.assertRaisesRegex(ValueError, "trusted main candidate workflow"):
            self.verify()
        self.responses[self.attempt_path] = self.run
        self.jobs[1]["conclusion"] = "skipped"
        with self.assertRaisesRegex(ValueError, "Check candidate dependencies"):
            self.verify()
        self.jobs[1]["conclusion"] = "success"
        self.responses[f"{self.run_path}/artifacts?per_page=100"] = [{"artifacts": []}]
        with self.assertRaisesRegex(ValueError, "unexpired candidate evidence"):
            self.verify()
        self.artifact["created_at"] = "2026-12-04T09:00:55Z"
        with self.assertRaisesRegex(ValueError, "attempt's upload step"):
            self.verify()

    def test_rejects_expiry_or_mutated_evidence_inputs(self):
        with self.assertRaisesRegex(ValueError, "expired"):
            self.verify(now=datetime(2026, 12, 5, 9, tzinfo=timezone.utc))
        with self.assertRaisesRegex(ValueError, "public input fingerprint mismatch"):
            self.verify(fingerprint="0" * 64)
        self.sbom += b"\n"
        with self.assertRaisesRegex(ValueError, "SBOM checksum mismatch"):
            self.verify()
        self.artifact["digest"] = "sha256:" + "0" * 64
        with self.assertRaisesRegex(ValueError, "archive digest mismatch"):
            self.verify()

    def test_rejects_inconsistent_source_policy_or_registry_digest(self):
        original = self.manifest
        self.manifest = replace(original, build_sha=self.head)
        with self.assertRaisesRegex(ValueError, "synthetic merge parents"):
            self.verify()
        self.manifest = replace(original, policy_sha256="0" * 64)
        with self.assertRaisesRegex(ValueError, "policy fingerprint mismatch"):
            self.verify()
        self.manifest = original
        self.image["Descriptor"]["digest"] = "sha256:" + "0" * 64
        with self.assertRaisesRegex(ValueError, "Registry digest"):
            self.verify()
        self.image["Descriptor"]["digest"] = original.registry_manifest_digest
        self.image["OCIManifest"]["config"]["digest"] = "sha256:" + "0" * 64
        with self.assertRaisesRegex(ValueError, "image config digest"):
            self.verify()

    def test_explicit_recovery_requires_exact_current_main(self):
        self.manifest = replace(self.manifest, pr_number=None, head_sha=None, base_sha=None)
        recovery = (self.run["id"], self.run["run_attempt"])
        self.responses.pop(f"commits/{self.destination}/pulls?per_page=100")
        self.assertEqual(self.verify(recovery=recovery)["destination_sha"], self.destination)
        self.responses["git/ref/heads/main"]["object"]["sha"] = self.base
        with self.assertRaisesRegex(ValueError, "no longer the main tip"):
            self.verify(recovery=recovery)
        self.set_destination(fixture_commit(self.repo, "candidate content", self.base))
        with self.assertRaisesRegex(ValueError, "exact destination commit"):
            self.verify(recovery=recovery)

    def test_cli_prints_only_verified_promotion_inputs(self):
        args = ["verify_production_candidate.py", "--repo", str(self.repo), "--destination", self.destination,
                "--public-input-sha256", self.manifest.public_input_sha256]
        output = StringIO()
        with (self.serve_evidence(), patch("sys.argv", args),
              patch("verify_production_candidate.datetime") as clock, redirect_stdout(output)):
            clock.now.return_value = NOW
            verifier.main()
        self.assertEqual(json.loads(output.getvalue()), {
            "destination_sha": self.destination, "run_id": self.run["id"], "run_attempt": 2,
            "registry_manifest_digest": self.manifest.registry_manifest_digest,
        })


if __name__ == "__main__":
    unittest.main()
