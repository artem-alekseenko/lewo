#!/usr/bin/env python3
"""Regression tests for T301 dependency advisory/license checks."""

from __future__ import annotations

import importlib.util
import json
import os
import shutil
import stat
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).with_name("dependency-advisories.sh")
MODULE_PATH = Path(__file__).with_name("dependency_advisories.py")
SPEC = importlib.util.spec_from_file_location("dependency_advisories", MODULE_PATH)
assert SPEC and SPEC.loader
DA = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(DA)

DENY_TOML = """
[graph]
all-features = true

[advisories]
version = 2
yanked = "deny"
unmaintained = "workspace"
unused-ignored-advisory = "deny"
ignore = [
    { id = "RUSTSEC-2023-0071", reason = "temporary and narrowly scoped: rsa 0.9.10 via jsonwebtoken 10.4.0; remove after a compatible safe resolution" },
]

[licenses]
version = 2
allow = ["MIT"]
confidence-threshold = 0.8

[licenses.private]
ignore = true
"""

PROD_MANIFEST = """
[workspace]
[workspace.dependencies]
sqlx = { version = "=0.9.0" }
jsonwebtoken = { version = "=10.4.0" }
jsonschema = "=0.48.1"
serde = "1.0.0"
"""

PROBE_MANIFEST = """
[package]
name = "lewo_dependency_probes"
version = "0.1.0"
[dependencies]
sqlx = { version = "=0.9.0" }
jsonwebtoken = { version = "=10.4.0" }
jsonschema = "=0.48.1"
anyhow = "1.0.0"
"""

LOCKFILE = """
version = 4
[[package]]
name = "sqlx"
version = "0.9.0"
[[package]]
name = "jsonwebtoken"
version = "10.4.0"
[[package]]
name = "jsonschema"
version = "0.48.1"
[[package]]
name = "rsa"
version = "0.9.10"
[[package]]
name = "unrelated"
version = "1.2.3"
"""

PROBE_LOCKFILE = """
version = 4
[[package]]
name = "sqlx"
version = "0.9.0"
[[package]]
name = "jsonwebtoken"
version = "10.4.0"
[[package]]
name = "jsonschema"
version = "0.48.1"
[[package]]
name = "rsa"
version = "0.9.10"
[[package]]
name = "unrelated"
version = "9.9.9"
"""

PACKAGE_JSON = """
{
  "name": "lewo-web",
  "dependencies": {
    "firebase": "12.16.0"
  }
}
"""

PACKAGE_LOCK = """
{
  "lockfileVersion": 3,
  "packages": {
    "": {
      "dependencies": { "firebase": "12.16.0" }
    },
    "node_modules/firebase": {
      "version": "12.16.0",
      "license": "Apache-2.0"
    },
    "node_modules/idb": {
      "version": "8.0.3",
      "license": "ISC"
    }
  }
}
"""

SQLX_GATE = "Selected version: `sqlx` =0.9.0\n"
JWT_GATE = "Selected version: `jsonwebtoken` 10.4.0\n"
SCHEMA_GATE = "Selected validator: `jsonschema` 0.48.1\n"
FIREBASE_GATE = "Selected version: `firebase` 12.16.0\n"


def write_executable(path: Path, body: str) -> None:
    path.write_text(body, encoding="utf-8")
    path.chmod(path.stat().st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)


class DependencyAdvisoriesUnitTests(unittest.TestCase):
    def setUp(self) -> None:
        self.tmpdir = Path(tempfile.mkdtemp(prefix="lewo-dep-adv-"))
        self.repo = self.tmpdir / "repo"
        self._write_repo()

    def tearDown(self) -> None:
        subprocess.run(["rm", "-rf", str(self.tmpdir)], check=False)

    def _write_repo(
        self,
        *,
        deny: str = DENY_TOML,
        prod_lock: str = LOCKFILE,
        probe_lock: str = PROBE_LOCKFILE,
        prod_manifest: str = PROD_MANIFEST,
        probe_manifest: str = PROBE_MANIFEST,
        package_lock: str = PACKAGE_LOCK,
        jwt_gate: str = JWT_GATE,
    ) -> None:
        rollout = self.repo / "artifacts" / "rollout"
        backend = self.repo / "backend"
        probes = backend / "dependency-probes"
        web = self.repo / "web"
        for path in (rollout, probes, web):
            path.mkdir(parents=True, exist_ok=True)
        (rollout / "sqlx-pg18-gate.md").write_text(SQLX_GATE, encoding="utf-8")
        (rollout / "jsonwebtoken-gate.md").write_text(jwt_gate, encoding="utf-8")
        (rollout / "schema-validator-gate.md").write_text(SCHEMA_GATE, encoding="utf-8")
        (rollout / "firebase-web-sdk-gate.md").write_text(FIREBASE_GATE, encoding="utf-8")
        (backend / "deny.toml").write_text(deny, encoding="utf-8")
        (backend / "Cargo.toml").write_text(prod_manifest, encoding="utf-8")
        (backend / "Cargo.lock").write_text(prod_lock, encoding="utf-8")
        (probes / "Cargo.toml").write_text(probe_manifest, encoding="utf-8")
        (probes / "Cargo.lock").write_text(probe_lock, encoding="utf-8")
        (web / "package.json").write_text(PACKAGE_JSON, encoding="utf-8")
        (web / "package-lock.json").write_text(package_lock, encoding="utf-8")

    def test_matching_direct_versions_allow_lockfile_inequality(self) -> None:
        active = DA.run_static(self.repo)
        self.assertTrue(active)

    def test_candidate_inputs_use_trusted_policy_and_gate_records(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            source = Path(tmp) / "candidate"
            shutil.copytree(self.repo, source)
            (source / "backend" / "deny.toml").write_text("invalid candidate policy")
            (source / "artifacts/rollout/jsonwebtoken-gate.md").write_text("invalid candidate gate")
            self.assertTrue(DA.run_static(self.repo, source))

            lockfile = source / "web/package-lock.json"
            lock = json.loads(lockfile.read_text())
            lock["packages"]["node_modules/idb"]["license"] = "GPL-3.0"
            lockfile.write_text(json.dumps(lock))
            with self.assertRaisesRegex(DA.AdvisoryCheckError, "disallowed JavaScript license"):
                DA.run_static(self.repo, source)

    def test_production_lockfile_drift_fails(self) -> None:
        drifted = LOCKFILE.replace('name = "sqlx"\nversion = "0.9.0"', 'name = "sqlx"\nversion = "0.8.6"')
        self._write_repo(prod_lock=drifted)
        with self.assertRaises(DA.AdvisoryCheckError) as ctx:
            DA.run_static(self.repo)
        self.assertIn("unexplained direct-version drift", str(ctx.exception))
        self.assertIn("sqlx", str(ctx.exception))

    def test_missing_lockfile_entry_fails(self) -> None:
        missing = "\n".join(
            line
            for line in LOCKFILE.splitlines()
            if "jsonschema" not in line and "0.48.1" not in line
        )
        self._write_repo(prod_lock=missing + "\n")
        with self.assertRaises(DA.AdvisoryCheckError) as ctx:
            DA.run_static(self.repo)
        self.assertIn("missing jsonschema", str(ctx.exception))

    def test_gate_record_disagreement_fails(self) -> None:
        self._write_repo(jwt_gate="Selected version: `jsonwebtoken` 9.0.0\n")
        with self.assertRaises(DA.AdvisoryCheckError) as ctx:
            DA.run_static(self.repo)
        self.assertIn("gate-record disagreement", str(ctx.exception))

    def test_exception_version_mismatch_fails(self) -> None:
        drifted = LOCKFILE.replace('name = "rsa"\nversion = "0.9.10"', 'name = "rsa"\nversion = "0.9.11"')
        self._write_repo(prod_lock=drifted)
        with self.assertRaises(DA.AdvisoryCheckError) as ctx:
            DA.run_static(self.repo)
        self.assertIn("rsa", str(ctx.exception))

    def test_fixed_jwt_pin_allows_removing_the_exception(self) -> None:
        deny = DENY_TOML[: DENY_TOML.index("ignore = [")] + "ignore = []\n"
        self._write_repo(
            deny=deny,
            prod_lock=LOCKFILE.replace("10.4.0", "12.0.0").replace("0.9.10", "0.10.0"),
            probe_lock=PROBE_LOCKFILE.replace("10.4.0", "12.0.0").replace("0.9.10", "0.10.0"),
            prod_manifest=PROD_MANIFEST.replace("10.4.0", "12.0.0"),
            probe_manifest=PROBE_MANIFEST.replace("10.4.0", "12.0.0"),
            jwt_gate="Selected version: `jsonwebtoken` 12.0.0\n",
        )
        self.assertFalse(DA.run_static(self.repo))

    def test_firebase_manifest_drift_fails(self) -> None:
        lock = json.loads(PACKAGE_LOCK)
        lock["packages"]["node_modules/firebase"]["version"] = "12.0.0"
        self._write_repo(package_lock=json.dumps(lock))
        with self.assertRaises(DA.AdvisoryCheckError) as ctx:
            DA.run_static(self.repo)
        self.assertIn("firebase", str(ctx.exception))

    def test_disallowed_js_license_fails(self) -> None:
        lock = json.loads(PACKAGE_LOCK)
        lock["packages"]["node_modules/idb"]["license"] = "GPL-3.0"
        self._write_repo(package_lock=json.dumps(lock))
        with self.assertRaises(DA.AdvisoryCheckError) as ctx:
            DA.run_static(self.repo)
        self.assertIn("disallowed JavaScript license", str(ctx.exception))

    def test_cargo_audit_success_is_insufficient_while_exception_active(self) -> None:
        payload = {"vulnerabilities": {"found": False, "count": 0, "list": []}}
        with self.assertRaises(DA.AdvisoryCheckError) as ctx:
            DA.evaluate_cargo_audit(payload, 0, True)
        self.assertIn("raw cargo audit success is not sufficient", str(ctx.exception))

    def test_cargo_audit_expected_exception_is_visible(self) -> None:
        payload = {
            "vulnerabilities": {
                "found": True,
                "count": 1,
                "list": [
                    {
                        "advisory": {"id": "RUSTSEC-2023-0071"},
                        "package": {"name": "rsa", "version": "0.9.10"},
                    }
                ],
            }
        }
        message = DA.evaluate_cargo_audit(payload, 1, True)
        self.assertIn("RUSTSEC-2023-0071", message)
        self.assertIn("not the pass criterion", message)

    def test_cargo_audit_extra_vulnerability_fails(self) -> None:
        payload = {
            "vulnerabilities": {
                "found": True,
                "count": 2,
                "list": [
                    {
                        "advisory": {"id": "RUSTSEC-2023-0071"},
                        "package": {"name": "rsa", "version": "0.9.10"},
                    },
                    {
                        "advisory": {"id": "RUSTSEC-2026-0258"},
                        "package": {"name": "h2", "version": "0.4.15"},
                    },
                ],
            }
        }
        with self.assertRaises(DA.AdvisoryCheckError) as ctx:
            DA.evaluate_cargo_audit(payload, 1, True)
        self.assertIn("unreviewed Rust advisory", str(ctx.exception))

    def test_npm_production_vulnerability_fails(self) -> None:
        payload = {
            "metadata": {"vulnerabilities": {"total": 1, "high": 1}},
            "vulnerabilities": {"fast-uri": {"severity": "high"}},
        }
        with self.assertRaises(DA.AdvisoryCheckError) as ctx:
            DA.evaluate_npm_audit(payload)
        self.assertIn("unreviewed JavaScript production advisory", str(ctx.exception))

    def test_npm_clean_production_audit_passes(self) -> None:
        payload = {"metadata": {"vulnerabilities": {"total": 0}}}
        message = DA.evaluate_npm_audit(payload)
        self.assertIn("no vulnerabilities", message)


class DependencyAdvisoriesScriptTests(unittest.TestCase):
    def setUp(self) -> None:
        self.tmpdir = Path(tempfile.mkdtemp(prefix="lewo-dep-adv-script-"))
        self.bin_dir = self.tmpdir / "bin"
        self.bin_dir.mkdir()
        self.repo = self.tmpdir / "repo"
        script_dir = self.repo / "deploy" / "scripts"
        script_dir.mkdir(parents=True)
        self.script = script_dir / "dependency-advisories.sh"
        self.script.write_text(SCRIPT.read_text(encoding="utf-8"), encoding="utf-8")
        self.script.chmod(self.script.stat().st_mode | stat.S_IXUSR)
        (script_dir / "dependency_advisories.py").write_text(
            MODULE_PATH.read_text(encoding="utf-8"),
            encoding="utf-8",
        )
        unit = DependencyAdvisoriesUnitTests()
        unit.repo = self.repo
        unit._write_repo()
        inherited_path = os.pathsep.join(
            part
            for part in os.environ.get("PATH", "").split(os.pathsep)
            if part
            and not (Path(part) / "cargo-deny").exists()
            and not (Path(part) / "cargo-audit").exists()
        )
        self.env = {
            "PATH": f"{self.bin_dir}{os.pathsep}{inherited_path}",
            "HOME": str(self.tmpdir),
            "TMPDIR": str(self.tmpdir),
        }

    def tearDown(self) -> None:
        subprocess.run(["rm", "-rf", str(self.tmpdir)], check=False)

    def _install(self, name: str, body: str) -> None:
        write_executable(self.bin_dir / name, body)

    def _install_success_tools(self, audit_json: dict, npm_json: dict) -> None:
        audit_text = json.dumps(audit_json)
        npm_text = json.dumps(npm_json)
        self._install(
            "cargo",
            "#!/bin/sh\n"
            "cmd=\"${1:-}\"\n"
            "shift || true\n"
            "case \"$cmd\" in\n"
            "  audit) exec cargo-audit \"$@\" ;;\n"
            "  deny) exec cargo-deny \"$@\" ;;\n"
            "  *) echo \"unexpected cargo $cmd\" >&2; exit 1 ;;\n"
            "esac\n",
        )
        self._install(
            "cargo-deny",
            "#!/bin/sh\necho 'advisories ok, licenses ok'\nexit 0\n",
        )
        self._install(
            "cargo-audit",
            "#!/bin/sh\n"
            "for arg in \"$@\"; do\n"
            "  if [ \"$arg\" = --json ]; then\n"
            f"    printf '%s\\n' '{audit_text}'\n"
            "    exit 1\n"
            "  fi\n"
            "done\n"
            "echo 'Crate: rsa'\n"
            "echo 'ID:        RUSTSEC-2023-0071'\n"
            "exit 1\n",
        )
        self._install(
            "npm",
            "#!/bin/sh\n"
            "for arg in \"$@\"; do\n"
            "  if [ \"$arg\" = --json ]; then\n"
            f"    printf '%s\\n' '{npm_text}'\n"
            "    exit 0\n"
            "  fi\n"
            "done\n"
            "echo 'found 0 vulnerabilities'\n"
            "exit 0\n",
        )

    def run_script(self) -> subprocess.CompletedProcess[str]:
        return subprocess.run(
            ["/bin/bash", str(self.script)],
            cwd=str(self.repo),
            env=self.env,
            text=True,
            capture_output=True,
            check=False,
        )

    def test_script_requires_cargo_deny(self) -> None:
        self._install("cargo", "#!/bin/sh\nexit 0\n")
        self._install("cargo-audit", "#!/bin/sh\nexit 0\n")
        self._install("npm", "#!/bin/sh\nexit 0\n")
        result = self.run_script()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("cargo-deny is required", result.stderr)

    def test_script_runs_deny_and_keeps_audit_visible(self) -> None:
        self._install_success_tools(
            {
                "vulnerabilities": {
                    "found": True,
                    "count": 1,
                    "list": [
                        {
                            "advisory": {"id": "RUSTSEC-2023-0071"},
                            "package": {"name": "rsa", "version": "0.9.10"},
                        }
                    ],
                }
            },
            {"metadata": {"vulnerabilities": {"total": 0}}},
        )
        result = self.run_script()
        self.assertEqual(result.returncode, 0, result.stderr + result.stdout)
        self.assertIn("RUSTSEC-2023-0071", result.stdout)
        self.assertIn("temporary reviewed exception", result.stdout)
        self.assertIn("advisories ok, licenses ok", result.stdout)
        self.assertIn("dependency-advisories OK:", result.stdout)

    def test_script_does_not_pass_audit_ignore_flag(self) -> None:
        text = SCRIPT.read_text(encoding="utf-8")
        self.assertNotIn("--ignore", text)
        self.assertIn("backend/deny.toml", text)
        self.assertIn("cargo deny", text)
        self.assertIn("cargo audit", text)
        self.assertIn("npm audit", text)


if __name__ == "__main__":
    unittest.main()
