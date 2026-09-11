#!/usr/bin/env python3
"""Regression tests for deploy/scripts/validate-feature-cost.py (T295)."""

from __future__ import annotations

import importlib.util
import tempfile
import unittest
from decimal import Decimal
from pathlib import Path
from typing import Any

SCRIPT = Path(__file__).with_name("validate-feature-cost.py")
COMMITTED_INPUTS = (
    Path(__file__).resolve().parents[2] / "deploy" / "cost" / "feature-cost-inputs.yaml"
)
spec = importlib.util.spec_from_file_location("validate_feature_cost", SCRIPT)
if spec is None or spec.loader is None:
    raise RuntimeError(f"unable to load validator from {SCRIPT}")
validator = importlib.util.module_from_spec(spec)
spec.loader.exec_module(validator)


def worksheet(
    approved_total: str = "10.00",
    ceiling: str = "100",
    line_items: list[dict[str, Any]] | None = None,
    extra_top: str = "",
) -> str:
    if line_items is None:
        line_items = [
            {
                "id": "vps",
                "applicable": True,
                "usd_per_month": approved_total,
            }
        ]
    item_blocks: list[str] = []
    for item in line_items:
        applicable = "true" if item.get("applicable", True) else "false"
        notes = item.get("notes")
        notes_yaml = ""
        if notes is not None:
            notes_yaml = f"\n    notes: >\n      {notes}"
        item_blocks.append(
            "  - id: {id}\n"
            "    applicable: {applicable}\n"
            "    usd_per_month: {usd}{notes}".format(
                id=item["id"],
                applicable=applicable,
                usd=item["usd_per_month"],
                notes=notes_yaml,
            )
        )
    return (
        'schema_version: "feature-cost-inputs/1"\n'
        "feature: language-profile-onboarding\n"
        "currency: USD\n"
        "scale:\n"
        "  first_year_users: 1000\n"
        "  concurrent_onboarding_sessions: 25\n"
        f"ceiling_usd_per_month: {ceiling}\n"
        f"approved_total_usd_per_month: {approved_total}\n"
        "line_items:\n"
        + "\n".join(item_blocks)
        + extra_top
        + "\n"
    )


def load(text: str) -> Any:
    return validator.load_document(text)


def write_temp(text: str) -> str:
    handle = tempfile.NamedTemporaryFile(
        "w", encoding="utf-8", suffix=".yaml", delete=False
    )
    with handle:
        handle.write(text)
    return handle.name


class ValidateFeatureCostTests(unittest.TestCase):
    def test_committed_worksheet_is_under_ceiling(self) -> None:
        self.assertTrue(COMMITTED_INPUTS.is_file())
        document = load(COMMITTED_INPUTS.read_text(encoding="utf-8"))
        code, message = validator.evaluate(document)
        self.assertEqual(code, 0)
        self.assertIn("validate-feature-cost OK:", message)
        self.assertIn("USD 54.00", message)
        self.assertIn("USD 100.00/month", message)
        self.assertIn("~1000 first-year users", message)

    def test_cli_default_path_is_committed_worksheet(self) -> None:
        self.assertEqual(validator.DEFAULT_INPUTS, COMMITTED_INPUTS)
        self.assertEqual(validator.main([]), 0)

    def test_total_at_ceiling_passes(self) -> None:
        document = load(worksheet("100.00", line_items=[
            {"id": "vps", "usd_per_month": "40.00"},
            {"id": "telemetry_sinks", "usd_per_month": "60.00"},
        ]))
        code, message = validator.evaluate(document)
        self.assertEqual(code, 0)
        self.assertIn("USD 100.00", message)
        self.assertIn("validate-feature-cost OK:", message)

    def test_total_above_ceiling_fails(self) -> None:
        document = load(worksheet("100.01", line_items=[
            {"id": "vps", "usd_per_month": "50.00"},
            {"id": "telemetry_sinks", "usd_per_month": "50.01"},
        ]))
        code, message = validator.evaluate(document)
        self.assertEqual(code, 1)
        self.assertIn("validate-feature-cost FAIL:", message)
        self.assertIn("USD 100.01 exceeds USD 100.00/month", message)

    def test_cli_over_budget_worksheet_fails(self) -> None:
        path = write_temp(
            worksheet(
                "150.00",
                line_items=[{"id": "vps", "usd_per_month": "150.00"}],
            )
        )
        try:
            self.assertEqual(validator.main([path]), 1)
        finally:
            Path(path).unlink(missing_ok=True)

    def test_inapplicable_line_items_are_excluded_from_total(self) -> None:
        document = load(
            worksheet(
                "24.00",
                line_items=[
                    {"id": "vps", "applicable": True, "usd_per_month": "24.00"},
                    {
                        "id": "browser_provider",
                        "applicable": False,
                        "usd_per_month": "80.00",
                    },
                ],
            )
        )
        code, message = validator.evaluate(document)
        self.assertEqual(code, 0)
        self.assertIn("USD 24.00", message)

    def test_declared_total_must_match_applicable_sum(self) -> None:
        text = worksheet(
            "10.00",
            line_items=[{"id": "vps", "usd_per_month": "24.00"}],
        )
        with self.assertRaises(validator.CostError) as raised:
            validator.approved_total(load(text))
        self.assertIn("does not match the applicable line-item sum", str(raised.exception))
        self.assertIn("USD 10.00", str(raised.exception))
        self.assertIn("USD 24.00", str(raised.exception))

    def test_missing_approved_total_fails_closed(self) -> None:
        text = worksheet("10.00").replace(
            "approved_total_usd_per_month: 10.00\n", ""
        )
        with self.assertRaises(validator.CostError) as raised:
            validator.approved_total(load(text))
        self.assertIn("approved_total_usd_per_month must be a USD amount", str(raised.exception))

    def test_wrong_schema_or_currency_fails_closed(self) -> None:
        with self.assertRaises(validator.CostError):
            validator.approved_total(
                load(worksheet("10.00").replace("feature-cost-inputs/1", "other/1"))
            )
        with self.assertRaises(validator.CostError):
            validator.approved_total(load(worksheet("10.00").replace("USD", "EUR")))

    def test_file_ceiling_cannot_raise_the_normative_limit(self) -> None:
        with self.assertRaises(validator.CostError) as raised:
            validator.approved_total(load(worksheet("10.00", ceiling="200")))
        self.assertIn("ceiling_usd_per_month must be USD 100.00", str(raised.exception))

    def test_empty_or_unreadable_inputs_fail_closed(self) -> None:
        with self.assertRaises(validator.CostError):
            validator.load_document("")
        self.assertEqual(validator.main(["/tmp/lewo-missing-feature-cost-t295.yaml"]), 1)

    def test_notes_mentioning_approved_total_do_not_change_the_total(self) -> None:
        document = load(
            worksheet(
                "12.00",
                line_items=[
                    {
                        "id": "vps",
                        "usd_per_month": "12.00",
                        "notes": (
                            "Keep approved_total_usd_per_month at or below "
                            "ceiling_usd_per_month."
                        ),
                    }
                ],
            )
        )
        self.assertEqual(validator.approved_total(document), Decimal("12.00"))

    def test_paid_ai_media_block_is_not_a_t295_gate(self) -> None:
        text = worksheet("8.00") + (
            "paid_per_request_ai_media:\n"
            "  operations_per_month: 99\n"
            "  usd_per_month: 999.00\n"
        )
        code, message = validator.evaluate(load(text))
        self.assertEqual(code, 0)
        self.assertNotIn("ai", message.lower())
        self.assertNotIn("media", message.lower())
        self.assertNotIn("999", message)

    def test_validator_source_does_not_implement_latency_or_zero_ai_evidence(self) -> None:
        source = SCRIPT.read_text(encoding="utf-8")
        self.assertNotIn("parse-k6-thresholds", source)
        self.assertNotIn("onboarding_interactive", source)
        self.assertNotIn("verify-zero-ai-media", source)
        self.assertNotIn("artifacts/capacity", source)
        self.assertIn("Does not decide k6 latency or AI/media absence", source)
        self.assertIn("USD 100", source)


if __name__ == "__main__":
    unittest.main()
