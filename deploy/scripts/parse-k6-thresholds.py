#!/usr/bin/env python3
"""Parse k6 onboarding-capacity results for SC-007 latency gates (T293).

Fails only when measured load/latency thresholds are exceeded:

  - onboarding_interactive p95 >= 2000 ms
  - onboarding_save p99 >= 2000 ms

Missing or unusable latency measurements fail closed because the gates cannot
be verified. This parser does not project monthly cost, does not read cost
input files, and does not decide AI/media absence (FR-COST-001/002, RISK-014
remain later tasks).

Accepts the compact handleSummary JSON from deploy/k6/onboarding_capacity.js
or the full k6 handleSummary / summary-export object (metrics.*.values).
"""

from __future__ import annotations

import argparse
import json
import math
import sys
from typing import Any, Mapping, TextIO

PROG = "parse-k6-thresholds"
INTERACTIVE_METRIC = "onboarding_interactive"
SAVE_METRIC = "onboarding_save"
INTERACTIVE_P95_LIMIT_MS = 2000.0
SAVE_P99_LIMIT_MS = 2000.0
INTERACTIVE_STAT = "p(95)"
SAVE_STAT = "p(99)"


class ParseError(Exception):
    """Unusable k6 summary: measurements cannot be verified."""


def is_finite_number(value: Any) -> bool:
    return (
        isinstance(value, (int, float))
        and not isinstance(value, bool)
        and math.isfinite(value)
    )


def measured_ms(value: Any) -> float | None:
    if not is_finite_number(value):
        return None
    number = float(value)
    if number < 0:
        return None
    return number


def metric_values(metrics: Mapping[str, Any], name: str) -> Mapping[str, Any] | None:
    metric = metrics.get(name)
    if not isinstance(metric, dict):
        return None
    values = metric.get("values")
    if not isinstance(values, dict):
        return None
    return values


def from_metrics(payload: Mapping[str, Any], name: str, stat: str) -> float | None:
    metrics = payload.get("metrics")
    if not isinstance(metrics, dict):
        return None
    values = metric_values(metrics, name)
    if values is None:
        return None
    return measured_ms(values.get(stat))


def extract_latencies(payload: Mapping[str, Any]) -> tuple[float, float]:
    interactive = measured_ms(payload.get("interactiveP95Ms"))
    save = measured_ms(payload.get("saveP99Ms"))

    from_interactive = from_metrics(payload, INTERACTIVE_METRIC, INTERACTIVE_STAT)
    from_save = from_metrics(payload, SAVE_METRIC, SAVE_STAT)
    if from_interactive is not None:
        interactive = from_interactive
    if from_save is not None:
        save = from_save

    missing: list[str] = []
    if interactive is None:
        missing.append(f"{INTERACTIVE_METRIC} {INTERACTIVE_STAT} (ms)")
    if save is None:
        missing.append(f"{SAVE_METRIC} {SAVE_STAT} (ms)")
    if missing:
        raise ParseError("missing measured latency: " + ", ".join(missing))
    return interactive, save


def format_ms(value: float) -> str:
    text = f"{value:.6f}".rstrip("0").rstrip(".")
    return f"{text}ms"


def evaluate(payload: Mapping[str, Any]) -> tuple[int, str]:
    interactive, save = extract_latencies(payload)
    exceeded: list[str] = []
    if interactive >= INTERACTIVE_P95_LIMIT_MS:
        exceeded.append(
            f"{INTERACTIVE_METRIC} {INTERACTIVE_STAT}={format_ms(interactive)} "
            f"exceeds {format_ms(INTERACTIVE_P95_LIMIT_MS)}"
        )
    if save >= SAVE_P99_LIMIT_MS:
        exceeded.append(
            f"{SAVE_METRIC} {SAVE_STAT}={format_ms(save)} exceeds {format_ms(SAVE_P99_LIMIT_MS)}"
        )
    measured = (
        f"{INTERACTIVE_METRIC} {INTERACTIVE_STAT}={format_ms(interactive)}; "
        f"{SAVE_METRIC} {SAVE_STAT}={format_ms(save)}"
    )
    if exceeded:
        return 1, f"{PROG} FAIL: {'; '.join(exceeded)} ({measured})"
    return (
        0,
        (
            f"{PROG} OK: {measured} "
            f"(gates: interactive p95 < {format_ms(INTERACTIVE_P95_LIMIT_MS)}, "
            f"save p99 < {format_ms(SAVE_P99_LIMIT_MS)})"
        ),
    )


def load_payload(raw: str) -> Mapping[str, Any]:
    text = raw.lstrip("\ufeff").strip()
    if text == "":
        raise ParseError("k6 summary is empty")
    try:
        payload = json.loads(text)
    except json.JSONDecodeError as exc:
        raise ParseError(f"k6 summary is not valid JSON: {exc.msg}") from exc
    if not isinstance(payload, dict):
        raise ParseError("k6 summary must be a JSON object")
    return payload


def read_summary(path: str, stdin: TextIO) -> str:
    if path == "-":
        return stdin.read()
    try:
        with open(path, encoding="utf-8") as handle:
            return handle.read()
    except OSError as exc:
        raise ParseError(f"k6 summary is not readable: {path}") from exc


def parse_args(argv: list[str] | None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        prog=PROG,
        description=(
            "Fail when onboarding capacity k6 measurements exceed SC-007 "
            "latency gates (interactive p95 >= 2s or save p99 >= 2s). "
            "Does not decide monthly cost or AI/media absence."
        ),
    )
    parser.add_argument(
        "summary",
        help="k6 handleSummary JSON path, or - for stdin",
    )
    return parser.parse_args(argv)


def main(argv: list[str] | None = None, stdin: TextIO | None = None) -> int:
    args = parse_args(argv)
    input_stream = sys.stdin if stdin is None else stdin
    try:
        payload = load_payload(read_summary(args.summary, input_stream))
        exit_code, message = evaluate(payload)
    except ParseError as exc:
        print(f"{PROG} FAIL: {exc}", file=sys.stderr)
        return 1
    stream = sys.stdout if exit_code == 0 else sys.stderr
    print(message, file=stream)
    return exit_code


if __name__ == "__main__":
    raise SystemExit(main())
