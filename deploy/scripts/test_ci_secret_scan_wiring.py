#!/usr/bin/env python3
"""Regression tests for secret scanning in the shared image workflow."""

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


class CiSecretScanWiringTests(unittest.TestCase):
    def setUp(self) -> None:
        self.ci = CI_WORKFLOW.read_text(encoding="utf-8")
        self.text = IMAGE_WORKFLOW.read_text(encoding="utf-8")

    def test_secret_scan_job_invokes_script_after_root_compose_build(self) -> None:
        self.assertRegex(
            self.text,
            r"(?m)^\s+docker compose build app\s*$",
        )
        self.assertRegex(
            self.text,
            r"(?m)^\s+bash deploy/scripts/secret-scan\.sh\s*$",
        )
        build_at = self.text.index("docker compose build app")
        scan_at = self.text.index("bash deploy/scripts/secret-scan.sh")
        self.assertLess(build_at, scan_at)
        self.assertIn("artifacts/security/secret-scan/", self.text)
        self.assertIn("if-no-files-found: error", self.text)
        self.assertIn("SECURITY_SCAN_POLICY.md", self.ci)

    def test_only_fresh_redacted_reports_are_uploaded_even_on_findings(self) -> None:
        record = self.text.split("        id: record-image-digest\n", 1)[1].split("      - name:", 1)[0]
        self.assertLess(record.index("rm -f -- artifacts/security/secret-scan/{repository,image}.json"),
                        record.index("bash deploy/scripts/record-image-digest.sh"))
        self.assertRegex(
            self.text,
            r"steps\.scan-secrets\.outcome == 'failure' &&\s+"
            r"hashFiles\('artifacts/security/secret-scan/\*\.json'\) != ''",
        )

    def test_failed_secret_scan_requires_both_fresh_reports_for_upload(self) -> None:
        upload = self.text.split("      - name: Upload redacted secret-scan evidence", 1)[1].split("      - name:", 1)[0]
        for report in ("repository.json", "image.json"):
            self.assertIn(f"hashFiles('artifacts/security/secret-scan/{report}') != ''", upload)

    def test_workflow_does_not_reimplement_secret_scanning(self) -> None:
        self.assertNotRegex(self.text, r"(?m)^\s+run:\s+trivy\b")
        self.assertNotIn("trivy-action", self.text)
        self.assertNotIn("aquasecurity/trivy-action", self.text)
        self.assertEqual(self.text.count("bash deploy/scripts/secret-scan.sh"), 1)
        self.assertNotIn("secret-scan.sh", self.ci)

    def test_candidate_scans_frozen_source_with_trusted_scripts(self) -> None:
        image_job = self.text.split("\n  image:\n", 1)[1]
        self.assertIn("inputs.production && github.workflow_sha", image_job)
        self.assertIn("ref: ${{ env.LEWO_BUILD_SHA }}\n          path: candidate-source", image_job)
        candidate_setup = image_job.split("- name: Verify candidate source and attempt before scanning", 1)[1]
        self.assertLess(candidate_setup.index('[[ "$BUILD_ATTEMPT" == "$GITHUB_RUN_ATTEMPT" ]]'),
                        candidate_setup.index("bash deploy/scripts/secret-scan.sh"))
        self.assertIn("LEWO_SCAN_SOURCE_ROOT=", candidate_setup)

    def test_t298_t300_t301_steps_remain(self) -> None:
        for command in T298_RUNS:
            with self.subTest(command=command):
                self.assertIn(command, self.ci)
        self.assertIn("bash deploy/scripts/generate-sbom.sh", self.text)
        self.assertIn("docker compose build app", self.text)
        self.assertIn("bash deploy/scripts/dependency-advisories.sh", self.ci)
        self.assertIn("backend/deny.toml", self.ci)

    def test_missing_candidate_build_is_safe_for_ordinary_ci(self) -> None:
        # GitHub evaluates expressions in this reusable job even when a
        # candidate-only step will be skipped.
        self.assertNotRegex(self.text, r"fromJSON\(inputs\.candidate_build\s*\)")

    def test_secret_scan_job_does_not_use_runtime_compose_or_host_secrets(self) -> None:
        self.assertNotRegex(self.text, r"(?m)^\s+run:.*deploy/compose\.yaml")
        self.assertNotIn("docker.sock", self.text)
        self.assertNotIn("--env-file", self.text)
        self.assertNotIn("LEWO_POSTGRES_PASSWORD", self.text)
        self.assertNotIn("LEWO_KEY_MATERIAL", self.text)
        self.assertIn("contents: read", self.ci)


if __name__ == "__main__":
    unittest.main()
