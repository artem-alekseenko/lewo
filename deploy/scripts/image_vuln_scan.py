#!/usr/bin/env python3
"""Evaluate Trivy image-vuln JSON against deploy/SECURITY_SCAN_POLICY.md (T304)."""

from __future__ import annotations

import argparse
import json
import re
import sys
from pathlib import Path
from typing import Any

ALLOWED_SEVERITIES = frozenset(
    {"CRITICAL", "HIGH", "MEDIUM", "LOW", "UNKNOWN", "NEGLIGIBLE"}
)
DIGEST_RE = re.compile(r"^sha256:[0-9a-f]{64}$")


class ImageVulnScanError(Exception):
    """Fail-closed evaluator error with a single-line message."""


def fail(message: str) -> None:
    raise ImageVulnScanError(message)


def _json_fences(text: str) -> list[str]:
    fences: list[str] = []
    cursor = 0
    while True:
        start = text.find("```json", cursor)
        if start < 0:
            return fences
        start = text.find("\n", start)
        if start < 0:
            fail("policy JSON fence is malformed")
        start += 1
        end = text.find("```", start)
        if end < 0:
            fail("policy JSON fence is unclosed")
        fences.append(text[start:end])
        cursor = end + 3


def load_policy(path: Path) -> dict[str, Any]:
    if not path.is_file():
        fail(f"missing policy {path}")
    try:
        text = path.read_text(encoding="utf-8")
    except OSError as exc:
        fail(f"unable to read policy {path}: {exc}")
    selected: dict[str, Any] | None = None
    for raw in _json_fences(text):
        try:
            data = json.loads(raw)
        except json.JSONDecodeError as exc:
            fail(f"policy JSON is invalid: {exc}")
        if not isinstance(data, dict):
            fail("policy JSON must be an object")
        if data.get("scan") == "image-vulnerability":
            selected = data
            break
    if selected is None:
        fail("policy is missing the image-vulnerability JSON block")
    if selected.get("schema_version") != 1:
        fail("image-vulnerability schema_version must be 1")
    fail_severities = selected.get("fail_severities")
    exceptions = selected.get("exceptions")
    if not isinstance(fail_severities, list) or not fail_severities:
        fail("fail_severities must be a non-empty list")
    parsed_severities: list[str] = []
    for item in fail_severities:
        if not isinstance(item, str) or not item.strip():
            fail("fail_severities must be non-empty strings")
        severity = item.strip().upper()
        if severity not in ALLOWED_SEVERITIES:
            fail(f"unsupported fail severity {severity}")
        if severity not in parsed_severities:
            parsed_severities.append(severity)
    if not isinstance(exceptions, list):
        fail("exceptions must be a list")
    parsed: list[dict[str, str]] = []
    for index, raw_exc in enumerate(exceptions):
        if not isinstance(raw_exc, dict):
            fail(f"exception {index} must be an object")
        vuln_id = raw_exc.get("vulnerability_id")
        pkg_name = raw_exc.get("pkg_name")
        installed = raw_exc.get("installed_version")
        reason = raw_exc.get("reason")
        if not isinstance(vuln_id, str) or not vuln_id.strip() or "*" in vuln_id:
            fail(f"exception {index} is missing a concrete vulnerability_id")
        if not isinstance(pkg_name, str) or not pkg_name.strip() or "*" in pkg_name:
            fail(f"exception {index} is missing a concrete pkg_name")
        if (
            not isinstance(installed, str)
            or not installed.strip()
            or "*" in installed
        ):
            fail(f"exception {index} is missing a concrete installed_version")
        if not isinstance(reason, str) or len(reason.strip()) < 8:
            fail(f"exception {index} is missing a documented reason")
        parsed.append(
            {
                "vulnerability_id": normalize_vuln_id(vuln_id),
                "pkg_name": pkg_name.strip(),
                "installed_version": installed.strip(),
                "reason": reason.strip(),
            }
        )
    return {
        "schema_version": 1,
        "scan": "image-vulnerability",
        "fail_severities": parsed_severities,
        "exceptions": parsed,
    }


def normalize_digest(value: str) -> str:
    digest = value.strip().lower()
    if not DIGEST_RE.fullmatch(digest):
        fail("image digest is not an immutable sha256 digest")
    return digest


def normalize_vuln_id(value: str) -> str:
    return value.strip().upper()


def normalize_severity(value: Any) -> str:
    if not isinstance(value, str) or not value.strip():
        fail("unusable image scan JSON: missing Severity")
    severity = value.strip().upper()
    if severity not in ALLOWED_SEVERITIES:
        fail(f"unusable image scan JSON: unsupported Severity {severity}")
    return severity


def load_trivy_json(path: Path) -> dict[str, Any]:
    if not path.is_file():
        fail("missing image scan JSON")
    try:
        with path.open(encoding="utf-8") as handle:
            data = json.load(handle)
    except (OSError, json.JSONDecodeError, UnicodeError):
        fail("unusable image scan JSON")
    if not isinstance(data, dict):
        fail("unusable image scan JSON")
    schema = data.get("SchemaVersion")
    results = data.get("Results")
    if not isinstance(schema, int) or not isinstance(results, list):
        fail("unusable image scan JSON")
    return data


def collect_findings(data: dict[str, Any]) -> list[dict[str, Any]]:
    findings: list[dict[str, Any]] = []
    results = data.get("Results")
    if not isinstance(results, list):
        fail("unusable image scan JSON")
    for result in results:
        if not isinstance(result, dict):
            fail("unusable image scan JSON")
        vulns = result.get("Vulnerabilities")
        if vulns is None:
            continue
        if not isinstance(vulns, list):
            fail("unusable image scan JSON")
        target = result.get("Target") if isinstance(result.get("Target"), str) else ""
        for vuln in vulns:
            if not isinstance(vuln, dict):
                fail("unusable image scan JSON")
            vuln_id = vuln.get("VulnerabilityID")
            pkg_name = vuln.get("PkgName")
            installed = vuln.get("InstalledVersion")
            if not isinstance(vuln_id, str) or not vuln_id.strip():
                fail("unusable image scan JSON: missing VulnerabilityID")
            if not isinstance(pkg_name, str) or not pkg_name.strip():
                fail("unusable image scan JSON: missing PkgName")
            if not isinstance(installed, str) or not installed.strip():
                fail("unusable image scan JSON: missing InstalledVersion")
            findings.append(
                {
                    "vulnerability_id": normalize_vuln_id(vuln_id),
                    "pkg_name": pkg_name.strip(),
                    "installed_version": installed.strip(),
                    "severity": normalize_severity(vuln.get("Severity")),
                    "target": target,
                }
            )
    return findings


def is_allowlisted(
    finding: dict[str, Any], exceptions: list[dict[str, str]]
) -> bool:
    for exception in exceptions:
        if finding["vulnerability_id"] != exception["vulnerability_id"]:
            continue
        if finding["pkg_name"] != exception["pkg_name"]:
            continue
        if finding["installed_version"] != exception["installed_version"]:
            continue
        return True
    return False


def evidence_document(
    findings: list[dict[str, Any]],
    exceptions: list[dict[str, str]],
    fail_severities: list[str],
    image_digest: str,
) -> dict[str, Any]:
    records: list[dict[str, Any]] = []
    remaining = 0
    allowlisted_count = 0
    below_threshold = 0
    fail_set = set(fail_severities)
    for finding in findings:
        allowlisted = is_allowlisted(finding, exceptions)
        fails_policy = finding["severity"] in fail_set and not allowlisted
        if allowlisted and finding["severity"] in fail_set:
            allowlisted_count += 1
        if finding["severity"] not in fail_set:
            below_threshold += 1
        if fails_policy:
            remaining += 1
        records.append(
            {
                "allowlisted": allowlisted,
                "fails_policy": fails_policy,
                "installed_version": finding["installed_version"],
                "pkg_name": finding["pkg_name"],
                "severity": finding["severity"],
                "target": finding["target"] or "<unknown>",
                "vulnerability_id": finding["vulnerability_id"],
            }
        )
    return {
        "allowlisted_count": allowlisted_count,
        "below_threshold_count": below_threshold,
        "fail_severities": fail_severities,
        "findings": records,
        "image_digest": image_digest,
        "remaining_count": remaining,
        "scan": "image-vulnerability",
        "schema_version": 1,
    }


def write_json(path: Path, data: dict[str, Any]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp = path.with_suffix(path.suffix + ".tmp")
    tmp.write_text(json.dumps(data, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    tmp.replace(path)


def format_finding(finding: dict[str, Any]) -> str:
    target = finding["target"] or "<unknown>"
    return (
        f"{finding['severity']} {finding['vulnerability_id']} "
        f"{finding['pkg_name']}@{finding['installed_version']} {target}"
    )


def cmd_evaluate(
    policy_path: Path, image_json: Path, redacted_image: Path, image_digest: str
) -> int:
    policy = load_policy(policy_path)
    digest = normalize_digest(image_digest)
    data = load_trivy_json(image_json)
    findings = collect_findings(data)
    remaining = [
        item
        for item in findings
        if item["severity"] in set(policy["fail_severities"])
        and not is_allowlisted(item, policy["exceptions"])
    ]
    write_json(
        redacted_image,
        evidence_document(
            findings,
            policy["exceptions"],
            policy["fail_severities"],
            digest,
        ),
    )
    if remaining:
        print(
            f"image-vuln-scan FAIL: {len(remaining)} vulnerability finding(s) "
            "not covered by reviewed exceptions",
            file=sys.stderr,
        )
        for item in remaining:
            print(f"image-vuln-scan finding: {format_finding(item)}", file=sys.stderr)
        return 1
    allowlisted = sum(
        1
        for item in findings
        if item["severity"] in set(policy["fail_severities"])
        and is_allowlisted(item, policy["exceptions"])
    )
    print(
        "image-vuln-scan OK: 0 remaining fail-severity findings "
        f"({allowlisted} allowlisted)"
    )
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    eval_p = sub.add_parser("evaluate", help="evaluate image vulnerability JSON")
    eval_p.add_argument("--policy", required=True)
    eval_p.add_argument("--image-json", required=True)
    eval_p.add_argument("--redacted-image", required=True)
    eval_p.add_argument("--image-digest", required=True)
    args = parser.parse_args(argv)
    try:
        return cmd_evaluate(
            Path(args.policy),
            Path(args.image_json),
            Path(args.redacted_image),
            args.image_digest,
        )
    except ImageVulnScanError as exc:
        print(f"image-vuln-scan FAIL: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
