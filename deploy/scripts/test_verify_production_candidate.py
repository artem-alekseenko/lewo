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
from textwrap import dedent
import unittest
from unittest.mock import patch
from zipfile import ZipFile

from candidate_evidence import policy_fingerprint
from candidate_manifest import CandidateManifest
from candidate_readiness import _run_url
from test_ci_production_promotion import ProductionPromotionFixture, guard_allows, utc
from test_resolve_candidate_source import fixture_commit, git
import verify_production_candidate as verifier


FIXTURES = Path(__file__).with_name("fixtures") / "candidate-manifest-v2"
NOW = datetime(2026, 12, 4, 10, tzinfo=timezone.utc)
REPOSITORY = verifier.REPOSITORY


class CandidateEvidenceFixture:
    def set_up_candidate(self):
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
        self.responses = {}
        self.set_destination(self.build)

    def mock_verification_services(self):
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
    def serve_evidence(self, manifest_bytes=None):
        stream = BytesIO()
        with ZipFile(stream, "w") as archive:
            archive.writestr("manifest.json", self.manifest.to_json() if manifest_bytes is None else manifest_bytes)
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


class VerifyProductionCandidateTests(CandidateEvidenceFixture, unittest.TestCase):
    def setUp(self):
        self.set_up_candidate()
        self.mock_verification_services()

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

    def test_policy_fingerprint_ignores_tests_and_fixtures_only(self):
        def commit(path, text):
            file = self.repo / path
            file.parent.mkdir(parents=True, exist_ok=True)
            file.write_text(text)
            git(self.repo, "add", path)
            git(self.repo, "-c", "user.name=fixture", "-c", "user.email=fixture@example.invalid",
                "commit", "--quiet", "-m", path)
            return git(self.repo, "rev-parse", "HEAD")

        base = commit("deploy/scripts/release.py", "policy\n")
        for path in ("deploy/scripts/test_release.py", "deploy/scripts/fixtures/sample.json",
                     "deploy/scripts/image_archive_test_fixtures.py"):
            with self.subTest(path=path):
                self.assertEqual(policy_fingerprint(self.repo, commit(path, path)), policy_fingerprint(self.repo, base))
        for path in ("deploy/scripts/release.py", "deploy/scripts/lib/helper.py",
                     ".github/workflows/production-candidate.yml"):
            with self.subTest(path=path):
                before = policy_fingerprint(self.repo, "HEAD")
                self.assertNotEqual(policy_fingerprint(self.repo, commit(path, path + " changed")), before)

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


class ProducerToDispatchTests(CandidateEvidenceFixture, ProductionPromotionFixture, unittest.TestCase):
    def setUp(self):
        super().setUp()
        self.set_up_candidate()
        scripts = Path(__file__).resolve().parent
        (self.repo / "deploy").mkdir()
        (self.repo / "deploy" / "scripts").symlink_to(scripts, target_is_directory=True)
        self.responses_file = self.root / "candidate-responses.json"
        self.archive_file = self.root / "candidate.zip"
        api = self.root / "candidate-api.py"
        api.write_text(dedent("""
            import json
            import os
            from pathlib import Path
            import sys

            endpoint = sys.argv[-1].split("/", 3)[3]
            assert sys.argv[4:-1] == (["--paginate", "--slurp"] if endpoint.endswith("?per_page=100") else [])
            if endpoint == os.environ["FIXTURE_ARCHIVE_ENDPOINT"]:
                sys.stdout.buffer.write(Path(os.environ["FIXTURE_ARCHIVE"]).read_bytes())
            else:
                print(json.dumps(json.loads(Path(os.environ["FIXTURE_RESPONSES"]).read_text())[endpoint]))
            """))
        driver = self.root / "verify-with-fixture-clock.py"
        driver.write_text(dedent("""
            from datetime import datetime
            import os
            from unittest.mock import patch
            import verify_production_candidate

            with patch("verify_production_candidate.datetime") as clock:
                clock.now.return_value = datetime.fromisoformat(os.environ["FIXTURE_NOW"])
                verify_production_candidate.main()
            """))
        self.env.update({
            "PYTHONPATH": str(scripts), "PYTHONDONTWRITEBYTECODE": "1",
            "FIXTURE_CANDIDATE_API": str(api), "FIXTURE_RESPONSES": str(self.responses_file),
            "FIXTURE_ARCHIVE": str(self.archive_file), "FIXTURE_VERIFIER_DRIVER": str(driver),
            "FIXTURE_ARCHIVE_ENDPOINT": f"actions/artifacts/{self.artifact['id']}/zip",
            "FIXTURE_NOW": NOW.isoformat(), "FIXTURE_IMAGE": json.dumps(self.image),
            "FIXTURE_IMAGE_REF": f"ghcr.io/{REPOSITORY}@{self.manifest.registry_manifest_digest}",
            "CONFIRMED_PRODUCTION": json.dumps({
                "revision": self.base, "public_input_sha256": self.fingerprint,
            }),
        })

        git(self.repo, "switch", "--quiet", "--detach", self.base)
        sbom = self.repo / "artifacts/security/sbom/application-image.cdx.json"
        sbom.parent.mkdir(parents=True)
        sbom.write_bytes(self.sbom)
        manifest = self.manifest
        self.responses_file.write_text(json.dumps({
            f"pulls/{manifest.pr_number}": self.pr | {
                "state": "open", "merged": False, "mergeable": True,
                "base": self.pr["base"] | {"sha": self.base},
            },
            "git/ref/heads/main": {"ref": "refs/heads/main", "object": {"type": "commit", "sha": self.base}},
        }))
        source = json.loads(subprocess.check_output(
            ["python3", "deploy/scripts/resolve_candidate_source.py", "--repository", REPOSITORY,
             "--pr-number", str(manifest.pr_number), "--expected-head", self.head],
            cwd=self.repo, env=self.env, text=True,
        ))
        builder_fingerprint = subprocess.check_output(
            ["python3", "deploy/scripts/candidate_evidence.py", "fingerprint"], cwd=self.repo, env=self.env, text=True,
        ).strip()
        produced = self.root / "production-candidate"
        subprocess.run(
            ["python3", "deploy/scripts/candidate_evidence.py", "write", str(produced)],
            cwd=self.repo, env=self.env | {
                "CANDIDATE_SOURCE": json.dumps(source | {"attempt": str(manifest.run_attempt)}),
                "WORKFLOW_SHA": manifest.workflow_sha, "GITHUB_RUN_ID": str(manifest.run_id),
                "GITHUB_RUN_ATTEMPT": str(manifest.run_attempt), "SCANNED_AT": manifest.scanned_at,
                "PUBLIC_INPUT_SHA256": builder_fingerprint, "SBOM_SHA256": manifest.sbom_sha256,
                "LOCAL_CONFIG_ID": manifest.local_config_id, "VERIFIED_IMAGE_REF": self.env["FIXTURE_IMAGE_REF"],
            }, check=True, capture_output=True, text=True,
        )
        self.manifest_bytes = (produced / "manifest.json").read_bytes()
        self.assertEqual(CandidateManifest.from_json(self.manifest_bytes), manifest)
        self.sbom = (produced / "application-image.cdx.json").read_bytes()

    def promote(self, outcome="deployed", receiver_run_id=123, **overrides):
        for file in (self.output, self.summary, self.payload):
            file.write_text("")
        event = {"ref": "refs/heads/main", "before": self.base, "after": self.destination}
        Path(self.env["GITHUB_EVENT_PATH"]).write_text(json.dumps(event))
        manifest = self.manifest
        env = {
            "GITHUB_SHA": self.destination, "FIXTURE_MAIN_TIP": self.destination,
            "FIXTURE_ACTIVITY": json.dumps([event | {"activity_type": "pr_merge", "timestamp": utc("12:00:00")}]),
            **overrides,
        }
        self.assert_passed(self.run_step(self.candidate, "Check the destination", **env))
        with self.serve_evidence(self.manifest_bytes):
            self.responses_file.write_text(json.dumps(self.responses))
            self.archive_file.write_bytes(self.archive)
            verified = self.run_step(self.candidate, "Resolve and verify the candidate for main", cwd=self.repo, **env)

        outputs = dict(line.split("=", 1) for line in self.output.read_text().splitlines())
        if not guard_allows(self.deployment, {
            "needs.prebuilt-candidate.result": "failure" if verified.returncode else "success",
            "needs.prebuilt-candidate.outputs.source_run": outputs.get("source_run", ""),
        }):
            self.assertEqual(self.payload.read_text(), "")
            return verified

        receiver_fields = self.release_result if outcome == "deployed" else {
            "schema_version": 1, "run_attempt": 1, "route": None,
        }
        receiver_result = receiver_fields | {
            "run_id": receiver_run_id,
            "outcome": outcome, "revision": self.destination, "digest": manifest.registry_manifest_digest,
            "source_run": manifest.run_id, "source_attempt": manifest.run_attempt,
        }
        return self.run_step(
            self.deployment, "Dispatch the production release and wait for verification",
            **env, SOURCE_RUN=outputs["source_run"], SOURCE_ATTEMPT=outputs["source_attempt"],
            EXPECTED_DIGEST=outputs["digest"], FIXTURE_RELEASE_RESULT=json.dumps(receiver_result),
            FIXTURE_RECEIVER_RUN_ID=str(receiver_run_id), FIXTURE_SERVER_RUN=json.dumps(
                self.server_run | {"id": receiver_run_id, "conclusion": "failure" if outcome == "failed" else "success"},
            ),
        )

    def test_produced_candidate_dispatch_and_repeat_have_identical_inputs(self):
        expected = {"ref": "main", "inputs": {
            "protocol_version": "2", "revision": self.destination,
            "source_run": str(self.manifest.run_id), "source_attempt": str(self.manifest.run_attempt),
        }}
        for receiver_run_id, outcome in ((123, "deployed"), (124, "unchanged")):
            with self.subTest(outcome=outcome):
                self.assert_passed(self.promote(outcome, receiver_run_id))
                self.assertEqual(json.loads(self.payload.read_text()), expected)
                self.assertIn(f'"run_id": {receiver_run_id}', self.summary.read_text())
                self.assertIn(f'"expected_digest": "{self.manifest.registry_manifest_digest}"', self.summary.read_text())
                self.assertIn(f'"outcome": "{outcome}"', self.summary.read_text())

    def test_expired_produced_candidate_never_dispatches(self):
        expiry = json.loads((FIXTURES / "rejections.json").read_bytes())["expired_at"]
        result = self.promote(FIXTURE_NOW=expiry)
        self.assert_passed(result)
        self.assertIn("scan has expired", result.stderr)
        self.assertIn("rebuild=true", self.output.read_text())
        self.assertNotIn("source_run=", self.output.read_text())
        self.assertEqual(self.payload.read_text(), "")

    def test_docs_after_failed_delivery_still_require_candidate_for_full_tree(self):
        self.assertEqual(self.promote("failed").returncode, 1)
        self.assertIn('"outcome": "failed"', self.summary.read_text())
        git(self.repo, "switch", "--quiet", "--detach", self.build)
        (self.repo / "README.md").write_text("Documentation follow-up\n")
        git(self.repo, "add", "README.md")
        tree = git(self.repo, "write-tree")
        docs = git(self.repo, "-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid",
                   "-c", "commit.gpgSign=false", "commit-tree", tree, "-p", self.build, "-m", "Document the change")
        self.assertEqual(git(self.repo, "diff", "--name-only", self.build, docs), "README.md")
        self.set_destination(docs)
        result = self.promote()
        self.assert_passed(result)
        self.assertIn("does not match the full destination tree", result.stderr)
        self.assertIn("building one for exact main", self.summary.read_text())
        self.assertIn("rebuild=true", self.output.read_text())
        self.assertEqual(self.payload.read_text(), "")


if __name__ == "__main__":
    unittest.main()
