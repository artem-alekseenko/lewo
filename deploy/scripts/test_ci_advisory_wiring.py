#!/usr/bin/env python3
"""Regression tests for T301 CI wiring of dependency advisories."""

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


class CiAdvisoryWiringTests(unittest.TestCase):
    def setUp(self) -> None:
        self.text = CI_WORKFLOW.read_text(encoding="utf-8")

    def test_workflow_invokes_dependency_advisories_script(self) -> None:
        self.assertRegex(
            self.text,
            r"(?m)^\s+run:\s+bash deploy/scripts/dependency-advisories\.sh\s*$",
        )
        self.assertIn("backend/deny.toml", self.text)

    def test_workflow_does_not_reimplement_advisory_evaluation(self) -> None:
        self.assertNotRegex(self.text, r"(?m)^\s+run:\s+cargo deny\b")
        self.assertNotRegex(self.text, r"(?m)^\s+run:\s+cargo-deny\b")
        self.assertNotRegex(self.text, r"(?m)^\s+run:\s+cargo audit\b")
        self.assertNotRegex(self.text, r"(?m)^\s+run:\s+cargo-audit\b")
        self.assertNotRegex(self.text, r"(?m)^\s+run:\s+npm audit\b")

    def test_t298_and_t300_steps_remain(self) -> None:
        for command in T298_RUNS:
            with self.subTest(command=command):
                self.assertIn(command, self.text)
        image_workflow = IMAGE_WORKFLOW.read_text(encoding="utf-8")
        self.assertIn("bash deploy/scripts/generate-sbom.sh", image_workflow)
        self.assertIn("docker compose build app", image_workflow)

    def test_advisories_job_does_not_use_host_secrets(self) -> None:
        self.assertNotIn("docker.sock", self.text)
        self.assertNotIn("--env-file", self.text)
        self.assertNotIn("LEWO_POSTGRES_PASSWORD", self.text)
        self.assertNotIn("LEWO_KEY_MATERIAL", self.text)
        self.assertIn("contents: read", self.text)


if __name__ == "__main__":
    unittest.main()
