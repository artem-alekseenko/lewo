#!/usr/bin/env python3
"""Regression tests for scripts/verify-agent-policies.py."""

from __future__ import annotations

import importlib.util
import json
import shutil
import tempfile
import unittest
from pathlib import Path
from typing import Any


def repo_root() -> Path:
    return Path(__file__).resolve().parents[2]


def load_verifier():
    script = repo_root() / "scripts" / "verify-agent-policies.py"
    spec = importlib.util.spec_from_file_location("verify_agent_policies", script)
    if spec is None or spec.loader is None:
        raise RuntimeError(f"unable to load verifier from {script}")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


VERIFIER = load_verifier()

SOURCE_LIST_KEYS = (
    "authoritative_sources",
    "operational_sources",
    "derived_artifacts",
    "validation_gates",
)


class AgentPolicyFixture:
    def __init__(self) -> None:
        self._tmpdir = tempfile.TemporaryDirectory(prefix="lewo-agent-policy-")
        self.root = Path(self._tmpdir.name)
        self.agent_dir = self.root / ".agent"
        shutil.copytree(repo_root() / ".agent", self.agent_dir)
        self._materialize_source_paths()

    def _materialize_source_paths(self) -> None:
        policy_set = self.read_json(".agent/policy-set.json")
        for key in SOURCE_LIST_KEYS:
            for item in policy_set.get(key, []):
                relative = item.get("path")
                if not isinstance(relative, str):
                    continue
                target = self.root / relative
                if target.exists():
                    continue
                original = repo_root() / relative
                if original.is_dir() or relative.endswith("/"):
                    target.mkdir(parents=True, exist_ok=True)
                else:
                    target.parent.mkdir(parents=True, exist_ok=True)
                    target.write_text("", encoding="utf-8")

    def close(self) -> None:
        self._tmpdir.cleanup()

    def read_json(self, relative: str) -> Any:
        return json.loads((self.root / relative).read_text(encoding="utf-8"))

    def write_json(self, relative: str, data: Any) -> None:
        path = self.root / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")

    def read_text(self, relative: str) -> str:
        return (self.root / relative).read_text(encoding="utf-8")

    def write_text(self, relative: str, text: str) -> None:
        path = self.root / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")

    def write_bytes(self, relative: str, data: bytes) -> None:
        path = self.root / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)

    def verify(self) -> list:
        return VERIFIER.verify_agent_dir(self.agent_dir, repo_root=self.root)

    def messages(self) -> list[str]:
        return [item.format() for item in self.verify()]


class VerifyAgentPoliciesTests(unittest.TestCase):
    def setUp(self) -> None:
        self.fixture = AgentPolicyFixture()

    def tearDown(self) -> None:
        self.fixture.close()

    def test_valid_policy_package_passes(self) -> None:
        diagnostics = self.fixture.verify()
        self.assertEqual(diagnostics, [])

    def test_real_repository_package_passes(self) -> None:
        root = repo_root()
        diagnostics = VERIFIER.verify_agent_dir(root / ".agent", repo_root=root)
        self.assertEqual(diagnostics, [])

    def test_duplicate_rule_id(self) -> None:
        path = ".agent/policies/core.md"
        text = self.fixture.read_text(path)
        text += (
            "\n### RV-CORE-001 — Duplicate identifier reused\n\n"
            "Duplicate rule ID must be rejected.\n"
        )
        self.fixture.write_text(path, text)
        messages = self.fixture.messages()
        self.assertTrue(any("duplicate rule ID RV-CORE-001" in msg for msg in messages))

    def test_missing_path_from_policy_set(self) -> None:
        policy_set = self.fixture.read_json(".agent/policy-set.json")
        policy_set["policies"].append(
            {
                "id": "missing-policy",
                "version": "1.0.0",
                "path": ".agent/policies/does-not-exist.md",
                "applies_to": ["executor"],
                "rule_id_prefix": "RV-MISSING",
                "purpose": "intentional missing path",
            }
        )
        self.fixture.write_json(".agent/policy-set.json", policy_set)
        messages = self.fixture.messages()
        self.assertTrue(
            any(
                "missing path from policies: .agent/policies/does-not-exist.md" in msg
                or "missing policy path: .agent/policies/does-not-exist.md" in msg
                for msg in messages
            )
        )

    def test_unknown_rule_id_in_finding(self) -> None:
        example = self.fixture.read_json(
            ".agent/examples/review-result.changes-required.json"
        )
        example["findings"][0]["rule_id"] = "RV-CORE-999"
        self.fixture.write_json(
            ".agent/examples/review-result.changes-required.json", example
        )
        messages = self.fixture.messages()
        self.assertTrue(
            any("RV-CORE-999" in msg and "not a known rule ID" in msg for msg in messages)
        )

    def test_accepted_with_blocking_finding(self) -> None:
        example = self.fixture.read_json(
            ".agent/examples/review-result.accepted.json"
        )
        example["findings"].append(
            {
                "id": "F099",
                "rule_id": "RV-CORE-008",
                "severity": "high",
                "category": "scope",
                "blocking": True,
                "file": "backend/src/lib.rs",
                "line_start": 1,
                "line_end": 1,
                "problem": "Unrelated product change.",
                "evidence": "Diff includes product code outside task scope.",
                "required_fix": "Revert the unrelated file.",
            }
        )
        self.fixture.write_json(
            ".agent/examples/review-result.accepted.json", example
        )
        messages = self.fixture.messages()
        self.assertTrue(
            any(
                "verdict accepted must not contain blocking findings" in msg
                for msg in messages
            )
        )

    def test_accepted_with_scope_violation(self) -> None:
        example = self.fixture.read_json(
            ".agent/examples/review-result.accepted.json"
        )
        example["scope_violations"] = [
            {
                "path": "backend/crates/language_profile/src/lib.rs",
                "description": "Edited outside assigned task scope.",
                "rule_id": "RV-CORE-008",
            }
        ]
        self.fixture.write_json(
            ".agent/examples/review-result.accepted.json", example
        )
        messages = self.fixture.messages()
        self.assertTrue(
            any(
                "verdict accepted must not contain scope_violations" in msg
                for msg in messages
            )
        )

    def test_changes_required_without_blocking_finding(self) -> None:
        example = self.fixture.read_json(
            ".agent/examples/review-result.changes-required.json"
        )
        for finding in example["findings"]:
            finding["severity"] = "info"
            finding["blocking"] = False
        example["commands_reviewed"] = [
            {
                "command": "git diff --check",
                "status": "passed",
                "required": True,
                "exit_code": 0,
                "output_ref": "artifacts/agent/git-diff-check.txt",
            }
        ]
        self.fixture.write_json(
            ".agent/examples/review-result.changes-required.json", example
        )
        messages = self.fixture.messages()
        self.assertTrue(
            any(
                "changes_required requires at least one blocking finding" in msg
                for msg in messages
            )
        )

    def test_critical_with_blocking_false(self) -> None:
        example = self.fixture.read_json(
            ".agent/examples/review-result.changes-required.json"
        )
        example["findings"][0]["severity"] = "critical"
        example["findings"][0]["blocking"] = False
        self.fixture.write_json(
            ".agent/examples/review-result.changes-required.json", example
        )
        messages = self.fixture.messages()
        self.assertTrue(
            any(
                "severity 'critical' requires blocking: true" in msg
                for msg in messages
            )
        )

    def test_low_with_blocking_true_rejected(self) -> None:
        example = self.fixture.read_json(
            ".agent/examples/review-result.accepted.json"
        )
        example["findings"] = [
            {
                "id": "F010",
                "rule_id": "RV-REVIEW-011",
                "severity": "low",
                "category": "maintainability",
                "blocking": True,
                "file": ".agent/README.md",
                "line_start": 1,
                "line_end": 2,
                "problem": "Stylistic note incorrectly marked blocking.",
                "evidence": "blocking true with severity low",
                "required_fix": "Set blocking false or raise severity with a real defect.",
            }
        ]
        # Keep accepted shape otherwise valid except this matrix violation.
        self.fixture.write_json(
            ".agent/examples/review-result.accepted.json", example
        )
        messages = self.fixture.messages()
        self.assertTrue(
            any(
                "severity 'low' requires blocking: false" in msg for msg in messages
            )
        )

    def test_passed_command_with_nonzero_exit_code(self) -> None:
        example = self.fixture.read_json(
            ".agent/examples/implementation-report.completed.json"
        )
        example["commands"][0]["exit_code"] = 2
        self.fixture.write_json(
            ".agent/examples/implementation-report.completed.json", example
        )
        messages = self.fixture.messages()
        self.assertTrue(
            any(
                "status passed but exit_code 2 is non-zero" in msg for msg in messages
            )
        )

    def test_failed_command_with_zero_exit_code(self) -> None:
        example = self.fixture.read_json(
            ".agent/examples/review-result.changes-required.json"
        )
        example["commands_reviewed"][1]["exit_code"] = 0
        self.fixture.write_json(
            ".agent/examples/review-result.changes-required.json", example
        )
        messages = self.fixture.messages()
        self.assertTrue(
            any("status failed but exit_code is 0" in msg for msg in messages)
        )

    def test_commit_created_false_with_commit_sha(self) -> None:
        example = self.fixture.read_json(
            ".agent/examples/implementation-report.completed.json"
        )
        example["git"]["commit_sha"] = "deadbeefcafebabe"
        self.fixture.write_json(
            ".agent/examples/implementation-report.completed.json", example
        )
        messages = self.fixture.messages()
        self.assertTrue(
            any(
                "commit_created is false but commit_sha is present" in msg
                for msg in messages
            )
        )

    def test_malformed_json(self) -> None:
        self.fixture.write_text(
            ".agent/examples/review-result.accepted.json",
            "{ this is not json\n",
        )
        messages = self.fixture.messages()
        self.assertTrue(any("malformed JSON" in msg for msg in messages))

    def test_diagnostics_have_stable_order(self) -> None:
        policy_set = self.fixture.read_json(".agent/policy-set.json")
        policy_set["policies"].append(
            {
                "id": "zzz-missing",
                "version": "1.0.0",
                "path": ".agent/policies/zzz-missing.md",
                "applies_to": ["executor"],
                "rule_id_prefix": "RV-ZZZ",
                "purpose": "missing",
            }
        )
        policy_set["policies"].insert(
            0,
            {
                "id": "aaa-missing",
                "version": "1.0.0",
                "path": ".agent/policies/aaa-missing.md",
                "applies_to": ["executor"],
                "rule_id_prefix": "RV-AAA",
                "purpose": "missing",
            },
        )
        self.fixture.write_json(".agent/policy-set.json", policy_set)

        first = self.fixture.messages()
        second = self.fixture.messages()
        self.assertEqual(first, second)
        self.assertEqual(first, sorted(first))

    def test_main_exit_code_success_for_real_package(self) -> None:
        code = VERIFIER.main([])
        self.assertEqual(code, 0)

    def test_main_exit_code_failure_for_broken_package(self) -> None:
        self.fixture.write_text(
            ".agent/policy-set.json",
            "{ broken\n",
        )
        code = VERIFIER.main(
            [
                "--agent-dir",
                str(self.fixture.agent_dir),
                "--repo-root",
                str(self.fixture.root),
            ]
        )
        self.assertEqual(code, 1)

    def test_completed_with_required_failed_command_rejected(self) -> None:
        example = self.fixture.read_json(
            ".agent/examples/implementation-report.completed.json"
        )
        example["commands"][0]["status"] = "failed"
        example["commands"][0]["exit_code"] = 1
        example["commands"][0]["output_ref"] = "artifacts/agent/failed.txt"
        self.fixture.write_json(
            ".agent/examples/implementation-report.completed.json", example
        )
        messages = self.fixture.messages()
        self.assertTrue(
            any(
                "status completed forbids required commands[0] with status 'failed'"
                in msg
                for msg in messages
            )
        )

    def test_completed_with_required_not_run_command_rejected(self) -> None:
        example = self.fixture.read_json(
            ".agent/examples/implementation-report.completed.json"
        )
        example["commands"][0]["status"] = "not_run"
        example["commands"][0]["exit_code"] = None
        example["commands"][0]["output_ref"] = None
        example["commands"][0]["notes"] = "Skipped without environment reason."
        self.fixture.write_json(
            ".agent/examples/implementation-report.completed.json", example
        )
        messages = self.fixture.messages()
        self.assertTrue(
            any(
                "status completed forbids required commands[0] with status 'not_run'"
                in msg
                for msg in messages
            )
        )

    def test_completed_with_nonempty_blockers_rejected(self) -> None:
        example = self.fixture.read_json(
            ".agent/examples/implementation-report.completed.json"
        )
        example["blockers"] = [
            {
                "description": "Should not appear on completed.",
                "category": "other",
                "rule_id": "RV-CORE-004",
            }
        ]
        self.fixture.write_json(
            ".agent/examples/implementation-report.completed.json", example
        )
        messages = self.fixture.messages()
        self.assertTrue(
            any(
                "status completed requires blockers to be empty" in msg
                for msg in messages
            )
        )

    def test_blocked_review_without_external_blockers_rejected(self) -> None:
        example = self.fixture.read_json(
            ".agent/examples/review-result.blocked.json"
        )
        example["external_blockers"] = []
        self.fixture.write_json(
            ".agent/examples/review-result.blocked.json", example
        )
        messages = self.fixture.messages()
        self.assertTrue(
            any(
                "verdict blocked requires a non-empty external_blockers array" in msg
                for msg in messages
            )
        )

    def test_blocked_review_with_only_ordinary_blocking_finding_rejected(self) -> None:
        example = self.fixture.read_json(
            ".agent/examples/review-result.blocked.json"
        )
        del example["external_blockers"]
        example["summary"] = (
            "Cannot continue because blocked conflict makes progress impossible."
        )
        self.fixture.write_json(
            ".agent/examples/review-result.blocked.json", example
        )
        messages = self.fixture.messages()
        self.assertTrue(
            any(
                "verdict blocked requires a non-empty external_blockers array" in msg
                for msg in messages
            )
        )
        self.assertFalse(
            any("summary explaining" in msg for msg in messages)
        )

    def test_accepted_with_external_blockers_rejected(self) -> None:
        example = self.fixture.read_json(
            ".agent/examples/review-result.accepted.json"
        )
        example["external_blockers"] = [
            {
                "description": "Should not appear on accepted.",
                "category": "environment",
                "rule_id": "RV-TEST-008",
            }
        ]
        self.fixture.write_json(
            ".agent/examples/review-result.accepted.json", example
        )
        messages = self.fixture.messages()
        self.assertTrue(
            any(
                "verdict accepted must not contain external_blockers" in msg
                for msg in messages
            )
        )

    def test_changes_required_with_external_blockers_rejected(self) -> None:
        example = self.fixture.read_json(
            ".agent/examples/review-result.changes-required.json"
        )
        example["external_blockers"] = [
            {
                "description": "Should not appear on changes_required.",
                "category": "environment",
                "rule_id": "RV-TEST-008",
            }
        ]
        self.fixture.write_json(
            ".agent/examples/review-result.changes-required.json", example
        )
        messages = self.fixture.messages()
        self.assertTrue(
            any(
                "verdict changes_required must not contain external_blockers" in msg
                for msg in messages
            )
        )

    def test_policy_version_mismatch_rejected(self) -> None:
        example = self.fixture.read_json(
            ".agent/examples/review-result.accepted.json"
        )
        example["policy_version"] = "9.9.9"
        self.fixture.write_json(
            ".agent/examples/review-result.accepted.json", example
        )
        messages = self.fixture.messages()
        self.assertTrue(
            any(
                "policy_version mismatch: expected '1.0.0' from policy-set.json, "
                "got '9.9.9'" in msg
                for msg in messages
            )
        )

    def test_passed_command_without_output_ref_rejected(self) -> None:
        impl = self.fixture.read_json(
            ".agent/examples/implementation-report.completed.json"
        )
        impl["commands"][0]["output_ref"] = None
        self.fixture.write_json(
            ".agent/examples/implementation-report.completed.json", impl
        )
        review = self.fixture.read_json(
            ".agent/examples/review-result.accepted.json"
        )
        review["commands_reviewed"][0]["output_ref"] = None
        self.fixture.write_json(
            ".agent/examples/review-result.accepted.json", review
        )
        messages = self.fixture.messages()
        self.assertTrue(
            any(
                "commands entry" in msg
                and "status passed but output_ref must be a non-empty string" in msg
                for msg in messages
            )
        )
        self.assertTrue(
            any(
                "commands_reviewed entry" in msg
                and "status passed but output_ref must be a non-empty string" in msg
                for msg in messages
            )
        )

    def test_failed_command_without_output_ref_rejected(self) -> None:
        example = self.fixture.read_json(
            ".agent/examples/review-result.changes-required.json"
        )
        example["commands_reviewed"][1]["output_ref"] = None
        self.fixture.write_json(
            ".agent/examples/review-result.changes-required.json", example
        )
        messages = self.fixture.messages()
        self.assertTrue(
            any(
                "status failed but output_ref must be a non-empty string" in msg
                for msg in messages
            )
        )

    def test_not_run_with_exit_code_rejected(self) -> None:
        example = self.fixture.read_json(
            ".agent/examples/implementation-report.blocked.json"
        )
        example["commands"][1]["exit_code"] = 1
        self.fixture.write_json(
            ".agent/examples/implementation-report.blocked.json", example
        )
        messages = self.fixture.messages()
        self.assertTrue(
            any(
                "status not_run but exit_code must be null" in msg for msg in messages
            )
        )

    def test_not_run_without_notes_rejected(self) -> None:
        example = self.fixture.read_json(
            ".agent/examples/implementation-report.blocked.json"
        )
        example["commands"][1]["notes"] = ""
        self.fixture.write_json(
            ".agent/examples/implementation-report.blocked.json", example
        )
        messages = self.fixture.messages()
        self.assertTrue(
            any(
                "status not_run but notes must be a non-empty explanation" in msg
                for msg in messages
            )
        )

    def test_absolute_path_in_policy_set_rejected(self) -> None:
        policy_set = self.fixture.read_json(".agent/policy-set.json")
        policy_set["authoritative_sources"].append(
            {
                "id": "absolute-bad",
                "path": "/tmp/lewo-absolute-policy-source.md",
                "role": "normative_requirements",
            }
        )
        self.fixture.write_json(".agent/policy-set.json", policy_set)
        messages = self.fixture.messages()
        self.assertTrue(
            any(
                "absolute path rejected" in msg
                and "/tmp/lewo-absolute-policy-source.md" in msg
                for msg in messages
            )
        )

    def test_parent_path_escape_in_policy_set_rejected(self) -> None:
        policy_set = self.fixture.read_json(".agent/policy-set.json")
        policy_set["operational_sources"].append(
            {
                "id": "escape-bad",
                "path": "../outside-repo.md",
                "role": "validation_entry_points",
            }
        )
        self.fixture.write_json(".agent/policy-set.json", policy_set)
        messages = self.fixture.messages()
        self.assertTrue(
            any(
                "must not contain '..' path segments" in msg
                and "../outside-repo.md" in msg
                for msg in messages
            )
        )

    def test_generated_path_in_authoritative_sources_rejected(self) -> None:
        """Exact overlap: same path in authoritative and derived."""
        policy_set = self.fixture.read_json(".agent/policy-set.json")
        derived_path = next(
            item["path"]
            for item in policy_set["derived_artifacts"]
            if item["id"] == "generated-contracts"
        )
        policy_set["authoritative_sources"].append(
            {
                "id": "misclassified-generated",
                "path": derived_path,
                "role": "normative_requirements",
            }
        )
        self.fixture.write_json(".agent/policy-set.json", policy_set)
        messages = self.fixture.messages()
        self.assertTrue(
            any(
                "path may not appear in both authoritative_sources and "
                "derived_artifacts" in msg
                and derived_path in msg
                for msg in messages
            )
        )
        self.assertFalse(
            any("missing path from authoritative_sources" in msg for msg in messages)
        )

    def test_authoritative_parent_of_derived_rejected(self) -> None:
        policy_set = self.fixture.read_json(".agent/policy-set.json")
        parent = "specs/001-language-profile-onboarding/contracts"
        child = "specs/001-language-profile-onboarding/contracts/generated"
        self.assertNotEqual(parent, child)
        (self.fixture.root / parent).mkdir(parents=True, exist_ok=True)
        (self.fixture.root / child).mkdir(parents=True, exist_ok=True)
        policy_set["authoritative_sources"].append(
            {
                "id": "contracts-parent-overlap",
                "path": parent,
                "role": "canonical_contracts",
            }
        )
        # Keep derived child; ensure it is present.
        if not any(item["path"] == child for item in policy_set["derived_artifacts"]):
            policy_set["derived_artifacts"].append(
                {
                    "id": "generated-contracts-child",
                    "path": child,
                    "role": "generated_derived",
                }
            )
        self.fixture.write_json(".agent/policy-set.json", policy_set)
        messages = self.fixture.messages()
        self.assertTrue(
            any(
                "authoritative_sources path must not be a parent of a "
                "derived_artifacts path" in msg
                and parent in msg
                and child in msg
                for msg in messages
            )
        )
        self.assertFalse(
            any(
                "path may not appear in both authoritative_sources and "
                "derived_artifacts" in msg
                for msg in messages
            )
        )

    def test_derived_parent_of_authoritative_rejected(self) -> None:
        policy_set = self.fixture.read_json(".agent/policy-set.json")
        parent = "specs/001-language-profile-onboarding/contracts"
        child = "specs/001-language-profile-onboarding/contracts/main.tsp"
        self.assertNotEqual(parent, child)
        (self.fixture.root / parent).mkdir(parents=True, exist_ok=True)
        child_path = self.fixture.root / child
        child_path.parent.mkdir(parents=True, exist_ok=True)
        child_path.write_text("", encoding="utf-8")
        policy_set["derived_artifacts"].append(
            {
                "id": "contracts-as-derived-parent",
                "path": parent,
                "role": "generated_derived",
            }
        )
        # authoritative already lists main.tsp; keep it.
        self.assertTrue(
            any(item["path"] == child for item in policy_set["authoritative_sources"])
        )
        self.fixture.write_json(".agent/policy-set.json", policy_set)
        messages = self.fixture.messages()
        self.assertTrue(
            any(
                "derived_artifacts path must not be a parent of an "
                "authoritative_sources path" in msg
                and parent in msg
                and child in msg
                for msg in messages
            )
        )

    def test_implementation_command_without_required_rejected(self) -> None:
        example = self.fixture.read_json(
            ".agent/examples/implementation-report.completed.json"
        )
        del example["commands"][0]["required"]
        self.fixture.write_json(
            ".agent/examples/implementation-report.completed.json", example
        )
        messages = self.fixture.messages()
        self.assertTrue(
            any(
                "commands[0] missing required boolean field 'required'" in msg
                for msg in messages
            )
        )
        self.assertFalse(any("malformed JSON" in msg for msg in messages))

    def test_review_command_without_required_rejected(self) -> None:
        example = self.fixture.read_json(
            ".agent/examples/review-result.accepted.json"
        )
        del example["commands_reviewed"][0]["required"]
        self.fixture.write_json(
            ".agent/examples/review-result.accepted.json", example
        )
        messages = self.fixture.messages()
        self.assertTrue(
            any(
                "commands_reviewed[0] missing required boolean field 'required'" in msg
                for msg in messages
            )
        )
        self.assertFalse(any("malformed JSON" in msg for msg in messages))

    def test_completed_with_empty_commands_rejected(self) -> None:
        example = self.fixture.read_json(
            ".agent/examples/implementation-report.completed.json"
        )
        example["commands"] = []
        self.fixture.write_json(
            ".agent/examples/implementation-report.completed.json", example
        )
        messages = self.fixture.messages()
        self.assertTrue(
            any(
                "status completed requires commands to contain at least one command"
                in msg
                for msg in messages
            )
        )

    def test_completed_without_required_commands_rejected(self) -> None:
        example = self.fixture.read_json(
            ".agent/examples/implementation-report.completed.json"
        )
        for command in example["commands"]:
            command["required"] = False
        self.fixture.write_json(
            ".agent/examples/implementation-report.completed.json", example
        )
        messages = self.fixture.messages()
        self.assertTrue(
            any(
                "status completed requires at least one commands entry with "
                "required: true" in msg
                for msg in messages
            )
        )
        self.assertFalse(
            any("missing required boolean field 'required'" in msg for msg in messages)
        )

    def test_accepted_with_empty_commands_rejected(self) -> None:
        example = self.fixture.read_json(
            ".agent/examples/review-result.accepted.json"
        )
        example["commands_reviewed"] = []
        self.fixture.write_json(
            ".agent/examples/review-result.accepted.json", example
        )
        messages = self.fixture.messages()
        self.assertTrue(
            any(
                "verdict accepted requires commands_reviewed to contain at least "
                "one command" in msg
                for msg in messages
            )
        )

    def test_accepted_without_required_commands_rejected(self) -> None:
        example = self.fixture.read_json(
            ".agent/examples/review-result.accepted.json"
        )
        for command in example["commands_reviewed"]:
            command["required"] = False
        self.fixture.write_json(
            ".agent/examples/review-result.accepted.json", example
        )
        messages = self.fixture.messages()
        self.assertTrue(
            any(
                "verdict accepted requires at least one commands_reviewed entry "
                "with required: true" in msg
                for msg in messages
            )
        )
        self.assertFalse(
            any("missing required boolean field 'required'" in msg for msg in messages)
        )

    def test_absolute_schema_path_is_not_read(self) -> None:
        outside_dir = Path(tempfile.mkdtemp(prefix="lewo-agent-outside-"))
        self.addCleanup(shutil.rmtree, outside_dir, ignore_errors=True)
        outside = outside_dir / "evil-schema.json"
        outside.write_text(
            "{ this is deliberately malformed UNIQUE_ABS_MARKER\n",
            encoding="utf-8",
        )
        policy_set = self.fixture.read_json(".agent/policy-set.json")
        policy_set["schemas"][0]["path"] = str(outside)
        self.fixture.write_json(".agent/policy-set.json", policy_set)
        messages = self.fixture.messages()
        self.assertTrue(
            any(
                "absolute path rejected" in msg and str(outside) in msg
                for msg in messages
            )
        )
        self.assertFalse(any("UNIQUE_ABS_MARKER" in msg for msg in messages))
        self.assertFalse(any("malformed JSON" in msg for msg in messages))

    def test_parent_escape_example_path_is_not_read(self) -> None:
        outside = self.fixture.root.parent / (
            f"lewo-agent-escape-{self.fixture.root.name}.json"
        )
        outside.write_text(
            "{ this is deliberately malformed UNIQUE_PARENT_MARKER\n",
            encoding="utf-8",
        )
        self.addCleanup(lambda: outside.unlink(missing_ok=True))
        policy_set = self.fixture.read_json(".agent/policy-set.json")
        policy_set["examples"][0]["path"] = f"../{outside.name}"
        self.fixture.write_json(".agent/policy-set.json", policy_set)
        messages = self.fixture.messages()
        self.assertTrue(
            any(
                "must not contain '..' path segments" in msg
                and f"../{outside.name}" in msg
                for msg in messages
            )
        )
        self.assertFalse(any("UNIQUE_PARENT_MARKER" in msg for msg in messages))
        self.assertFalse(any("malformed JSON" in msg for msg in messages))

    def test_symlink_escape_schema_path_is_not_read(self) -> None:
        outside_dir = Path(tempfile.mkdtemp(prefix="lewo-agent-symlink-"))
        self.addCleanup(shutil.rmtree, outside_dir, ignore_errors=True)
        outside = outside_dir / "evil-schema.json"
        outside.write_text(
            "{ this is deliberately malformed UNIQUE_SYMLINK_MARKER\n",
            encoding="utf-8",
        )
        link = self.fixture.agent_dir / "schemas" / "escape-link.schema.json"
        try:
            link.symlink_to(outside)
        except OSError as exc:  # pragma: no cover - platform limitation
            self.skipTest(f"symlink not supported: {exc}")
        policy_set = self.fixture.read_json(".agent/policy-set.json")
        policy_set["schemas"][0]["path"] = ".agent/schemas/escape-link.schema.json"
        self.fixture.write_json(".agent/policy-set.json", policy_set)
        messages = self.fixture.messages()
        self.assertTrue(
            any(
                "escapes repository root after resolve" in msg
                and "escape-link.schema.json" in msg
                for msg in messages
            )
        )
        self.assertFalse(any("UNIQUE_SYMLINK_MARKER" in msg for msg in messages))
        self.assertFalse(any("malformed JSON" in msg for msg in messages))

    def test_duplicate_separator_path_rejected(self) -> None:
        policy_set = self.fixture.read_json(".agent/policy-set.json")
        bad = "specs/001-language-profile-onboarding//quickstart.md"
        policy_set["operational_sources"][0]["path"] = bad
        self.fixture.write_json(".agent/policy-set.json", policy_set)
        messages = self.fixture.messages()
        self.assertTrue(
            any(
                "must be canonical repository-relative POSIX path" in msg
                and bad in msg
                and "specs/001-language-profile-onboarding/quickstart.md" in msg
                for msg in messages
            )
        )

    def test_dot_segment_path_rejected(self) -> None:
        policy_set = self.fixture.read_json(".agent/policy-set.json")
        bad = "specs/001-language-profile-onboarding/./quickstart.md"
        policy_set["operational_sources"][0]["path"] = bad
        self.fixture.write_json(".agent/policy-set.json", policy_set)
        messages = self.fixture.messages()
        self.assertTrue(
            any(
                "must be canonical repository-relative POSIX path" in msg
                and bad in msg
                for msg in messages
            )
        )

    def test_backslash_path_rejected(self) -> None:
        policy_set = self.fixture.read_json(".agent/policy-set.json")
        bad = "specs\\001-language-profile-onboarding\\quickstart.md"
        policy_set["operational_sources"][0]["path"] = bad
        self.fixture.write_json(".agent/policy-set.json", policy_set)
        messages = self.fixture.messages()
        self.assertTrue(
            any(
                "backslash rejected" in msg
                and "quickstart.md" in msg
                and "operational_sources[0].path" in msg
                for msg in messages
            )
        )
        self.assertFalse(any("malformed JSON" in msg for msg in messages))

    def test_leading_dot_slash_path_rejected(self) -> None:
        policy_set = self.fixture.read_json(".agent/policy-set.json")
        bad = "./specs/001-language-profile-onboarding/quickstart.md"
        policy_set["operational_sources"][0]["path"] = bad
        self.fixture.write_json(".agent/policy-set.json", policy_set)
        messages = self.fixture.messages()
        self.assertTrue(
            any(
                "must be canonical repository-relative POSIX path" in msg
                and bad in msg
                for msg in messages
            )
        )

    def test_invalid_utf8_returns_diagnostic_without_traceback(self) -> None:
        self.fixture.write_bytes(
            ".agent/policies/core.md",
            b"### RV-CORE-001 - Bad\n\n\xff\xfe invalid utf-8\n",
        )
        try:
            messages = self.fixture.messages()
        except UnicodeDecodeError as exc:  # pragma: no cover - failure mode
            self.fail(f"verifier raised UnicodeDecodeError: {exc}")
        self.assertTrue(any("invalid UTF-8" in msg for msg in messages))


if __name__ == "__main__":
    unittest.main()
