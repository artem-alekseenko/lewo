#!/usr/bin/env python3
"""Regression tests for vulnerability scans in the shared image workflow."""

from __future__ import annotations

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


if __name__ == "__main__":
    unittest.main()
