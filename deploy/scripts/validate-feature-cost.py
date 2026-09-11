#!/usr/bin/env python3
"""Validate the approved monthly feature cost envelope (T295).

Fails when `approved_total_usd_per_month` in
`deploy/cost/feature-cost-inputs.yaml` exceeds USD 100/month (CL-002,
FR-COST-002, RISK-014). Unreadable or internally inconsistent worksheets
fail closed because the ceiling cannot be verified.

This validator does not measure k6 latency and does not decide AI/media
absence from a capacity run (FR-COST-001 evidence remains T296).
"""

from __future__ import annotations

import argparse
import re
import sys
from decimal import Decimal, InvalidOperation
from pathlib import Path
from typing import Any, Mapping, Sequence, TextIO

PROG = "validate-feature-cost"
SCHEMA_VERSION = "feature-cost-inputs/1"
CURRENCY = "USD"
CEILING_USD_PER_MONTH = Decimal("100")
DEFAULT_INPUTS = (
    Path(__file__).resolve().parents[2] / "deploy" / "cost" / "feature-cost-inputs.yaml"
)
_INT_RE = re.compile(r"-?[0-9]+$")
_DECIMAL_RE = re.compile(r"-?[0-9]+\.[0-9]+$")
_KEY_RE = re.compile(r"[A-Za-z_][A-Za-z0-9_]*$")


class CostError(Exception):
    """Unusable cost worksheet: the USD 100/month gate cannot be verified."""


def is_mapping(value: Any) -> bool:
    return isinstance(value, dict)


def parse_scalar(text: str) -> Any:
    if text in ("~", "null"):
        return None
    if text in ("true", "True"):
        return True
    if text in ("false", "False"):
        return False
    if len(text) >= 2 and text[0] == text[-1] and text[0] in {'"', "'"}:
        return text[1:-1]
    if _INT_RE.fullmatch(text):
        return int(text)
    if _DECIMAL_RE.fullmatch(text):
        return Decimal(text)
    if any(marker in text for marker in ("!!", "{{", "{%", "&", "*")):
        raise CostError(f"unsupported YAML construct in scalar: {text}")
    return text


def split_key_value(content: str, lineno: int) -> tuple[str, str | None]:
    if ":" not in content:
        raise CostError(f"line {lineno}: expected key: value")
    key, _, rest = content.partition(":")
    key = key.strip()
    if not _KEY_RE.fullmatch(key):
        raise CostError(f"line {lineno}: invalid mapping key {key!r}")
    rest = rest.strip()
    return key, rest if rest else None


def collect_block(lines: Sequence[tuple[int, int, str]], index: int, min_indent: int) -> tuple[str, int]:
    body: list[str] = []
    while index < len(lines):
        lineno, indent, content = lines[index]
        if indent < min_indent:
            break
        body.append((" " * (indent - min_indent)) + content)
        index += 1
        _ = lineno
    return " ".join(part.strip() for part in body if part.strip()), index


def parse_node(
    lines: Sequence[tuple[int, int, str]], index: int, indent: int
) -> tuple[Any, int]:
    if index >= len(lines):
        raise CostError("unexpected end of cost inputs")
    _, line_indent, content = lines[index]
    if line_indent != indent:
        raise CostError(f"line {lines[index][0]}: unexpected indent")
    if content.startswith("- "):
        return parse_sequence(lines, index, indent)
    return parse_mapping(lines, index, indent)


def parse_mapping(
    lines: Sequence[tuple[int, int, str]], index: int, indent: int
) -> tuple[dict[str, Any], int]:
    mapping: dict[str, Any] = {}
    while index < len(lines):
        lineno, line_indent, content = lines[index]
        if line_indent < indent:
            break
        if line_indent > indent:
            raise CostError(f"line {lineno}: unexpected indent")
        if content.startswith("- "):
            break
        key, raw_value = split_key_value(content, lineno)
        if key in mapping:
            raise CostError(f"line {lineno}: duplicate key {key!r}")
        index += 1
        if raw_value in (">", "|"):
            mapping[key], index = collect_block(lines, index, indent + 1)
            continue
        if raw_value is not None:
            mapping[key] = parse_scalar(raw_value)
            continue
        if index >= len(lines) or lines[index][1] <= indent:
            raise CostError(f"line {lineno}: missing nested value for {key!r}")
        mapping[key], index = parse_node(lines, index, lines[index][1])
    return mapping, index


def parse_sequence(
    lines: Sequence[tuple[int, int, str]], index: int, indent: int
) -> tuple[list[Any], int]:
    items: list[Any] = []
    while index < len(lines):
        lineno, line_indent, content = lines[index]
        if line_indent < indent:
            break
        if line_indent > indent:
            raise CostError(f"line {lineno}: unexpected indent")
        if not content.startswith("- "):
            break
        item_text = content[2:]
        index += 1
        child_indent = indent + 2
        if item_text in (">", "|"):
            value, index = collect_block(lines, index, child_indent)
            items.append(value)
            continue
        if item_text == "":
            if index >= len(lines) or lines[index][1] < child_indent:
                raise CostError(f"line {lineno}: empty sequence item")
            value, index = parse_node(lines, index, lines[index][1])
            items.append(value)
            continue
        key, raw_value = split_key_value(item_text, lineno)
        item: dict[str, Any] = {}
        if raw_value in (">", "|"):
            item[key], index = collect_block(lines, index, child_indent)
        elif raw_value is not None:
            item[key] = parse_scalar(raw_value)
        else:
            if index >= len(lines) or lines[index][1] < child_indent:
                raise CostError(f"line {lineno}: missing nested value for {key!r}")
            item[key], index = parse_node(lines, index, lines[index][1])
        while index < len(lines):
            nested_lineno, nested_indent, nested_content = lines[index]
            if nested_indent < child_indent:
                break
            if nested_indent > child_indent:
                raise CostError(f"line {nested_lineno}: unexpected indent")
            if nested_content.startswith("- "):
                break
            nested_key, nested_raw = split_key_value(nested_content, nested_lineno)
            if nested_key in item:
                raise CostError(f"line {nested_lineno}: duplicate key {nested_key!r}")
            index += 1
            if nested_raw in (">", "|"):
                item[nested_key], index = collect_block(lines, index, child_indent + 1)
            elif nested_raw is not None:
                item[nested_key] = parse_scalar(nested_raw)
            else:
                if index >= len(lines) or lines[index][1] <= child_indent:
                    raise CostError(
                        f"line {nested_lineno}: missing nested value for {nested_key!r}"
                    )
                item[nested_key], index = parse_node(lines, index, lines[index][1])
        items.append(item)
    return items, index


def tokenize(text: str) -> list[tuple[int, int, str]]:
    lines: list[tuple[int, int, str]] = []
    for lineno, raw in enumerate(text.splitlines(), 1):
        if "\t" in raw:
            raise CostError(f"line {lineno}: tabs are not allowed")
        stripped = raw.rstrip()
        if stripped == "" or stripped.lstrip().startswith("#"):
            continue
        indent = len(raw) - len(raw.lstrip(" "))
        content = stripped.lstrip(" ")
        if content.startswith("%") or content.startswith("---") or content.startswith("..."):
            raise CostError(f"line {lineno}: YAML directives and document markers are not allowed")
        lines.append((lineno, indent, content))
    if not lines:
        raise CostError("cost inputs are empty")
    return lines


def load_document(raw: str) -> Mapping[str, Any]:
    text = raw.lstrip("\ufeff")
    lines = tokenize(text)
    document, index = parse_node(lines, 0, lines[0][1])
    if index != len(lines):
        raise CostError(f"line {lines[index][0]}: unexpected trailing content")
    if not is_mapping(document):
        raise CostError("cost inputs must be a mapping")
    return document


def as_money(value: Any, field: str) -> Decimal:
    if isinstance(value, bool) or value is None:
        raise CostError(f"{field} must be a USD amount")
    if isinstance(value, int):
        amount = Decimal(value)
    elif isinstance(value, Decimal):
        amount = value
    elif isinstance(value, str):
        try:
            amount = Decimal(value)
        except (InvalidOperation, ValueError) as exc:
            raise CostError(f"{field} must be a USD amount") from exc
    else:
        raise CostError(f"{field} must be a USD amount")
    if not amount.is_finite() or amount < 0:
        raise CostError(f"{field} must be a finite non-negative USD amount")
    return amount


def format_usd(amount: Decimal) -> str:
    quantized = amount.quantize(Decimal("0.01"))
    return f"USD {quantized}"


def applicable_line_item_total(document: Mapping[str, Any]) -> Decimal:
    items = document.get("line_items")
    if not isinstance(items, list) or items == []:
        raise CostError("line_items must be a non-empty sequence")
    total = Decimal("0")
    for index, item in enumerate(items):
        prefix = f"line_items[{index}]"
        if not is_mapping(item):
            raise CostError(f"{prefix} must be a mapping")
        applicable = item.get("applicable")
        if not isinstance(applicable, bool):
            raise CostError(f"{prefix}.applicable must be a boolean")
        amount = as_money(item.get("usd_per_month"), f"{prefix}.usd_per_month")
        if applicable:
            total += amount
    return total


def approved_total(document: Mapping[str, Any]) -> Decimal:
    schema = document.get("schema_version")
    if schema != SCHEMA_VERSION:
        raise CostError(
            f"schema_version must be {SCHEMA_VERSION!r}, got {schema!r}"
        )
    currency = document.get("currency")
    if currency != CURRENCY:
        raise CostError(f"currency must be {CURRENCY}, got {currency!r}")
    declared_ceiling = as_money(
        document.get("ceiling_usd_per_month"), "ceiling_usd_per_month"
    )
    if declared_ceiling != CEILING_USD_PER_MONTH:
        raise CostError(
            f"ceiling_usd_per_month must be {format_usd(CEILING_USD_PER_MONTH)}, "
            f"got {format_usd(declared_ceiling)}"
        )
    declared = as_money(
        document.get("approved_total_usd_per_month"),
        "approved_total_usd_per_month",
    )
    summed = applicable_line_item_total(document)
    if declared != summed:
        raise CostError(
            "approved_total_usd_per_month "
            f"{format_usd(declared)} does not match the applicable line-item sum "
            f"{format_usd(summed)}"
        )
    return declared


def scale_users(document: Mapping[str, Any]) -> Any:
    scale = document.get("scale")
    if not is_mapping(scale):
        return "unspecified"
    users = scale.get("first_year_users", "unspecified")
    return users if users not in (None, "") else "unspecified"


def evaluate(document: Mapping[str, Any]) -> tuple[int, str]:
    total = approved_total(document)
    measured = (
        f"approved_total_usd_per_month={format_usd(total)} "
        f"at ~{scale_users(document)} first-year users"
    )
    if total > CEILING_USD_PER_MONTH:
        return (
            1,
            (
                f"{PROG} FAIL: approved total {format_usd(total)} exceeds "
                f"{format_usd(CEILING_USD_PER_MONTH)}/month ({measured})"
            ),
        )
    return (
        0,
        (
            f"{PROG} OK: {measured} "
            f"(gate: approved total <= {format_usd(CEILING_USD_PER_MONTH)}/month)"
        ),
    )


def read_inputs(path: str) -> str:
    try:
        with open(path, encoding="utf-8") as handle:
            return handle.read()
    except OSError as exc:
        raise CostError(f"cost inputs are not readable: {path}") from exc


def parse_args(argv: list[str] | None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        prog=PROG,
        description=(
            "Fail when the approved total in feature-cost-inputs.yaml exceeds "
            "USD 100/month. Does not decide k6 latency or AI/media absence."
        ),
    )
    parser.add_argument(
        "inputs",
        nargs="?",
        default=str(DEFAULT_INPUTS),
        help=(
            "path to feature-cost-inputs.yaml "
            f"(default: {DEFAULT_INPUTS})"
        ),
    )
    return parser.parse_args(argv)


def main(argv: list[str] | None = None, stdin: TextIO | None = None) -> int:
    del stdin
    args = parse_args(argv)
    try:
        document = load_document(read_inputs(args.inputs))
        exit_code, message = evaluate(document)
    except CostError as exc:
        print(f"{PROG} FAIL: {exc}", file=sys.stderr)
        return 1
    stream = sys.stdout if exit_code == 0 else sys.stderr
    print(message, file=stream)
    return exit_code


if __name__ == "__main__":
    raise SystemExit(main())
