#!/usr/bin/env python3
"""Static and scanner-result checks for T301 dependency advisories."""

from __future__ import annotations

import argparse
import json
import re
import sys
import tomllib
from pathlib import Path
from typing import Any

EXCEPTION_ID = "RUSTSEC-2023-0071"
EXCEPTION_CRATE = "rsa"
EXCEPTION_VERSION = "0.9.10"
EXCEPTION_VIA = "jsonwebtoken"
EXCEPTION_VIA_VERSION = "10.4.0"

RUST_GATES = (
    (
        "sqlx",
        "artifacts/rollout/sqlx-pg18-gate.md",
        (r"Selected version:\s*`sqlx`\s*=?\s*([0-9]+\.[0-9]+\.[0-9]+)",),
    ),
    (
        "jsonwebtoken",
        "artifacts/rollout/jsonwebtoken-gate.md",
        (r"Selected version:\s*`jsonwebtoken`\s*=?\s*([0-9]+\.[0-9]+\.[0-9]+)",),
    ),
    (
        "jsonschema",
        "artifacts/rollout/schema-validator-gate.md",
        (r"Selected validator:\s*`jsonschema`\s*=?\s*([0-9]+\.[0-9]+\.[0-9]+)",),
    ),
)

FIREBASE_GATE = (
    "firebase",
    "artifacts/rollout/firebase-web-sdk-gate.md",
    (r"Selected version:\s*`firebase`\s*=?\s*([0-9]+\.[0-9]+\.[0-9]+)",),
)

JS_LICENSE_ALLOW = frozenset(
    {
        "MIT",
        "MIT-0",
        "Apache-2.0",
        "Apache-2.0 WITH LLVM-exception",
        "BSD-2-Clause",
        "BSD-3-Clause",
        "ISC",
        "Unicode-3.0",
        "Zlib",
        "CC0-1.0",
        "CDLA-Permissive-2.0",
        "MPL-2.0",
        "BlueOak-1.0.0",
        "0BSD",
    }
)


class AdvisoryCheckError(Exception):
    """Fail-closed check error with a single-line message."""


def fail(message: str) -> None:
    raise AdvisoryCheckError(message)


def load_toml(path: Path) -> dict[str, Any]:
    if not path.is_file():
        fail(f"missing {path}")
    try:
        with path.open("rb") as handle:
            data = tomllib.load(handle)
    except (OSError, tomllib.TOMLDecodeError) as exc:
        fail(f"unable to parse {path}: {exc}")
    if not isinstance(data, dict):
        fail(f"invalid TOML document: {path}")
    return data


def read_text(path: Path) -> str:
    if not path.is_file():
        fail(f"missing {path}")
    try:
        return path.read_text(encoding="utf-8")
    except OSError as exc:
        fail(f"unable to read {path}: {exc}")


def extract_gate_version(path: Path, patterns: tuple[str, ...], label: str) -> str:
    text = read_text(path)
    for pattern in patterns:
        match = re.search(pattern, text)
        if match:
            return match.group(1)
    fail(f"gate-record disagreement: {path} has no accepted {label} version")


def normalize_req(value: str) -> str:
    return value.strip().lstrip("=").strip()


def direct_dep_version(deps: Any, name: str, source: Path) -> str:
    if not isinstance(deps, dict) or name not in deps:
        fail(f"missing direct {name} entry in {source}")
    spec = deps[name]
    if isinstance(spec, str):
        version = normalize_req(spec)
    elif isinstance(spec, dict) and isinstance(spec.get("version"), str):
        version = normalize_req(spec["version"])
    else:
        fail(f"missing direct {name} version in {source}")
    if not version:
        fail(f"missing direct {name} version in {source}")
    return version


def cargo_direct_versions(manifest: Path) -> dict[str, str]:
    data = load_toml(manifest)
    workspace = data.get("workspace")
    if isinstance(workspace, dict) and isinstance(workspace.get("dependencies"), dict):
        deps = workspace["dependencies"]
    else:
        deps = data.get("dependencies")
    versions = {}
    for name in ("sqlx", "jsonwebtoken", "jsonschema"):
        versions[name] = direct_dep_version(deps, name, manifest)
    return versions


def lock_versions(lockfile: Path, name: str) -> list[str]:
    data = load_toml(lockfile)
    packages = data.get("package")
    if not isinstance(packages, list):
        fail(f"missing package entries in {lockfile}")
    found: list[str] = []
    for package in packages:
        if not isinstance(package, dict):
            continue
        if package.get("name") != name:
            continue
        version = package.get("version")
        if not isinstance(version, str) or not version:
            fail(f"missing {name} version in {lockfile}")
        found.append(version)
    return found


def require_unique_lock_version(lockfile: Path, name: str, expected: str) -> str:
    found = lock_versions(lockfile, name)
    if not found:
        fail(f"missing {name} entry in {lockfile}")
    unique = sorted(set(found))
    if unique != [expected]:
        fail(
            f"unexplained direct-version drift: {name} in {lockfile} "
            f"is {', '.join(unique)}, expected {expected}"
        )
    return expected


def load_json(path: Path) -> Any:
    if not path.is_file():
        fail(f"missing {path}")
    try:
        with path.open(encoding="utf-8") as handle:
            return json.load(handle)
    except (OSError, json.JSONDecodeError, UnicodeError) as exc:
        fail(f"unable to parse JSON {path}: {exc}")


def firebase_manifest_version(package_json: Path) -> str:
    data = load_json(package_json)
    if not isinstance(data, dict):
        fail(f"invalid {package_json}")
    deps = data.get("dependencies")
    return direct_dep_version(deps, "firebase", package_json)


def firebase_lock_version(lockfile: Path) -> str:
    data = load_json(lockfile)
    if not isinstance(data, dict):
        fail(f"invalid {lockfile}")
    packages = data.get("packages")
    if not isinstance(packages, dict):
        fail(f"missing packages in {lockfile}")
    root = packages.get("")
    if isinstance(root, dict):
        root_deps = root.get("dependencies")
        if isinstance(root_deps, dict) and "firebase" in root_deps:
            root_ver = root_deps["firebase"]
            if not isinstance(root_ver, str) or not root_ver:
                fail(f"missing firebase entry in {lockfile} root dependencies")
        else:
            fail(f"missing firebase entry in {lockfile} root dependencies")
    else:
        fail(f"missing firebase entry in {lockfile} root dependencies")
    direct = packages.get("node_modules/firebase")
    if not isinstance(direct, dict):
        fail(f"missing firebase entry in {lockfile}")
    version = direct.get("version")
    if not isinstance(version, str) or not version:
        fail(f"missing firebase version in {lockfile}")
    if normalize_req(root_ver) != version:
        fail(
            f"unexplained direct-version drift: firebase root pin {root_ver} "
            f"!= lock version {version} in {lockfile}"
        )
    return version


def ignore_entries(deny: dict[str, Any], source: Path) -> list[dict[str, str]]:
    advisories = deny.get("advisories")
    if not isinstance(advisories, dict):
        fail(f"missing [advisories] in {source}")
    raw = advisories.get("ignore") or []
    if not isinstance(raw, list):
        fail(f"invalid advisories.ignore in {source}")
    parsed: list[dict[str, str]] = []
    for item in raw:
        if isinstance(item, str):
            parsed.append({"id": item, "reason": ""})
            continue
        if not isinstance(item, dict):
            fail(f"invalid advisories.ignore entry in {source}")
        ident = item.get("id")
        if not isinstance(ident, str) or not ident:
            fail(f"advisory ignore in {source} is missing id")
        reason = item.get("reason")
        parsed.append({"id": ident, "reason": reason if isinstance(reason, str) else ""})
    return parsed


def exception_is_active(deny: dict[str, Any], source: Path) -> dict[str, str] | None:
    matches = [entry for entry in ignore_entries(deny, source) if entry["id"] == EXCEPTION_ID]
    if not matches:
        extra = [entry["id"] for entry in ignore_entries(deny, source)]
        if extra:
            fail(f"unreviewed advisory ignore in {source}: {', '.join(extra)}")
        return None
    if len(matches) != 1:
        fail(f"duplicate {EXCEPTION_ID} ignore in {source}")
    others = [
        entry["id"]
        for entry in ignore_entries(deny, source)
        if entry["id"] != EXCEPTION_ID
    ]
    if others:
        fail(f"unreviewed advisory ignore in {source}: {', '.join(others)}")
    return matches[0]


def check_exception_policy(
    deny_path: Path,
    production_lock: Path,
    probe_lock: Path,
    jwt_gate_version: str,
) -> bool:
    deny = load_toml(deny_path)
    advisories = deny.get("advisories")
    if not isinstance(advisories, dict):
        fail(f"missing [advisories] in {deny_path}")
    if advisories.get("unused-ignored-advisory") != "deny":
        fail(f"{deny_path} must set unused-ignored-advisory = \"deny\"")
    active = exception_is_active(deny, deny_path)
    if active is None:
        return False
    if jwt_gate_version != EXCEPTION_VIA_VERSION:
        fail(
            "gate-record disagreement: jsonwebtoken-gate.md version "
            f"{jwt_gate_version} does not match exception via {EXCEPTION_VIA_VERSION}"
        )
    reason = active["reason"].lower()
    for token in (
        EXCEPTION_CRATE,
        EXCEPTION_VERSION,
        EXCEPTION_VIA,
        EXCEPTION_VIA_VERSION,
        "temporary",
    ):
        if token.lower() not in reason:
            fail(
                f"advisory exception {EXCEPTION_ID} in {deny_path} is not "
                f"narrowly scoped in its reason (missing {token})"
            )
    for lockfile in (production_lock, probe_lock):
        require_unique_lock_version(lockfile, EXCEPTION_CRATE, EXCEPTION_VERSION)
        require_unique_lock_version(lockfile, EXCEPTION_VIA, EXCEPTION_VIA_VERSION)
    return True


def check_rust_pins(repo: Path, policy_root: Path | None = None) -> dict[str, str]:
    expected: dict[str, str] = {}
    for name, rel, patterns in RUST_GATES:
        expected[name] = extract_gate_version((policy_root or repo) / rel, patterns, name)
    production_manifest = repo / "backend" / "Cargo.toml"
    production_lock = repo / "backend" / "Cargo.lock"
    probe_manifest = repo / "backend" / "dependency-probes" / "Cargo.toml"
    probe_lock = repo / "backend" / "dependency-probes" / "Cargo.lock"
    prod_direct = cargo_direct_versions(production_manifest)
    probe_direct = cargo_direct_versions(probe_manifest)
    for name, gate_version in expected.items():
        prod_ver = prod_direct[name]
        probe_ver = probe_direct[name]
        if prod_ver != gate_version:
            fail(
                f"gate-record disagreement: production {name} {prod_ver} "
                f"!= gate {gate_version}"
            )
        if probe_ver != gate_version:
            fail(
                f"gate-record disagreement: probe {name} {probe_ver} "
                f"!= gate {gate_version}"
            )
        require_unique_lock_version(production_lock, name, gate_version)
        require_unique_lock_version(probe_lock, name, gate_version)
    return expected


def check_firebase_pin(repo: Path, policy_root: Path | None = None) -> str:
    name, rel, patterns = FIREBASE_GATE
    gate_version = extract_gate_version((policy_root or repo) / rel, patterns, name)
    manifest = repo / "web" / "package.json"
    lockfile = repo / "web" / "package-lock.json"
    manifest_ver = firebase_manifest_version(manifest)
    lock_ver = firebase_lock_version(lockfile)
    if manifest_ver != gate_version:
        fail(
            f"gate-record disagreement: web {name} {manifest_ver} != gate {gate_version}"
        )
    if lock_ver != gate_version:
        fail(
            f"unexplained direct-version drift: web lockfile {name} {lock_ver} "
            f"!= gate {gate_version}"
        )
    return gate_version


def check_js_licenses(repo: Path) -> None:
    lockfile = repo / "web" / "package-lock.json"
    data = load_json(lockfile)
    if not isinstance(data, dict):
        fail(f"invalid {lockfile}")
    packages = data.get("packages")
    if not isinstance(packages, dict):
        fail(f"missing packages in {lockfile}")
    for name, pkg in packages.items():
        if name == "":
            continue
        if not isinstance(pkg, dict):
            fail(f"invalid package entry {name} in {lockfile}")
        license_id = pkg.get("license")
        if not isinstance(license_id, str) or not license_id:
            fail(f"missing license for {name} in {lockfile}")
        if license_id not in JS_LICENSE_ALLOW:
            fail(f"disallowed JavaScript license {license_id} for {name}")


def cargo_audit_vulns(payload: Any) -> list[dict[str, str]]:
    if not isinstance(payload, dict):
        fail("invalid cargo audit JSON")
    vulns = payload.get("vulnerabilities")
    if not isinstance(vulns, dict):
        fail("invalid cargo audit JSON vulnerabilities")
    items = vulns.get("list") or []
    if not isinstance(items, list):
        fail("invalid cargo audit JSON vulnerability list")
    parsed: list[dict[str, str]] = []
    for item in items:
        if not isinstance(item, dict):
            fail("invalid cargo audit vulnerability entry")
        advisory = item.get("advisory") or {}
        package = item.get("package") or {}
        if not isinstance(advisory, dict) or not isinstance(package, dict):
            fail("invalid cargo audit vulnerability entry")
        ident = advisory.get("id")
        crate = package.get("name")
        version = package.get("version")
        if not isinstance(ident, str) or not ident:
            fail("cargo audit vulnerability missing id")
        if not isinstance(crate, str) or not crate:
            fail(f"cargo audit vulnerability {ident} missing package")
        if not isinstance(version, str) or not version:
            fail(f"cargo audit vulnerability {ident} missing version")
        parsed.append({"id": ident, "crate": crate, "version": version})
    return parsed


def evaluate_cargo_audit(payload: Any, exit_code: int, exception_active: bool) -> str:
    vulns = cargo_audit_vulns(payload)
    extra = [item for item in vulns if item["id"] != EXCEPTION_ID]
    if extra:
        formatted = ", ".join(f"{item['id']} ({item['crate']} {item['version']})" for item in extra)
        fail(f"unreviewed Rust advisory: {formatted}")
    matched = [item for item in vulns if item["id"] == EXCEPTION_ID]
    if exception_active:
        if exit_code == 0:
            fail(
                "raw cargo audit success is not sufficient while "
                f"{EXCEPTION_ID} remains in backend/deny.toml"
            )
        if not matched:
            fail(
                f"advisory exception {EXCEPTION_ID} no longer matches its intended "
                f"package/version ({EXCEPTION_CRATE} {EXCEPTION_VERSION})"
            )
        for item in matched:
            if item["crate"] != EXCEPTION_CRATE or item["version"] != EXCEPTION_VERSION:
                fail(
                    f"advisory exception {EXCEPTION_ID} no longer matches its intended "
                    f"package/version: found {item['crate']} {item['version']}"
                )
        return (
            f"visible temporary exception {EXCEPTION_ID} on "
            f"{EXCEPTION_CRATE} {EXCEPTION_VERSION} via {EXCEPTION_VIA} "
            f"{EXCEPTION_VIA_VERSION}; cargo audit is not the pass criterion"
        )
    if matched:
        fail(
            f"{EXCEPTION_ID} is still present but backend/deny.toml no longer "
            "records the reviewed exception"
        )
    if exit_code != 0:
        fail(f"cargo audit failed with exit {exit_code} and no reviewed exception")
    return "cargo audit reports no vulnerabilities; reviewed exception is not active"


def evaluate_npm_audit(payload: Any) -> str:
    if not isinstance(payload, dict):
        fail("invalid npm audit JSON")
    metadata = payload.get("metadata") or {}
    if not isinstance(metadata, dict):
        fail("invalid npm audit JSON metadata")
    totals = metadata.get("vulnerabilities") or {}
    if not isinstance(totals, dict):
        fail("invalid npm audit JSON vulnerability totals")
    total = totals.get("total")
    if not isinstance(total, int):
        fail("invalid npm audit JSON total")
    if total > 0:
        names = []
        vulns = payload.get("vulnerabilities") or {}
        if isinstance(vulns, dict):
            for name, body in vulns.items():
                severity = body.get("severity") if isinstance(body, dict) else "unknown"
                names.append(f"{name} ({severity})")
        detail = ", ".join(names) if names else f"{total} unreviewed"
        fail(f"unreviewed JavaScript production advisory: {detail}")
    return "npm production audit reports no vulnerabilities"


def exception_visibility_lines(active: bool) -> list[str]:
    if not active:
        return [
            "dependency-advisories NOTE: no RUSTSEC-2023-0071 ignore in backend/deny.toml",
        ]
    return [
        f"dependency-advisories NOTE: temporary reviewed exception {EXCEPTION_ID}",
        f"  crate: {EXCEPTION_CRATE} {EXCEPTION_VERSION} (via {EXCEPTION_VIA} {EXCEPTION_VIA_VERSION})",
        "  policy: backend/deny.toml",
        "  evidence: artifacts/rollout/jsonwebtoken-gate.md",
        "  raw cargo audit is expected to report this advisory and is not the pass criterion",
        "  remove this exception after a compatible safe resolution",
    ]


def run_static(repo: Path, source_root: Path | None = None) -> bool:
    source = source_root or repo
    rust_versions = check_rust_pins(source, repo)
    firebase = check_firebase_pin(source, repo)
    check_js_licenses(source)
    active = check_exception_policy(
        repo / "backend" / "deny.toml",
        source / "backend" / "Cargo.lock",
        source / "backend" / "dependency-probes" / "Cargo.lock",
        rust_versions["jsonwebtoken"],
    )
    print(f"dependency-advisories OK: sqlx={rust_versions['sqlx']} jsonwebtoken={rust_versions['jsonwebtoken']} jsonschema={rust_versions['jsonschema']} firebase={firebase}")
    print(f"dependency-advisories exception_active={'yes' if active else 'no'}")
    for line in exception_visibility_lines(active):
        print(line)
    return active


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description="T301 dependency advisory checks")
    parser.add_argument("--repo-root", type=Path, default=None)
    sub = parser.add_subparsers(dest="command", required=True)
    static = sub.add_parser("static")
    static.add_argument("--source-root", type=Path)
    audit = sub.add_parser("evaluate-cargo-audit")
    audit.add_argument("--json", type=Path, required=True)
    audit.add_argument("--exit-code", type=int, required=True)
    audit.add_argument("--exception-active", action="store_true")
    npm = sub.add_parser("evaluate-npm-audit")
    npm.add_argument("--json", type=Path, required=True)
    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    repo = (args.repo_root or Path.cwd()).resolve()
    try:
        if args.command == "static":
            run_static(repo, args.source_root)
        elif args.command == "evaluate-cargo-audit":
            payload = load_json(args.json)
            message = evaluate_cargo_audit(payload, args.exit_code, args.exception_active)
            print(f"dependency-advisories OK: {message}")
        elif args.command == "evaluate-npm-audit":
            payload = load_json(args.json)
            message = evaluate_npm_audit(payload)
            print(f"dependency-advisories OK: {message}")
        else:
            fail(f"unknown command {args.command}")
    except AdvisoryCheckError as exc:
        print(f"dependency-advisories FAIL: {exc}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
