#!/usr/bin/env python3
"""Regression tests for SBOM generation in the shared image workflow."""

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


class CiSbomWiringTests(unittest.TestCase):
    def setUp(self) -> None:
        self.ci = CI_WORKFLOW.read_text(encoding="utf-8")
        self.text = IMAGE_WORKFLOW.read_text(encoding="utf-8")

    def test_workflow_invokes_generate_sbom_after_root_compose_build(self) -> None:
        self.assertRegex(
            self.text,
            r"(?m)^\s+docker compose build app\s*$",
        )
        self.assertRegex(
            self.text,
            r"(?m)^\s+bash deploy/scripts/generate-sbom\.sh\s*$",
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
        self.assertIn("contents: read", self.ci)

    def test_sbom_artifacts_fail_closed_when_missing(self) -> None:
        self.assertIn("artifacts/security/sbom/", self.text)
        self.assertIn("if-no-files-found: error", self.text)

    def test_only_successful_dispatch_uploads_attempt_specific_evidence(self) -> None:
        writer, upload = self.text.split("- name: Write candidate manifest and SBOM\n", 1)[1].split(
            "- name: Upload promotable candidate evidence\n", 1
        )
        guard = "if: ${{ success() && inputs.production }}"
        job_guard = self.text.split("\n  image:\n", 1)[1].split("    runs-on:", 1)[0]
        self.assertIn("github.event_name == 'workflow_dispatch'", job_guard)
        self.assertNotIn("production-release-inputs", self.text)
        self.assertIn(guard, writer)
        self.assertIn(guard, upload)
        self.assertIn("name: production-candidate-${{ github.run_attempt }}", upload)
        self.assertIn("path: ${{ runner.temp }}/production-candidate/", upload)
        self.assertIn("retention-days: 2", upload)
        self.assertIn("if-no-files-found: error", upload)

    def test_t298_verify_steps_remain(self) -> None:
        for command in T298_RUNS:
            with self.subTest(command=command):
                self.assertIn(command, self.ci)


if __name__ == "__main__":
    unittest.main()
