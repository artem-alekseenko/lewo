#!/usr/bin/env python3
"""Test-only Python oracle for TA006 report parity.

Imports scripts/verify-agent-policies.py and runs the same cross-field helpers
against a single mutated report JSON (stdin). Not used by production runtime.
"""

from __future__ import annotations

import argparse
import importlib.util
import json
import sys
from pathlib import Path


def load_verifier(repo_root: Path):
    script = repo_root / "scripts" / "verify-agent-policies.py"
    spec = importlib.util.spec_from_file_location("verify_agent_policies", script)
    if spec is None or spec.loader is None:
        raise RuntimeError(f"unable to load {script}")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--kind",
        choices=("implementation", "review"),
        required=True,
    )
    parser.add_argument(
        "--repo-root",
        type=Path,
        default=None,
        help="Repository root (default: inferred from this script location)",
    )
    args = parser.parse_args()

    repo_root = (
        args.repo_root.resolve()
        if args.repo_root is not None
        else Path(__file__).resolve().parents[3]
    )
    agent_dir = repo_root / ".agent"
    mod = load_verifier(repo_root)

    data = json.load(sys.stdin)
    if not isinstance(data, dict):
        print(json.dumps({"ok": False, "diagnostics": ["root must be object"]}))
        return 1

    load_diags: list = []
    policy_set_path = agent_dir / "policy-set.json"
    policy_set = json.loads(policy_set_path.read_text(encoding="utf-8"))
    rule_owners = mod.collect_rule_ids(
        agent_dir, policy_set, load_diags, repo_root
    )
    known_rule_ids = set(rule_owners)
    if not known_rule_ids:
        print(
            json.dumps(
                {
                    "ok": False,
                    "diagnostics": ["unable to load known rule IDs"],
                }
            )
        )
        return 1

    diagnostics: list = []
    display = "<parity-fixture>"
    if args.kind == "implementation":
        mod.validate_implementation_report(
            data, diagnostics, display, known_rule_ids
        )
    else:
        expected_policy_version = policy_set.get("policy_version")
        if not isinstance(expected_policy_version, str):
            expected_policy_version = None
        mod.validate_review_result(
            data,
            diagnostics,
            display,
            known_rule_ids,
            expected_policy_version,
        )

    # Same post-helper rule_id sweep as the package verifier main loop.
    for key in ("deviations", "blockers", "residual_risks"):
        items = data.get(key)
        if not isinstance(items, list):
            continue
        for item_index, item in enumerate(items):
            if not isinstance(item, dict):
                continue
            rule_id = item.get("rule_id")
            if (
                isinstance(rule_id, str)
                and rule_id
                and rule_id not in known_rule_ids
            ):
                diagnostics.append(
                    mod.Diagnostic(
                        display,
                        f"{key}[{item_index}].rule_id {rule_id!r} "
                        "is not a known rule ID",
                    )
                )

    messages = [d.message for d in diagnostics]
    print(json.dumps({"ok": len(messages) == 0, "diagnostics": messages}))
    return 0 if len(messages) == 0 else 1


if __name__ == "__main__":
    raise SystemExit(main())
