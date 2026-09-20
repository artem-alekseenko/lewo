#!/usr/bin/env python3
"""Regression tests for T303 secret-scan wiring in `.github/workflows/ci.yml`."""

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

DEFERRED_RUNS = (
    "image-vuln-scan.sh",
    "record-image-digest.sh",
    "verify-quickstart-filters.sh",
)


def job_block(text: str, job_id: str) -> str:
    match = re.search(
        rf"(?ms)^  {re.escape(job_id)}:\n(.*?)(?=\n  [A-Za-z0-9_-]+:|\Z)",
        text,
    )
    if match is None:
        raise AssertionError(f"missing CI job {job_id!r}")
    return match.group(1)


class CiSecretScanWiringTests(unittest.TestCase):
    def setUp(self) -> None:
        self.text = CI_WORKFLOW.read_text(encoding="utf-8")

    def test_secret_scan_job_invokes_script_after_root_compose_build(self) -> None:
        secret_job = job_block(self.text, "secret-scan")
        self.assertRegex(
            secret_job,
            r"(?m)^\s+run:\s+docker compose build app\s*$",
        )
        self.assertRegex(
            secret_job,
            r"(?m)^\s+run:\s+bash deploy/scripts/secret-scan\.sh\s*$",
        )
        build_at = secret_job.index("docker compose build app")
        scan_at = secret_job.index("bash deploy/scripts/secret-scan.sh")
        self.assertLess(build_at, scan_at)
        self.assertIn("artifacts/security/secret-scan/", secret_job)
        self.assertIn("if-no-files-found: error", secret_job)
        self.assertIn("SECURITY_SCAN_POLICY.md", self.text)

    def test_workflow_does_not_reimplement_secret_scanning(self) -> None:
        self.assertNotRegex(self.text, r"(?m)^\s+run:\s+trivy\b")
        self.assertNotIn("trivy-action", self.text)
        self.assertNotIn("aquasecurity/trivy-action", self.text)
        sbom_job = job_block(self.text, "sbom")
        self.assertNotIn("secret-scan.sh", sbom_job)

    def test_t298_t300_t301_steps_remain(self) -> None:
        for command in T298_RUNS:
            with self.subTest(command=command):
                self.assertIn(command, self.text)
        self.assertIn("bash deploy/scripts/generate-sbom.sh", self.text)
        self.assertIn("docker compose build app", self.text)
        self.assertIn("bash deploy/scripts/dependency-advisories.sh", self.text)
        self.assertIn("backend/deny.toml", self.text)

    def test_later_scans_stay_unwired(self) -> None:
        for script in DEFERRED_RUNS:
            with self.subTest(script=script):
                self.assertNotRegex(
                    self.text,
                    rf"(?m)^\s+run:.*{script}",
                )

    def test_secret_scan_job_does_not_use_runtime_compose_or_host_secrets(self) -> None:
        self.assertNotRegex(self.text, r"(?m)^\s+run:.*deploy/compose\.yaml")
        self.assertNotIn("docker.sock", self.text)
        self.assertNotIn("--env-file", self.text)
        self.assertNotIn("LEWO_POSTGRES_PASSWORD", self.text)
        self.assertNotIn("LEWO_KEY_MATERIAL", self.text)
        self.assertIn("contents: read", self.text)


if __name__ == "__main__":
    unittest.main()
