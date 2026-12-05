#!/usr/bin/env python3
"""Evaluate Trivy secret-scan JSON against deploy/SECURITY_SCAN_POLICY.md (T302)."""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path
from typing import Any

ALLOWED_TARGETS = frozenset({"repository", "image"})
# Filesystem scan bind used by deploy/scripts/secret-scan.sh (docker fallback).
_DOCKER_SCAN_ROOT = "in/repo"


class SecretScanError(Exception):
    """Fail-closed evaluator error with a single-line message."""


def fail(message: str) -> None:
    raise SecretScanError(message)


def load_policy(path: Path) -> dict[str, Any]:
    if not path.is_file():
        fail(f"missing policy {path}")
    try:
        text = path.read_text(encoding="utf-8")
    except OSError as exc:
        fail(f"unable to read policy {path}: {exc}")
    start = text.find("```json")
    if start < 0:
        fail("policy is missing the machine-readable JSON exception block")
    start = text.find("\n", start)
    if start < 0:
        fail("policy JSON fence is malformed")
    start += 1
    end = text.find("```", start)
    if end < 0:
        fail("policy JSON fence is unclosed")
    try:
        data = json.loads(text[start:end])
    except json.JSONDecodeError as exc:
        fail(f"policy JSON is invalid: {exc}")
    if not isinstance(data, dict) or data.get("schema_version") != 1:
        fail("policy JSON schema_version must be 1")
    skip_paths = data.get("skip_paths")
    exceptions = data.get("exceptions")
    if not isinstance(skip_paths, list) or not all(
        isinstance(item, str) and item.strip() for item in skip_paths
    ):
        fail("policy skip_paths must be a non-empty list of strings")
    if not isinstance(exceptions, list):
        fail("policy exceptions must be a list")
    parsed: list[dict[str, Any]] = []
    for index, raw in enumerate(exceptions):
        if not isinstance(raw, dict):
            fail(f"exception {index} must be an object")
        prefix = raw.get("path_prefix")
        targets = raw.get("targets")
        rule_ids = raw.get("rule_ids")
        reason = raw.get("reason")
        if not isinstance(prefix, str) or not prefix.strip():
            fail(f"exception {index} is missing path_prefix")
        if not isinstance(targets, list) or not targets:
            fail(f"exception {index} is missing targets")
        if not all(isinstance(item, str) and item in ALLOWED_TARGETS for item in targets):
            fail(f"exception {index} targets must be repository and/or image")
        if not isinstance(rule_ids, list) or not rule_ids:
            fail(f"exception {index} is missing rule_ids")
        if not all(isinstance(item, str) and item.strip() for item in rule_ids):
            fail(f"exception {index} rule_ids must be non-empty strings")
        if not isinstance(reason, str) or len(reason.strip()) < 8:
            fail(f"exception {index} is missing a documented reason")
        parsed.append(
            {
                "path_prefix": prefix.strip(),
                "targets": [item.strip() for item in targets],
                "rule_ids": [item.strip() for item in rule_ids],
                "reason": reason.strip(),
            }
        )
    return {
        "schema_version": 1,
        "skip_paths": [item.strip().strip("/") for item in skip_paths],
        "exceptions": parsed,
    }


def load_trivy_json(path: Path, label: str) -> dict[str, Any]:
    if not path.is_file():
        fail(f"missing {label} scan JSON")
    try:
        with path.open(encoding="utf-8") as handle:
            data = json.load(handle)
    except (OSError, json.JSONDecodeError, UnicodeError):
        fail(f"unusable {label} scan JSON")
    if not isinstance(data, dict):
        fail(f"unusable {label} scan JSON")
    schema = data.get("SchemaVersion")
    results = data.get("Results")
    if not isinstance(schema, int) or not isinstance(results, list):
        fail(f"unusable {label} scan JSON")
    return data


def normalize_rule(rule: str) -> str:
    value = rule.strip().lower().replace("_", "-").replace(" ", "-")
    if value in {"asymmetricprivatekey", "asymmetric-private-key"}:
        return "private-key"
    return value


def repository_root_from_policy(policy_path: Path) -> Path:
    return policy_path.resolve().parent.parent


def _canonical_repo_relative(path: str) -> str:
    parts: list[str] = []
    for part in path.split("/"):
        if part in ("", "."):
            continue
        if part == "..":
            if not parts:
                return ""
            parts.pop()
            continue
        parts.append(part)
    return "/".join(parts)


def _strip_leading_dir(path: str, prefix: str) -> str:
    pref = prefix.replace("\\", "/").strip("/")
    if not pref:
        return path
    if path == pref:
        return ""
    if path.startswith(pref + "/"):
        return path[len(pref) + 1 :]
    return path


def _strip_absolute_root(path: str, repo_root: Path) -> str:
    candidates = [repo_root]
    try:
        resolved = repo_root.resolve()
    except OSError:
        resolved = None
    if resolved is not None and resolved != repo_root:
        candidates.append(resolved)
    for root in candidates:
        root_posix = root.as_posix().replace("\\", "/").rstrip("/")
        if not root_posix:
            continue
        if path == root_posix:
            return ""
        if path.startswith(root_posix + "/"):
            return path[len(root_posix) + 1 :]
    return path


def normalize_exception_prefix(prefix: str) -> str:
    pref = prefix.replace("\\", "/").strip()
    if pref == "*":
        return "*"
    while pref.startswith("./"):
        pref = pref[2:]
    return _canonical_repo_relative(pref.strip("/"))


def normalize_path(raw: str, repo_root: Path | None = None) -> str:
    path = raw.replace("\\", "/").strip()
    if path.endswith(" (secrets)"):
        path = path[: -len(" (secrets)")].rstrip()
    if repo_root is not None:
        path = _strip_absolute_root(path, repo_root)
    while path.startswith("/"):
        path = path[1:]
    path = _strip_leading_dir(path, _DOCKER_SCAN_ROOT)
    while path.startswith("./"):
        path = path[2:]
    return _canonical_repo_relative(path)


def path_matches(
    finding_path: str, prefix: str, repo_root: Path | None = None
) -> bool:
    pref = normalize_exception_prefix(prefix)
    if pref == "*":
        return True
    if not pref:
        return False
    path = normalize_path(finding_path, repo_root=repo_root)
    if not path:
        return False
    return path == pref or path.startswith(pref + "/")


def rule_matches(finding_rule: str, allowed: list[str]) -> bool:
    if any(item.strip() == "*" for item in allowed):
        return True
    found = normalize_rule(finding_rule)
    allowed_norm = {normalize_rule(item) for item in allowed}
    return found in allowed_norm


def collect_findings(data: dict[str, Any], target_kind: str) -> list[dict[str, Any]]:
    findings: list[dict[str, Any]] = []
    results = data.get("Results")
    if not isinstance(results, list):
        fail(f"unusable {target_kind} scan JSON")
    for result in results:
        if not isinstance(result, dict):
            fail(f"unusable {target_kind} scan JSON")
        secrets = result.get("Secrets") or []
        if secrets is None:
            continue
        if not isinstance(secrets, list):
            fail(f"unusable {target_kind} scan JSON")
        target = result.get("Target") if isinstance(result.get("Target"), str) else ""
        for secret in secrets:
            if not isinstance(secret, dict):
                fail(f"unusable {target_kind} scan JSON")
            rule_id = secret.get("RuleID")
            if not isinstance(rule_id, str) or not rule_id.strip():
                fail(f"unusable {target_kind} scan JSON: missing RuleID")
            start_line = secret.get("StartLine")
            findings.append(
                {
                    "target_kind": target_kind,
                    "path": target,
                    "rule_id": rule_id.strip(),
                    "start_line": start_line if isinstance(start_line, int) else None,
                }
            )
    return findings


def is_allowlisted(
    finding: dict[str, Any],
    exceptions: list[dict[str, Any]],
    repo_root: Path | None = None,
) -> bool:
    for exception in exceptions:
        if finding["target_kind"] not in exception["targets"]:
            continue
        if not path_matches(
            finding["path"], exception["path_prefix"], repo_root=repo_root
        ):
            continue
        if not rule_matches(finding["rule_id"], exception["rule_ids"]):
            continue
        return True
    return False


def evidence_document(
    target_kind: str,
    findings: list[dict[str, Any]],
    exceptions: list[dict[str, Any]],
    repo_root: Path | None = None,
) -> dict[str, Any]:
    records: list[dict[str, Any]] = []
    remaining = 0
    for finding in findings:
        allowlisted = is_allowlisted(finding, exceptions, repo_root=repo_root)
        if not allowlisted:
            remaining += 1
        records.append(
            {
                "allowlisted": allowlisted,
                "path": normalize_path(finding["path"], repo_root=repo_root)
                or "<unknown>",
                "rule_id": finding["rule_id"],
                "start_line": finding["start_line"],
            }
        )
    return {
        "allowlisted_count": len(records) - remaining,
        "findings": records,
        "remaining_count": remaining,
        "schema_version": 1,
        "target_kind": target_kind,
    }


def write_json(path: Path, data: dict[str, Any]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp = path.with_suffix(path.suffix + ".tmp")
    tmp.write_text(json.dumps(data, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    tmp.replace(path)


def format_finding(finding: dict[str, Any], repo_root: Path | None = None) -> str:
    line = finding["start_line"]
    line_part = f":{line}" if isinstance(line, int) else ""
    path = normalize_path(finding["path"], repo_root=repo_root) or "<unknown>"
    return f"{finding['target_kind']} {finding['rule_id']} {path}{line_part}"


def cmd_skip_paths(policy_path: Path) -> int:
    policy = load_policy(policy_path)
    for item in policy["skip_paths"]:
        print(item)
    return 0


def cmd_evaluate(
    policy_path: Path,
    repo_json: Path,
    image_json: Path,
    redacted_repo: Path,
    redacted_image: Path,
    source_root: Path | None = None,
) -> int:
    policy = load_policy(policy_path)
    repo_root = source_root or repository_root_from_policy(policy_path)
    repo_data = load_trivy_json(repo_json, "repository")
    image_data = load_trivy_json(image_json, "image")
    repo_findings = collect_findings(repo_data, "repository")
    image_findings = collect_findings(image_data, "image")
    remaining = [
        item
        for item in repo_findings + image_findings
        if not is_allowlisted(item, policy["exceptions"], repo_root=repo_root)
    ]
    write_json(
        redacted_repo,
        evidence_document(
            "repository", repo_findings, policy["exceptions"], repo_root=repo_root
        ),
    )
    write_json(
        redacted_image,
        evidence_document(
            "image", image_findings, policy["exceptions"], repo_root=repo_root
        ),
    )
    if remaining:
        print(
            f"secret-scan FAIL: {len(remaining)} secret finding(s) not covered by reviewed exceptions",
            file=sys.stderr,
        )
        for item in remaining:
            print(
                f"secret-scan finding: {format_finding(item, repo_root=repo_root)}",
                file=sys.stderr,
            )
        return 1
    allowlisted = len(repo_findings) + len(image_findings)
    print(f"secret-scan OK: 0 remaining findings ({allowlisted} allowlisted)")
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)

    skip_p = sub.add_parser("skip-paths", help="print repo-relative skip paths")
    skip_p.add_argument("--policy", required=True)

    eval_p = sub.add_parser("evaluate", help="evaluate repository and image JSON")
    eval_p.add_argument("--policy", required=True)
    eval_p.add_argument("--source-root", type=Path)
    eval_p.add_argument("--repo-json", required=True)
    eval_p.add_argument("--image-json", required=True)
    eval_p.add_argument("--redacted-repo", required=True)
    eval_p.add_argument("--redacted-image", required=True)

    args = parser.parse_args(argv)
    try:
        if args.command == "skip-paths":
            return cmd_skip_paths(Path(args.policy))
        return cmd_evaluate(
            Path(args.policy),
            Path(args.repo_json),
            Path(args.image_json),
            Path(args.redacted_repo),
            Path(args.redacted_image),
            args.source_root,
        )
    except SecretScanError as exc:
        print(f"secret-scan FAIL: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
