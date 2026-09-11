#!/usr/bin/env python3
"""Regression tests for deploy/scripts/verify-zero-ai-media.py (T296)."""

from __future__ import annotations

import importlib.util
import io
import json
import tempfile
import tomllib
import unittest
from pathlib import Path
from typing import Any

SCRIPT = Path(__file__).with_name("verify-zero-ai-media.py")
COST_SCRIPT = Path(__file__).with_name("validate-feature-cost.py")
COMMITTED_INPUTS = (
    Path(__file__).resolve().parents[2] / "deploy" / "cost" / "feature-cost-inputs.yaml"
)
REPO_ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location("verify_zero_ai_media", SCRIPT)
if spec is None or spec.loader is None:
    raise RuntimeError(f"unable to load checker from {SCRIPT}")
checker = importlib.util.module_from_spec(spec)
spec.loader.exec_module(checker)
cost_spec = importlib.util.spec_from_file_location("validate_feature_cost", COST_SCRIPT)
if cost_spec is None or cost_spec.loader is None:
    raise RuntimeError(f"unable to load cost validator from {COST_SCRIPT}")
cost_validator = importlib.util.module_from_spec(cost_spec)
cost_spec.loader.exec_module(cost_validator)


def compact(
    interactive_p95_ms: Any = 400.0,
    save_p99_ms: Any = 800.0,
    extra: dict[str, Any] | None = None,
) -> dict[str, Any]:
    payload: dict[str, Any] = {
        "scenario": "onboarding_capacity",
        "concurrentSessions": 25,
        "interactiveP95Ms": interactive_p95_ms,
        "saveP99Ms": save_p99_ms,
        "completedSessions": 25,
        "thresholds": {"interactiveP95Ms": 2000, "saveP99Ms": 2000},
    }
    if extra:
        payload.update(extra)
    return payload


def k6_metrics(
    extra_metrics: dict[str, Any] | None = None,
    extra: dict[str, Any] | None = None,
    interactive_p95_ms: float = 400.0,
    save_p99_ms: float = 800.0,
) -> dict[str, Any]:
    metrics: dict[str, Any] = {
        "onboarding_interactive": {
            "type": "trend",
            "contains": "time",
            "values": {"p(95)": interactive_p95_ms, "count": 25},
        },
        "onboarding_save": {
            "type": "trend",
            "contains": "time",
            "values": {"p(99)": save_p99_ms, "count": 25},
        },
        "onboarding_sessions": {
            "type": "counter",
            "values": {"count": 25},
        },
        "http_reqs": {"type": "counter", "values": {"count": 100}},
    }
    if extra_metrics:
        metrics.update(extra_metrics)
    payload = {
        "root_group": {"name": "", "path": "", "id": "d41d8cd98f00b204e9800998ecf8427e"},
        "metrics": metrics,
        **compact(interactive_p95_ms, save_p99_ms),
    }
    if extra:
        payload.update(extra)
    return payload


def worksheet(
    approved_total: str = "10.00",
    operations: str = "0",
    usd: str = "0.00",
    include_ai_block: bool = True,
) -> str:
    block = ""
    if include_ai_block:
        block = (
            "paid_per_request_ai_media:\n"
            f"  operations_per_month: {operations}\n"
            f"  usd_per_month: {usd}\n"
            "  attribution: not_applicable\n"
        )
    return (
        'schema_version: "feature-cost-inputs/1"\n'
        "feature: language-profile-onboarding\n"
        "currency: USD\n"
        "scale:\n"
        "  first_year_users: 1000\n"
        "  concurrent_onboarding_sessions: 25\n"
        "ceiling_usd_per_month: 100\n"
        f"approved_total_usd_per_month: {approved_total}\n"
        "line_items:\n"
        "  - id: vps\n"
        "    applicable: true\n"
        f"    usd_per_month: {approved_total}\n"
        f"{block}"
    )


def write_temp(text: str, suffix: str = ".yaml") -> str:
    handle = tempfile.NamedTemporaryFile(
        "w", encoding="utf-8", suffix=suffix, delete=False
    )
    with handle:
        handle.write(text)
    return handle.name


def write_json(payload: dict[str, Any]) -> str:
    handle = tempfile.NamedTemporaryFile(
        "w", encoding="utf-8", suffix=".json", delete=False
    )
    with handle:
        json.dump(payload, handle)
    return handle.name


class VerifyZeroAiMediaTests(unittest.TestCase):
    def test_committed_repo_and_raw_k6_summary_pass(self) -> None:
        code, message = checker.evaluate(
            REPO_ROOT,
            COMMITTED_INPUTS,
            k6_metrics(),
            validator=cost_validator,
        )
        self.assertEqual(code, 0)
        self.assertIn("verify-zero-ai-media OK:", message)
        self.assertIn("no AI/media dependency or provider configuration", message)
        self.assertIn("capacity run has no AI/media metric", message)
        self.assertIn("operations_per_month=0", message)
        self.assertIn("USD 0.00", message)

    def test_cli_committed_paths_pass(self) -> None:
        path = write_json(k6_metrics())
        try:
            self.assertEqual(checker.main([path]), 0)
        finally:
            Path(path).unlink(missing_ok=True)

    def test_cli_compact_summary_fails_closed(self) -> None:
        stdin = io.StringIO(json.dumps(compact()))
        self.assertEqual(checker.main(["-"], stdin=stdin), 1)

    def test_identifier_image_generation_tokens_are_forbidden(self) -> None:
        self.assertTrue(checker.identifier_is_forbidden("image_generation_requests"))
        self.assertTrue(checker.identifier_is_forbidden("imageGenerationInvocations"))
        self.assertFalse(checker.identifier_is_forbidden("onboarding_interactive"))
        self.assertFalse(checker.identifier_is_forbidden("http_reqs"))

    def test_identifier_audio_video_voice_media_tokens_are_forbidden(self) -> None:
        self.assertTrue(checker.identifier_is_forbidden("audio_generation_requests"))
        self.assertTrue(checker.identifier_is_forbidden("video_generation_requests"))
        self.assertTrue(checker.identifier_is_forbidden("voice_generation_requests"))
        self.assertTrue(checker.identifier_is_forbidden("audioGenerationInvocations"))
        self.assertTrue(checker.identifier_is_forbidden("video_operations"))
        self.assertTrue(checker.identifier_is_forbidden("voice_invocations"))
        self.assertFalse(checker.identifier_is_forbidden("audio_level"))
        self.assertFalse(checker.identifier_is_forbidden("onboarding_interactive"))
        self.assertFalse(checker.identifier_is_forbidden("http_reqs"))

    def test_full_k6_metrics_without_ai_pass(self) -> None:
        code, message = checker.evaluate(
            REPO_ROOT,
            COMMITTED_INPUTS,
            k6_metrics(),
            validator=cost_validator,
        )
        self.assertEqual(code, 0)
        self.assertIn("verify-zero-ai-media OK:", message)

    def test_latency_over_sc007_does_not_fail_this_checker(self) -> None:
        code, message = checker.evaluate(
            REPO_ROOT,
            COMMITTED_INPUTS,
            k6_metrics(interactive_p95_ms=2500.0, save_p99_ms=4000.0),
            validator=cost_validator,
        )
        self.assertEqual(code, 0)
        self.assertNotIn("2500", message)
        self.assertNotIn("p95", message.lower())

    def test_cost_over_ceiling_with_zero_ai_still_passes_this_checker(self) -> None:
        path = write_temp(worksheet("150.00"))
        try:
            code, message = checker.evaluate(
                REPO_ROOT,
                Path(path),
                k6_metrics(),
                validator=cost_validator,
            )
        finally:
            Path(path).unlink(missing_ok=True)
        self.assertEqual(code, 0)
        self.assertNotIn("150", message)
        self.assertNotIn("USD 100", message)

    def test_empty_or_compact_capacity_summary_fails_closed(self) -> None:
        with self.assertRaises(checker.ZeroAiError) as empty:
            checker.verify_capacity_run({})
        self.assertIn("raw k6 capacity summary", str(empty.exception))
        with self.assertRaises(checker.ZeroAiError) as compact_only:
            checker.verify_capacity_run(compact())
        self.assertIn("raw k6 capacity summary", str(compact_only.exception))
        with self.assertRaises(checker.ZeroAiError) as no_metrics:
            checker.verify_capacity_run(
                {
                    "root_group": {
                        "name": "",
                        "path": "",
                        "id": "d41d8cd98f00b204e9800998ecf8427e",
                    },
                    "scenario": "onboarding_capacity",
                }
            )
        self.assertIn("metrics mapping", str(no_metrics.exception))

    def test_empty_root_group_and_empty_metric_values_fail_closed(self) -> None:
        empty_root = k6_metrics()
        empty_root["root_group"] = {}
        with self.assertRaises(checker.ZeroAiError) as empty_group:
            checker.verify_capacity_run(empty_root)
        self.assertIn("root_group run identity", str(empty_group.exception))

        missing_id = k6_metrics()
        missing_id["root_group"] = {"name": "", "path": "", "groups": {}, "checks": {}}
        with self.assertRaises(checker.ZeroAiError) as no_id:
            checker.verify_capacity_run(missing_id)
        self.assertIn("non-empty root_group run identity", str(no_id.exception))

        empty_metrics = k6_metrics()
        empty_metrics["metrics"]["onboarding_interactive"] = {}
        empty_metrics["metrics"]["onboarding_save"] = {}
        empty_metrics["metrics"]["onboarding_sessions"] = {}
        with self.assertRaises(checker.ZeroAiError) as empty_objects:
            checker.verify_capacity_run(empty_metrics)
        self.assertIn("non-empty object", str(empty_objects.exception))

        missing_values = k6_metrics()
        missing_values["metrics"]["onboarding_interactive"] = {
            "type": "trend",
            "contains": "time",
        }
        with self.assertRaises(checker.ZeroAiError) as no_values:
            checker.verify_capacity_run(missing_values)
        self.assertIn("values mapping", str(no_values.exception))

        empty_values = k6_metrics()
        empty_values["metrics"]["onboarding_sessions"] = {
            "type": "counter",
            "values": {},
        }
        with self.assertRaises(checker.ZeroAiError) as blank_values:
            checker.verify_capacity_run(empty_values)
        self.assertIn("values mapping", str(blank_values.exception))

        missing_count = k6_metrics()
        missing_count["metrics"]["onboarding_sessions"]["values"] = {"rate": 1.0}
        with self.assertRaises(checker.ZeroAiError) as no_count:
            checker.verify_capacity_run(missing_count)
        self.assertIn("required measurements", str(no_count.exception))
        self.assertIn("count", str(no_count.exception))

    def test_fabricated_empty_raw_summary_does_not_certify_zero_ai(self) -> None:
        payload = {
            "root_group": {},
            "metrics": {
                "onboarding_interactive": {},
                "onboarding_save": {},
                "onboarding_sessions": {},
            },
        }
        with self.assertRaises(checker.ZeroAiError):
            checker.evaluate(
                REPO_ROOT,
                COMMITTED_INPUTS,
                payload,
                validator=cost_validator,
            )

    def test_metrics_missing_onboarding_identity_fails_closed(self) -> None:
        payload = k6_metrics()
        del payload["metrics"]["onboarding_sessions"]
        with self.assertRaises(checker.ZeroAiError) as raised:
            checker.verify_capacity_run(payload)
        self.assertIn("onboarding_sessions", str(raised.exception))

    def test_firebase_ai_direct_package_is_forbidden(self) -> None:
        self.assertTrue(checker.package_is_forbidden("@firebase/ai"))
        self.assertTrue(checker.package_is_forbidden("node_modules/@firebase/ai"))
        self.assertTrue(checker.package_is_forbidden("openai"))
        self.assertTrue(checker.package_is_forbidden("async-openai"))
        self.assertTrue(checker.package_is_forbidden("@anthropic-ai/sdk"))
        self.assertTrue(checker.package_is_forbidden("ai"))
        self.assertFalse(checker.package_is_forbidden("firebase"))
        self.assertFalse(checker.package_is_forbidden("@firebase/auth"))

    def test_aws_polly_and_speech_packages_are_forbidden(self) -> None:
        self.assertTrue(checker.package_is_forbidden("aws-sdk-polly"))
        self.assertTrue(checker.package_is_forbidden("@aws-sdk/client-polly"))
        self.assertTrue(checker.package_is_forbidden("aws-sdk-transcribe"))
        self.assertTrue(checker.package_is_forbidden("@aws-sdk/client-transcribe"))
        self.assertTrue(checker.package_is_forbidden("microsoft-cognitiveservices-speech-sdk"))
        self.assertFalse(checker.package_is_forbidden("aws-sdk-s3"))
        self.assertFalse(checker.package_is_forbidden("aws-config"))
        self.assertFalse(checker.package_is_forbidden("aws-sdk-sts"))

    def test_firebase_ai_direct_manifest_dependency_fails(self) -> None:
        findings: list[str] = []
        checker.scan_packages(["vue", "@firebase/ai"], "web/package.json", findings)
        self.assertEqual(findings, ["web/package.json dependency @firebase/ai"])

    def test_firebase_ai_direct_lockfile_root_dependency_fails(self) -> None:
        findings: list[str] = []
        checker.scan_npm_lockfile(
            {
                "packages": {
                    "": {"dependencies": {"firebase": "12.16.0", "@firebase/ai": "2.13.1"}},
                    "node_modules/@firebase/ai": {"name": "@firebase/ai"},
                }
            },
            "web/package-lock.json",
            findings,
        )
        self.assertTrue(
            any(
                "web/package-lock.json dependency @firebase/ai" in item
                for item in findings
            )
        )

    def test_firebase_ai_transitive_lockfile_module_is_not_a_product_dependency(
        self,
    ) -> None:
        findings: list[str] = []
        checker.scan_npm_lockfile(
            {
                "packages": {
                    "": {"dependencies": {"firebase": "12.16.0"}},
                    "node_modules/firebase": {
                        "name": "firebase",
                        "dependencies": {"@firebase/ai": "2.13.1"},
                    },
                    "node_modules/@firebase/ai": {"name": "@firebase/ai"},
                }
            },
            "web/package-lock.json",
            findings,
        )
        self.assertEqual(findings, [])

    def test_transitive_openai_lockfile_module_is_still_forbidden(self) -> None:
        findings: list[str] = []
        checker.scan_npm_lockfile(
            {
                "packages": {
                    "": {"dependencies": {"vue": "3.5.40"}},
                    "node_modules/openai": {"name": "openai"},
                }
            },
            "web/package-lock.json",
            findings,
        )
        self.assertEqual(findings, ["web/package-lock.json dependency openai"])

    def test_openai_direct_dependency_fails(self) -> None:
        findings: list[str] = []
        checker.scan_packages(["vue", "openai"], "web/package.json", findings)
        self.assertEqual(findings, ["web/package.json dependency openai"])

    def test_aws_sdk_polly_cargo_manifest_dependency_fails(self) -> None:
        document = tomllib.loads(
            """
[package]
name = "lewo_api_runtime"
version = "0.1.0"

[dependencies]
aws-sdk-polly = "1.80.0"
tokio = { version = "1", features = ["rt-multi-thread"] }
"""
        )
        findings: list[str] = []
        checker.scan_packages(
            checker.dependency_names_from_toml(document),
            "backend/Cargo.toml",
            findings,
        )
        self.assertEqual(findings, ["backend/Cargo.toml dependency aws-sdk-polly"])

    def test_aws_sdk_polly_cargo_lockfile_package_fails(self) -> None:
        document = tomllib.loads(
            """
version = 4

[[package]]
name = "aws-config"
version = "1.8.0"

[[package]]
name = "aws-sdk-polly"
version = "1.80.0"

[[package]]
name = "aws-sdk-s3"
version = "1.90.0"
"""
        )
        findings: list[str] = []
        checker.scan_packages(
            checker.cargo_lock_package_names(document),
            "backend/Cargo.lock",
            findings,
        )
        self.assertEqual(findings, ["backend/Cargo.lock dependency aws-sdk-polly"])
        self.assertFalse(any("aws-sdk-s3" in item for item in findings))
        self.assertFalse(any("aws-config" in item for item in findings))

    def test_aws_polly_provider_configuration_fails(self) -> None:
        findings: list[str] = []
        checker.scan_text_config(
            "services:\n  app:\n    environment:\n"
            "      AWS_POLLY_REGION: ${AWS_POLLY_REGION}\n"
            "      AMAZON_POLLY_VOICE_ID: Joanna\n",
            "deploy/compose.yaml",
            findings,
        )
        self.assertTrue(any("AWS_POLLY_REGION" in item for item in findings))
        self.assertTrue(any("AMAZON_POLLY_VOICE_ID" in item for item in findings))
        findings.clear()
        checker.scan_text_config(
            "endpoint: https://polly.us-east-1.amazonaws.com\n",
            "deploy/compose.yaml",
            findings,
        )
        self.assertTrue(any("polly.us-east-1.amazonaws.com" in item for item in findings))
        findings.clear()
        checker.scan_text_config(
            "endpoint: https://transcribe.us-east-1.amazonaws.com\n",
            "deploy/compose.yaml",
            findings,
        )
        self.assertTrue(
            any("transcribe.us-east-1.amazonaws.com" in item for item in findings)
        )

    def test_openai_env_in_compose_fails(self) -> None:
        findings: list[str] = []
        checker.scan_text_config(
            "services:\n  app:\n    environment:\n      OPENAI_API_KEY: ${OPENAI_API_KEY}\n",
            "deploy/compose.yaml",
            findings,
        )
        self.assertTrue(any("OPENAI_API_KEY" in item for item in findings))

    def test_firebase_auth_config_is_not_ai_provider_configuration(self) -> None:
        findings: list[str] = []
        checker.scan_text_config(
            "VITE_FIREBASE_API_KEY: ${VITE_FIREBASE_API_KEY:?required}\n"
            "LEWO_FIREBASE_PROJECT_ID: demo\n",
            "deploy/compose.yaml",
            findings,
        )
        self.assertEqual(findings, [])

    def test_ai_metric_in_capacity_run_fails(self) -> None:
        payload = k6_metrics(
            extra_metrics={
                "ai_generation_requests": {"type": "counter", "values": {"count": 1}},
            }
        )
        findings = checker.verify_capacity_run(payload)
        self.assertTrue(any("ai_generation_requests" in item for item in findings))

    def test_image_generation_metric_in_capacity_run_fails(self) -> None:
        payload = k6_metrics(
            extra_metrics={
                "image_generation_requests": {"type": "counter", "values": {"count": 1}},
            }
        )
        findings = checker.verify_capacity_run(payload)
        self.assertTrue(any("image_generation_requests" in item for item in findings))

    def test_image_generation_invocation_key_fails(self) -> None:
        payload = k6_metrics(
            extra={"imageGenerationInvocations": 0},
            extra_metrics={
                "imageGenerationInvocations": {"type": "counter", "values": {"count": 0}},
            },
        )
        findings = checker.verify_capacity_run(payload)
        self.assertTrue(any("imageGenerationInvocations" in item for item in findings))

    def test_nonzero_audio_video_voice_capacity_metrics_fail(self) -> None:
        payload = k6_metrics(
            extra_metrics={
                "audio_generation_requests": {
                    "type": "counter",
                    "values": {"count": 1},
                },
                "video_generation_requests": {
                    "type": "counter",
                    "values": {"count": 4},
                },
                "voice_invocations": {"type": "counter", "values": {"count": 2}},
            }
        )
        findings = checker.verify_capacity_run(payload)
        self.assertTrue(any("audio_generation_requests" in item for item in findings))
        self.assertTrue(any("video_generation_requests" in item for item in findings))
        self.assertTrue(any("voice_invocations" in item for item in findings))

    def test_zero_count_audio_video_voice_capacity_metrics_fail(self) -> None:
        payload = k6_metrics(
            extra={
                "audio_generation_requests": 0,
                "video_generation_requests": 0,
                "voice_operations": 0,
            },
            extra_metrics={
                "audio_generation_requests": {
                    "type": "counter",
                    "values": {"count": 0},
                },
                "video_generation_requests": {
                    "type": "counter",
                    "values": {"count": 0},
                },
                "voice_operations": {"type": "counter", "values": {"count": 0}},
            },
        )
        findings = checker.verify_capacity_run(payload)
        self.assertTrue(any("audio_generation_requests" in item for item in findings))
        self.assertTrue(any("video_generation_requests" in item for item in findings))
        self.assertTrue(any("voice_operations" in item for item in findings))

    def test_zero_count_ai_record_still_fails(self) -> None:
        payload = k6_metrics(extra={"aiInvocations": 0, "paidMediaOperations": 0})
        findings = checker.verify_capacity_run(payload)
        self.assertTrue(any("aiInvocations" in item for item in findings))
        self.assertTrue(any("paidMediaOperations" in item for item in findings))

    def test_forbidden_url_in_capacity_run_fails(self) -> None:
        payload = k6_metrics(
            extra={"request": {"url": "https://api.openai.com/v1/chat/completions"}}
        )
        findings = checker.verify_capacity_run(payload)
        self.assertTrue(any("api.openai.com" in item for item in findings))

    def test_tts_import_in_application_source_fails(self) -> None:
        findings: list[str] = []
        checker.scan_text_config(
            'import OpenAI from "openai";\n',
            "web/src/app/ai.ts",
            findings,
        )
        self.assertTrue(any("AI/media import" in item for item in findings))
        findings.clear()
        checker.scan_text_config(
            'import { PollyClient } from "@aws-sdk/client-polly";\n',
            "web/src/app/tts.ts",
            findings,
        )
        self.assertTrue(any("AI/media import" in item for item in findings))

    def test_dynamic_firebase_ai_import_fails(self) -> None:
        findings: list[str] = []
        checker.scan_text_config(
            'const mod = await import("firebase/ai");\n',
            "web/src/app/ai.ts",
            findings,
        )
        self.assertTrue(any("AI/media import" in item for item in findings))
        findings.clear()
        checker.scan_text_config(
            "const mod = await import('@firebase/ai');\n",
            "web/src/app/ai.ts",
            findings,
        )
        self.assertTrue(any("AI/media import" in item for item in findings))

    def test_require_firebase_ai_import_fails(self) -> None:
        findings: list[str] = []
        checker.scan_text_config(
            'const ai = require("firebase/ai");\n',
            "web/src/app/ai.js",
            findings,
        )
        self.assertTrue(any("AI/media import" in item for item in findings))
        findings.clear()
        checker.scan_text_config(
            "const ai = require('@firebase/ai');\n",
            "web/src/app/ai.js",
            findings,
        )
        self.assertTrue(any("AI/media import" in item for item in findings))

    def test_firebase_auth_dynamic_import_is_not_ai_media_import(self) -> None:
        findings: list[str] = []
        checker.scan_text_config(
            'import { getAuth } from "firebase/auth";\n'
            'const auth = await import("firebase/auth");\n'
            'const compat = require("firebase/auth");\n',
            "web/src/app/firebase_init.ts",
            findings,
        )
        self.assertEqual(findings, [])

    def test_paid_operations_nonzero_fails(self) -> None:
        document = cost_validator.load_document(worksheet("10.00", operations="3", usd="0.00"))
        findings = checker.verify_cost_zeros(document, cost_validator)
        self.assertEqual(findings, ["paid_per_request_ai_media.operations_per_month=3 (must be 0)"])

    def test_paid_usd_nonzero_fails(self) -> None:
        document = cost_validator.load_document(worksheet("10.00", operations="0", usd="1.50"))
        findings = checker.verify_cost_zeros(document, cost_validator)
        self.assertEqual(
            findings,
            ["paid_per_request_ai_media.usd_per_month=USD 1.50 (must be USD 0.00)"],
        )

    def test_missing_paid_block_fails_closed(self) -> None:
        document = cost_validator.load_document(worksheet("10.00", include_ai_block=False))
        with self.assertRaises(checker.ZeroAiError) as raised:
            checker.verify_cost_zeros(document, cost_validator)
        self.assertIn("paid_per_request_ai_media must be a mapping", str(raised.exception))

    def test_evaluate_reports_nonzero_cost_operations(self) -> None:
        path = write_temp(worksheet("10.00", operations="9", usd="12.00"))
        try:
            code, message = checker.evaluate(
                REPO_ROOT,
                Path(path),
                k6_metrics(),
                validator=cost_validator,
            )
        finally:
            Path(path).unlink(missing_ok=True)
        self.assertEqual(code, 1)
        self.assertIn("verify-zero-ai-media FAIL:", message)
        self.assertIn("operations_per_month=9", message)
        self.assertIn("USD 12.00", message)

    def test_missing_k6_summary_fails_closed(self) -> None:
        self.assertEqual(
            checker.main(["/tmp/lewo-missing-k6-summary-t296.json"]),
            1,
        )

    def test_empty_or_invalid_summary_fails_closed(self) -> None:
        with self.assertRaises(checker.ZeroAiError):
            checker.load_json_object("", "k6 summary")
        with self.assertRaises(checker.ZeroAiError):
            checker.load_json_object("[]", "k6 summary")
        with self.assertRaises(checker.ZeroAiError):
            checker.load_json_object("{not json", "k6 summary")

    def test_checker_source_does_not_implement_latency_or_budget_gates(self) -> None:
        source = SCRIPT.read_text(encoding="utf-8")
        self.assertNotIn("INTERACTIVE_P95_LIMIT_MS", source)
        self.assertNotIn("SAVE_P99_LIMIT_MS", source)
        self.assertNotIn("CEILING_USD_PER_MONTH", source)
        self.assertNotIn("onboarding_interactive p95", source)
        self.assertIn("Does not evaluate SC-007 latency", source)
        self.assertIn("USD 100/month", source)


if __name__ == "__main__":
    unittest.main()
