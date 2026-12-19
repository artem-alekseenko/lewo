#!/usr/bin/env python3
"""Regression tests for T306 quickstart-filter wiring in `.github/workflows/ci.yml`."""

from __future__ import annotations

import re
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

LIST_COMMAND = "bash deploy/scripts/verify-quickstart-filters.sh --list"
RUN_COMMAND = "bash deploy/scripts/verify-quickstart-filters.sh --run"

# Authoritative registry prefixes that T298 does not already invoke as
# dedicated `cargo test` run steps in the verify job. Workflow YAML must
# not reimplement per-filter discovery or execution for these prefixes.
NON_T298_FILTERS = (
    "auth_",
    "identity_",
    "eligibility_",
    "rate_limit_",
    "profile_domain_",
    "profile_postgres_",
    "profile_concurrency_",
    "operation_replay_",
    "operation_resurrection_",
    "screen_document_",
    "offline_sync_",
    "analytics_delivery_fault_",
    "experiment_assignment_",
    "exposure_timing_",
    "onboarding_event_idempotency_",
    "experiment_analysis_",
    "observability_",
    "fault_injection_",
    "owner_export_",
    "retention_",
    "deletion_contribution_",
)


def job_block(text: str, job_id: str) -> str:
    match = re.search(
        rf"(?ms)^  {re.escape(job_id)}:\n(.*?)(?=\n  [A-Za-z0-9_-]+:|\Z)",
        text,
    )
    if match is None:
        raise AssertionError(f"missing CI job {job_id!r}")
    return match.group(1)


def run_steps(job: str) -> list[str]:
    return re.findall(r"(?m)^\s+run:\s+(.+?)\s*$", job)


class CiQuickstartFilterWiringTests(unittest.TestCase):
    def setUp(self) -> None:
        self.text = CI_WORKFLOW.read_text(encoding="utf-8")
        self.job = job_block(self.text, "quickstart-filters")

    def test_filter_job_invokes_utility_list_then_run(self) -> None:
        steps = run_steps(self.job)
        self.assertEqual(steps.count(LIST_COMMAND), 1)
        # The filtered suites run once, inside the workspace tests.
        self.assertNotIn(RUN_COMMAND, self.text)
        self.assertNotIn("continue-on-error", self.job)

    def test_workspace_tests_skip_load_tests_unless_requested(self) -> None:
        verify = job_block(self.text, "verify")
        step = verify.split("- name: Rust workspace tests\n", 1)[1].split("\n      - ", 1)[0]
        self.assertIn("LOAD_TESTS: ${{ inputs.load_tests }}", step)
        self.assertIn("skip=(--skip contract_dependency_probe_)", step)
        self.assertIn('if [[ "$LOAD_TESTS" != true ]]; then', step)
        self.assertIn('cargo test --locked --workspace --all-features -- "${skip[@]}"', step)
        # The probes skipped here must still run in the contract_ step.
        self.assertIn("--test contract_dependency_probes", verify.split("- name: Rust workspace tests", 1)[0])

    def test_workflow_does_not_reimplement_per_filter_discovery(self) -> None:
        self.assertNotRegex(
            self.text,
            r"(?m)^\s+run:.*cargo test\b.*-- --list",
        )
        self.assertNotRegex(
            self.job,
            r"(?m)^\s+run:\s+cargo test\b",
        )
        for prefix in NON_T298_FILTERS:
            with self.subTest(prefix=prefix):
                self.assertNotRegex(
                    self.text,
                    rf"(?m)^\s+run:\s+cargo test\b.*{re.escape(prefix)}",
                )
        self.assertNotIn("artifacts/tests/quickstart-filter-discovery.txt", self.text)

    def test_t298_through_t305_steps_remain(self) -> None:
        for command in T298_RUNS:
            with self.subTest(command=command):
                self.assertIn(command, self.text)
        image_workflow = IMAGE_WORKFLOW.read_text(encoding="utf-8")
        self.assertIn("bash deploy/scripts/generate-sbom.sh", image_workflow)
        self.assertIn("docker compose build app", image_workflow)
        self.assertIn("bash deploy/scripts/dependency-advisories.sh", self.text)
        self.assertIn("backend/deny.toml", self.text)
        self.assertIn("bash deploy/scripts/secret-scan.sh", image_workflow)
        self.assertIn("bash deploy/scripts/record-image-digest.sh", image_workflow)
        self.assertIn("bash deploy/scripts/image-vuln-scan.sh", image_workflow)

    def test_filter_job_does_not_use_runtime_compose_or_host_secrets(self) -> None:
        self.assertNotRegex(self.text, r"(?m)^\s+run:.*deploy/compose\.yaml")
        self.assertNotIn("docker.sock", self.text)
        self.assertNotIn("--env-file", self.text)
        self.assertNotIn("LEWO_POSTGRES_PASSWORD", self.text)
        self.assertNotIn("LEWO_KEY_MATERIAL", self.text)
        self.assertIn("contents: read", self.text)


if __name__ == "__main__":
    unittest.main()
