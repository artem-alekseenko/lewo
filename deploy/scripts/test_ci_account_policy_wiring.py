#!/usr/bin/env python3
"""Regression tests for T023 account-policy contract, architecture, and security CI wiring."""

from __future__ import annotations

import unittest
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]
CI_WORKFLOW = REPO_ROOT / ".github" / "workflows" / "ci.yml"
IMAGE_WORKFLOW = CI_WORKFLOW.with_name("check-image.yml")
VERIFY_GENERATED = REPO_ROOT / "scripts" / "contracts" / "verify-generated.sh"

ACCOUNT_POLICY_LOCK = (
    "specs/004-registration-account-policy/contracts/package-lock.json"
)


class CiAccountPolicyWiringTests(unittest.TestCase):
    def setUp(self) -> None:
        self.workflow = CI_WORKFLOW.read_text(encoding="utf-8")
        self.verifier = VERIFY_GENERATED.read_text(encoding="utf-8")

    def test_contract_gate_covers_both_canonical_projects(self) -> None:
        self.assertIn("bash scripts/contracts/verify-generated.sh", self.workflow)
        self.assertNotRegex(self.workflow, r"(?m)^\s+run:\s+npm run generate\b")
        self.assertNotRegex(self.workflow, r"(?m)^\s+run:\s+tsp compile\b")
        self.assertIn(ACCOUNT_POLICY_LOCK, self.workflow)
        self.assertIn("node-version-file: .nvmrc", self.workflow)
        self.assertNotIn("node-version:", self.workflow)
        self.assertIn(
            "specs/001-language-profile-onboarding/contracts",
            self.verifier,
        )
        self.assertIn(
            "specs/004-registration-account-policy/contracts",
            self.verifier,
        )
        self.assertIn("openapi/lewo-onboarding.v1.openapi.yaml", self.verifier)
        self.assertIn("openapi/account-policy.v1.openapi.yaml", self.verifier)
        self.assertIn(
            'ACCOUNT_POLICY_NODE_VERSION="v$(tr -d \'[:space:]\' < "${REPO_ROOT}/.nvmrc")"',
            self.verifier,
        )
        self.assertIn(
            'versions/node/${ACCOUNT_POLICY_NODE_VERSION}/bin',
            self.verifier,
        )
        self.assertIn(
            '[[ "${node_version}" == "${ACCOUNT_POLICY_NODE_VERSION}" ]]',
            self.verifier,
        )
        self.assertIn("npm_config_engine_strict=true", self.verifier)

    def test_architecture_boundaries_are_explicit_ci_steps(self) -> None:
        self.assertIn(
            "cargo test --locked --workspace --lib --bins architecture_",
            self.workflow,
        )
        self.assertIn(
            "cargo test --locked --package lewo_tests --test architecture_module_boundaries -- architecture_module_namespaces_exist_for_each_domain_crate",
            self.workflow,
        )
        self.assertIn(
            "cargo test --locked --package lewo_tests --test architecture_schema_sql_boundaries -- architecture_schema_ownership_policy_map_is_deterministic architecture_module_sources_respect_schema_ownership",
            self.workflow,
        )
        self.assertIn(
            "cargo test --locked --package lewo_tests --test architecture_composition_boundaries -- architecture_composition_sources_forbid_infrastructure_and_sqlx_row_types",
            self.workflow,
        )

    def test_security_checks_stay_in_authoritative_commands(self) -> None:
        image_workflow = IMAGE_WORKFLOW.read_text(encoding="utf-8")
        self.assertRegex(
            image_workflow,
            r"(?m)^\s+bash deploy/scripts/secret-scan\.sh\s*$",
        )
        self.assertIn(
            "cargo test --locked --package account_policy --test us2_role_isolation_restore_rights_and_cli_redaction -- account_policy_sources_do_not_query_foreign_schemas cli_capture_redacts_uid_email_token_password_and_key_material",
            self.workflow,
        )
        self.assertIn(
            "cargo test --locked --package account_policy --test us1_access_consent_and_schema_fixtures -- schema_fixtures_reject_external_identifiers_and_empty_eligible_registry",
            self.workflow,
        )
        self.assertIn("cargo test --locked --workspace --all-features", self.workflow)
        self.assertNotRegex(self.workflow, r"(?m)^\s+run:\s+trivy\b")


if __name__ == "__main__":
    unittest.main()
