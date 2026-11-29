#!/usr/bin/env python3
"""Regression tests for T305 image-vuln-scan wiring in `.github/workflows/ci.yml`."""

from __future__ import annotations

import re
import unittest
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]
CI_WORKFLOW = REPO_ROOT / ".github" / "workflows" / "ci.yml"

T298_RUNS = (
    "bash scripts/contracts/verify-generated.sh",
    "cargo fmt --all -- --check",
    "cargo clippy --locked --workspace --all-targets --all-features -- -D warnings",
    "cargo test --locked --workspace contract_",
    "cargo test --locked --workspace architecture_",
    "cargo test --locked --workspace --all-features",
    "npm ci --prefix web",
    "npm run typecheck --prefix web",
    "npm run test:unit --prefix web",
    "npm run test:contract --prefix web",
)


def job_block(text: str, job_id: str) -> str:
    match = re.search(
        rf"(?ms)^  {re.escape(job_id)}:\n(.*?)(?=\n  [A-Za-z0-9_-]+:|\Z)",
        text,
    )
    if match is None:
        raise AssertionError(f"missing CI job {job_id!r}")
    return match.group(1)


class CiImageVulnScanWiringTests(unittest.TestCase):
    def setUp(self) -> None:
        self.text = CI_WORKFLOW.read_text(encoding="utf-8")

    def test_image_vuln_job_records_digest_and_scans_after_root_compose_build(self) -> None:
        vuln_job = job_block(self.text, "image-vuln-scan")
        self.assertRegex(
            vuln_job,
            r"(?m)^\s+run:\s+docker compose build app\s*$",
        )
        self.assertRegex(
            vuln_job,
            r"(?m)^\s+run:\s+bash deploy/scripts/record-image-digest\.sh\s*$",
        )
        self.assertRegex(
            vuln_job,
            r"(?m)^\s+run:\s+bash deploy/scripts/image-vuln-scan\.sh\s*$",
        )
        build_at = vuln_job.index("docker compose build app")
        digest_at = vuln_job.index("bash deploy/scripts/record-image-digest.sh")
        scan_at = vuln_job.index("bash deploy/scripts/image-vuln-scan.sh")
        self.assertLess(build_at, digest_at)
        self.assertLess(digest_at, scan_at)
        self.assertIn("artifacts/security/image-digest.txt", vuln_job)
        self.assertIn("artifacts/security/image-vuln-scan/", vuln_job)
        self.assertGreaterEqual(vuln_job.count("if-no-files-found: error"), 2)
        self.assertIn("SECURITY_SCAN_POLICY.md", self.text)
        self.assertIn("ADR-0006", self.text)
        self.assertIn("FR-SEC-005", self.text)

    def test_workflow_does_not_reimplement_vulnerability_scanning(self) -> None:
        self.assertNotRegex(self.text, r"(?m)^\s+run:\s+trivy\b")
        self.assertNotIn("trivy-action", self.text)
        self.assertNotIn("aquasecurity/trivy-action", self.text)
        sbom_job = job_block(self.text, "sbom")
        secret_job = job_block(self.text, "secret-scan")
        self.assertNotIn("image-vuln-scan.sh", sbom_job)
        self.assertNotIn("record-image-digest.sh", sbom_job)
        self.assertNotIn("image-vuln-scan.sh", secret_job)
        self.assertNotIn("record-image-digest.sh", secret_job)

    def test_image_vuln_job_uploads_available_evidence_when_scan_fails(self) -> None:
        vuln_job = job_block(self.text, "image-vuln-scan")
        digest_upload, report_upload = vuln_job.split(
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
                self.assertIn(command, self.text)
        self.assertIn("bash deploy/scripts/generate-sbom.sh", self.text)
        self.assertIn("docker compose build app", self.text)
        self.assertIn("bash deploy/scripts/dependency-advisories.sh", self.text)
        self.assertIn("backend/deny.toml", self.text)
        self.assertIn("bash deploy/scripts/secret-scan.sh", self.text)

    def test_image_vuln_job_does_not_use_runtime_compose_or_host_secrets(self) -> None:
        self.assertNotRegex(self.text, r"(?m)^\s+run:.*deploy/compose\.yaml")
        self.assertNotIn("docker.sock", self.text)
        self.assertNotIn("--env-file", self.text)
        self.assertNotIn("LEWO_POSTGRES_PASSWORD", self.text)
        self.assertNotIn("LEWO_KEY_MATERIAL", self.text)
        self.assertIn("contents: read", self.text)


if __name__ == "__main__":
    unittest.main()
