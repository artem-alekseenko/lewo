#!/usr/bin/env python3
"""Regression tests for vulnerability scans in the shared image workflow."""

from __future__ import annotations

import json
import os
import subprocess
import tempfile
import unittest
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]
CI_WORKFLOW = REPO_ROOT / ".github" / "workflows" / "ci.yml"
IMAGE_WORKFLOW = CI_WORKFLOW.with_name("check-image.yml")

T298_RUNS = (
    "bash scripts/contracts/verify-generated.sh",
    "cargo fmt --all -- --check",
    "cargo clippy --locked --workspace --all-targets --all-features -- -D warnings",
    "--test contract_dependency_probes",
    "--test contract_synchronization_failure_codes",
    "--test contract_typespec_schema_validation",
    "cargo test --locked --workspace --lib --bins architecture_",
    "cargo test --locked --workspace --all-features",
    "npm ci --prefix web",
    "npm run typecheck --prefix web",
    "npm run test:unit --prefix web",
    "npm run test:contract --prefix web",
)


class CiImageVulnScanWiringTests(unittest.TestCase):
    def setUp(self) -> None:
        self.ci = CI_WORKFLOW.read_text(encoding="utf-8")
        self.text = IMAGE_WORKFLOW.read_text(encoding="utf-8")

    def test_image_vuln_job_records_digest_and_scans_after_root_compose_build(self) -> None:
        self.assertRegex(
            self.text,
            r"(?m)^\s+docker compose build app\s*$",
        )
        self.assertRegex(
            self.text,
            r"(?m)^\s+bash deploy/scripts/record-image-digest\.sh\s*$",
        )
        self.assertRegex(
            self.text,
            r"(?m)^\s+run:\s+bash deploy/scripts/image-vuln-scan\.sh\s*$",
        )
        build_at = self.text.index("docker compose build app")
        digest_at = self.text.index("bash deploy/scripts/record-image-digest.sh")
        scan_at = self.text.index("bash deploy/scripts/image-vuln-scan.sh")
        self.assertLess(build_at, digest_at)
        self.assertLess(digest_at, scan_at)
        self.assertIn("artifacts/security/image-digest.txt", self.text)
        self.assertIn("artifacts/security/image-vuln-scan/", self.text)
        self.assertGreaterEqual(self.text.count("if-no-files-found: error"), 2)
        self.assertIn("SECURITY_SCAN_POLICY.md", self.ci)
        self.assertIn("ADR-0006", self.ci)
        self.assertIn("FR-SEC-005", self.ci)

    def test_all_image_checks_use_recorded_id_without_changing_publication_tag(self) -> None:
        binding = "LEWO_APP_IMAGE: ${{ steps.record-image-digest.outputs.image_id }}"
        for step_id in ("sbom", "scan-secrets", "scan-image"):
            with self.subTest(step=step_id):
                step = self.text.split(f"        id: {step_id}\n", 1)[1].split("      - name:", 1)[0]
                self.assertIn("steps.record-image-digest.outcome == 'success'", step)
                self.assertIn("        env:\n          " + binding, step)
        self.assertEqual(self.text.count(binding), 3)
        self.assertIn("printf 'LEWO_APP_IMAGE=%s\\n' \"$image\" >> \"$GITHUB_ENV\"", self.text)
        publish = self.text.split("        id: publish\n", 1)[1].split("      - name:", 1)[0]
        self.assertIn("LEWO_SCANNED_IMAGE_ID: ${{ steps.record-image-digest.outputs.image_id }}", publish)
        self.assertNotIn("LEWO_APP_IMAGE:", publish)
        self.assertIn("bash deploy/scripts/publish-production-image.sh", publish)

    def test_historical_vulnerability_report_removed_before_recording_id(self) -> None:
        record = self.text.split("        id: record-image-digest\n", 1)[1].split("      - name:", 1)[0]
        self.assertLess(record.index("rm -f -- artifacts/security/image-vuln-scan/image.json"),
                        record.index("bash deploy/scripts/record-image-digest.sh"))

    def test_workflow_does_not_reimplement_vulnerability_scanning(self) -> None:
        self.assertNotRegex(self.text, r"(?m)^\s+run:\s+trivy\b")
        self.assertNotIn("trivy-action", self.text)
        self.assertNotIn("aquasecurity/trivy-action", self.text)
        self.assertEqual(self.text.count("bash deploy/scripts/image-vuln-scan.sh"), 1)
        self.assertEqual(self.text.count("bash deploy/scripts/record-image-digest.sh"), 1)
        self.assertNotIn("image-vuln-scan.sh", self.ci)

    def test_image_vuln_job_uploads_available_evidence_when_scan_fails(self) -> None:
        digest_upload, report_upload = self.text.split(
            "      - name: Upload redacted image-vuln-scan evidence", 1
        )
        digest_upload = digest_upload.split("      - name: Upload immutable image digest", 1)[1]
        self.assertIn("!cancelled() && steps.record-image-digest.outcome == 'success'", digest_upload)
        self.assertIn("!cancelled() &&", report_upload)
        self.assertIn("steps.scan-image.outcome == 'success' ||", report_upload)
        self.assertRegex(
            report_upload,
            r"steps\.scan-image\.outcome == 'failure' &&\s+"
            r"hashFiles\('artifacts/security/image-vuln-scan/image\.json'\) != ''",
        )
        self.assertIn("path: artifacts/security/image-vuln-scan/image.json", report_upload)

    def test_t298_t300_t301_t303_steps_remain(self) -> None:
        for command in T298_RUNS:
            with self.subTest(command=command):
                self.assertIn(command, self.ci)
        self.assertIn("bash deploy/scripts/generate-sbom.sh", self.text)
        self.assertIn("docker compose build app", self.text)
        self.assertIn("bash deploy/scripts/dependency-advisories.sh", self.ci)
        self.assertIn("backend/deny.toml", self.ci)
        self.assertIn("bash deploy/scripts/secret-scan.sh", self.text)

    def test_image_vuln_job_does_not_use_runtime_compose_or_host_secrets(self) -> None:
        self.assertNotRegex(self.text, r"(?m)^\s+run:.*deploy/compose\.yaml")
        self.assertNotIn("docker.sock", self.text)
        self.assertNotIn("--env-file", self.text)
        self.assertNotIn("LEWO_POSTGRES_PASSWORD", self.text)
        self.assertNotIn("LEWO_KEY_MATERIAL", self.text)
        self.assertIn("contents: read", self.ci)

    def test_failed_candidate_check_blocks_publish_and_promotable_artifact(self) -> None:
        image_job = self.text.split("\n  image:\n", 1)[1]
        publish_at = image_job.index("- name: Publish and verify the scanned image")
        for check in ("id: sbom", "id: scan-secrets", "id: scan-image"):
            self.assertLess(image_job.index(check), publish_at)
        stages = image_job[publish_at:]
        self.assertNotIn("continue-on-error:", image_job)
        for name in ("Publish and verify the scanned image", "Write candidate manifest and SBOM",
                     "Upload promotable candidate evidence"):
            step = stages.split(f"- name: {name}\n", 1)[1].split("- name:", 1)[0]
            self.assertIn("if: ${{ success() && inputs.production", step)

        # A failed image check leaves no verified publisher output. Exercise the
        # actual evidence command with every other input present.
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            fixture = REPO_ROOT / "deploy/scripts/fixtures/candidate-manifest-v2"
            expected = json.loads((fixture / "manifest.json").read_text())
            workflow_sha = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=REPO_ROOT, text=True).strip()
            # Git reads the trusted fixture checkout while SBOM and evidence files stay temporary.
            git_dir = subprocess.check_output(["git", "rev-parse", "--absolute-git-dir"], cwd=REPO_ROOT, text=True).strip()
            sbom = root / "artifacts/security/sbom/application-image.cdx.json"
            sbom.parent.mkdir(parents=True)
            sbom.write_bytes((fixture / sbom.name).read_bytes())
            source = {key: expected[key] for key in ("repository", "pr_number", "head_sha", "base_sha", "build_sha", "build_tree")}
            env = os.environ | {
                "CANDIDATE_SOURCE": json.dumps(source | {"attempt": str(expected["run_attempt"])}),
                "GIT_DIR": git_dir,
                "GITHUB_REPOSITORY": expected["repository"],
                "GITHUB_RUN_ATTEMPT": str(expected["run_attempt"]),
                "GITHUB_RUN_ID": str(expected["run_id"]),
                "LOCAL_CONFIG_ID": expected["local_config_id"],
                "PUBLIC_INPUT_SHA256": expected["public_input_sha256"],
                "RUNNER_TEMP": tmp,
                "SBOM_SHA256": expected["sbom_sha256"],
                "SCANNED_AT": expected["scanned_at"],
                "VERIFIED_IMAGE_REF": "",
                "WORKFLOW_SHA": workflow_sha,
            }
            writer = stages.split("- name: Write candidate manifest and SBOM\n", 1)[1]
            run = writer.split("        run: ", 1)[1].splitlines()[0]
            run = run.replace("deploy/scripts/candidate_evidence.py", str(REPO_ROOT / "deploy/scripts/candidate_evidence.py"))
            result = subprocess.run(["bash", "-e", "-c", run], cwd=root, env=env, capture_output=True, text=True)
            output = root / "production-candidate"
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("Verified production image reference is required", result.stderr)
            self.assertFalse(output.exists())

            env["VERIFIED_IMAGE_REF"] = "ghcr.io/artem-alekseenko/lewo@" + expected["registry_manifest_digest"]
            rerun = subprocess.run(["bash", "-e", "-c", run], cwd=root,
                                   env=env | {"GITHUB_RUN_ATTEMPT": "999"}, capture_output=True, text=True)
            self.assertNotEqual(rerun.returncode, 0)
            self.assertIn("resolved in another attempt", rerun.stderr)
            self.assertFalse(output.exists())

            result = subprocess.run(["bash", "-e", "-c", run], cwd=root, env=env, capture_output=True, text=True)
            self.assertEqual(result.returncode, 0, result.stderr)
            manifest = json.loads((output / "manifest.json").read_text())
            self.assertEqual(manifest | {"workflow_sha": expected["workflow_sha"],
                                         "policy_sha256": expected["policy_sha256"]}, expected)
            self.assertEqual(manifest["workflow_sha"], workflow_sha)
            self.assertEqual((output / sbom.name).read_bytes(), sbom.read_bytes())


if __name__ == "__main__":
    unittest.main()
