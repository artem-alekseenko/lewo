#!/usr/bin/env python3
"""Regression tests for deploy/scripts/parse-k6-thresholds.py (T293 / SC-007)."""

from __future__ import annotations

import importlib.util
import io
import json
import tempfile
import unittest
from pathlib import Path
from typing import Any

SCRIPT = Path(__file__).with_name("parse-k6-thresholds.py")
spec = importlib.util.spec_from_file_location("parse_k6_thresholds", SCRIPT)
if spec is None or spec.loader is None:
    raise RuntimeError(f"unable to load parser from {SCRIPT}")
parser = importlib.util.module_from_spec(spec)
spec.loader.exec_module(parser)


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
    interactive_p95_ms: float = 400.0,
    save_p99_ms: float = 800.0,
    extra_metrics: dict[str, Any] | None = None,
) -> dict[str, Any]:
    metrics: dict[str, Any] = {
        "onboarding_interactive": {
            "type": "trend",
            "contains": "time",
            "values": {
                "avg": 200.0,
                "min": 50.0,
                "med": 180.0,
                "max": 900.0,
                "p(95)": interactive_p95_ms,
                "p(99)": interactive_p95_ms + 10.0,
                "count": 25,
            },
            "thresholds": {"p(95)<2000": {"ok": interactive_p95_ms < 2000}},
        },
        "onboarding_save": {
            "type": "trend",
            "contains": "time",
            "values": {
                "avg": 300.0,
                "min": 80.0,
                "med": 250.0,
                "max": 1100.0,
                "p(95)": save_p99_ms - 20.0,
                "p(99)": save_p99_ms,
                "count": 25,
            },
            "thresholds": {"p(99)<2000": {"ok": save_p99_ms < 2000}},
        },
        "onboarding_sessions": {
            "type": "counter",
            "values": {"count": 25},
            "thresholds": {"count==25": {"ok": True}},
        },
        "checks": {
            "type": "rate",
            "values": {"rate": 1.0},
            "thresholds": {"rate==1": {"ok": True}},
        },
    }
    if extra_metrics:
        metrics.update(extra_metrics)
    return {"root_group": {"name": "", "path": "", "id": "d41d8cd98f00b204e9800998ecf8427e"}, "metrics": metrics}


class ParseK6ThresholdsTests(unittest.TestCase):
    def test_compact_summary_under_gates_passes(self) -> None:
        code, message = parser.evaluate(compact(1999.999, 1999.999))
        self.assertEqual(code, 0)
        self.assertIn("parse-k6-thresholds OK:", message)
        self.assertIn("1999.999", message)

    def test_interactive_p95_at_two_seconds_fails(self) -> None:
        code, message = parser.evaluate(compact(2000.0, 100.0))
        self.assertEqual(code, 1)
        self.assertIn("parse-k6-thresholds FAIL:", message)
        self.assertIn("onboarding_interactive p(95)=2000ms exceeds 2000ms", message)
        self.assertNotIn("onboarding_save p(99)=100ms exceeds", message)

    def test_save_p99_above_two_seconds_fails(self) -> None:
        code, message = parser.evaluate(compact(100.0, 2000.1))
        self.assertEqual(code, 1)
        self.assertIn("onboarding_save p(99)=2000.1ms exceeds 2000ms", message)

    def test_full_k6_metrics_under_gates_pass(self) -> None:
        code, message = parser.evaluate(k6_metrics(412.5, 880.25))
        self.assertEqual(code, 0)
        self.assertIn("412.5ms", message)
        self.assertIn("880.25ms", message)

    def test_full_k6_metrics_override_compact_fields(self) -> None:
        payload = k6_metrics(2500.0, 100.0)
        payload["interactiveP95Ms"] = 100.0
        payload["saveP99Ms"] = 100.0
        code, message = parser.evaluate(payload)
        self.assertEqual(code, 1)
        self.assertIn("onboarding_interactive p(95)=2500ms exceeds 2000ms", message)

    def test_does_not_fail_on_monthly_cost_or_ai_fields(self) -> None:
        payload = compact(
            150.0,
            200.0,
            extra={
                "monthlyCostUsd": 10_000.0,
                "approvedBudgetUsd": 100.0,
                "aiInvocations": 12,
                "paidMediaOperations": 3,
                "zeroAiMedia": False,
            },
        )
        payload.update(
            k6_metrics(
                150.0,
                200.0,
                extra_metrics={
                    "ai_generation_requests": {"type": "counter", "values": {"count": 9}},
                    "tts_invocations": {"type": "counter", "values": {"count": 4}},
                },
            )
        )
        code, message = parser.evaluate(payload)
        self.assertEqual(code, 0)
        self.assertNotIn("cost", message.lower())
        self.assertNotIn("ai", message.lower())
        self.assertNotIn("media", message.lower())

    def test_latency_fail_is_independent_of_cost_under_budget(self) -> None:
        code, message = parser.evaluate(
            compact(2500.0, 100.0, extra={"monthlyCostUsd": 12.0, "aiInvocations": 0})
        )
        self.assertEqual(code, 1)
        self.assertIn("onboarding_interactive", message)
        self.assertNotIn("12.0", message)
        self.assertNotIn("monthly", message.lower())

    def test_missing_measurements_fail_closed(self) -> None:
        with self.assertRaises(parser.ParseError) as raised:
            parser.extract_latencies({"scenario": "onboarding_capacity"})
        self.assertIn("missing measured latency", str(raised.exception))

    def test_null_compact_measurements_fail_closed(self) -> None:
        with self.assertRaises(parser.ParseError):
            parser.extract_latencies(compact(None, None))

    def test_negative_or_non_finite_measurements_fail_closed(self) -> None:
        with self.assertRaises(parser.ParseError):
            parser.extract_latencies(compact(-1.0, 100.0))
        with self.assertRaises(parser.ParseError):
            parser.extract_latencies(compact(float("nan"), 100.0))
        with self.assertRaises(parser.ParseError):
            parser.extract_latencies(compact(float("inf"), 100.0))

    def test_invalid_json_fails_closed(self) -> None:
        with self.assertRaises(parser.ParseError):
            parser.load_payload("{not json")
        with self.assertRaises(parser.ParseError):
            parser.load_payload("[]")
        with self.assertRaises(parser.ParseError):
            parser.load_payload("")

    def test_cli_file_and_stdin(self) -> None:
        payload = compact(300.0, 400.0)
        with tempfile.NamedTemporaryFile("w", encoding="utf-8", suffix=".json", delete=False) as handle:
            json.dump(payload, handle)
            path = handle.name
        try:
            self.assertEqual(parser.main([path]), 0)
            stdin = io.StringIO(json.dumps(payload))
            self.assertEqual(parser.main(["-"], stdin=stdin), 0)
        finally:
            Path(path).unlink(missing_ok=True)

    def test_cli_missing_file_fails(self) -> None:
        self.assertEqual(parser.main(["/tmp/lewo-missing-k6-summary-t293.json"]), 1)

    def test_parser_source_does_not_implement_cost_or_zero_ai_gates(self) -> None:
        source = SCRIPT.read_text(encoding="utf-8")
        self.assertNotIn("feature-cost-inputs", source)
        self.assertNotIn("validate-feature-cost", source)
        self.assertNotIn("verify-zero-ai-media", source)
        self.assertNotIn("USD 100", source)
        self.assertIn("Does not decide monthly cost", source)


if __name__ == "__main__":
    unittest.main()
