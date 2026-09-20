#!/usr/bin/env python3
"""Regression tests for T300 SBOM wiring in `.github/workflows/ci.yml`."""

from __future__ import annotations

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
    "secret-scan.sh",
    "image-vuln-scan.sh",
    "record-image-digest.sh",
    "dependency-advisories.sh",
    "verify-quickstart-filters.sh",
)


class CiSbomWiringTests(unittest.TestCase):
    def setUp(self) -> None:
        self.text = CI_WORKFLOW.read_text(encoding="utf-8")

    def test_workflow_invokes_generate_sbom_after_root_compose_build(self) -> None:
        self.assertRegex(
            self.text,
            r"(?m)^\s+run:\s+docker compose build app\s*$",
        )
        self.assertRegex(
            self.text,
            r"(?m)^\s+run:\s+bash deploy/scripts/generate-sbom\.sh\s*$",
        )
        build_at = self.text.index("docker compose build app")
        generate_at = self.text.index("bash deploy/scripts/generate-sbom.sh")
        self.assertLess(build_at, generate_at)

    def test_sbom_job_does_not_use_runtime_compose_or_host_secrets(self) -> None:
        self.assertNotRegex(self.text, r"(?m)^\s+run:.*deploy/compose\.yaml")
        self.assertNotIn("docker.sock", self.text)
        self.assertNotIn("--env-file", self.text)
        self.assertNotIn("LEWO_POSTGRES_PASSWORD", self.text)
        self.assertNotIn("LEWO_KEY_MATERIAL", self.text)
        self.assertIn("contents: read", self.text)

    def test_sbom_artifacts_fail_closed_when_missing(self) -> None:
        self.assertIn("artifacts/security/sbom/", self.text)
        self.assertIn("if-no-files-found: error", self.text)

    def test_t298_verify_steps_remain_and_later_scans_stay_unwired(self) -> None:
        for command in T298_RUNS:
            with self.subTest(command=command):
                self.assertIn(command, self.text)
        for script in DEFERRED_RUNS:
            with self.subTest(script=script):
                self.assertNotRegex(
                    self.text,
                    rf"(?m)^\s+run:.*{script}",
                )


if __name__ == "__main__":
    unittest.main()
