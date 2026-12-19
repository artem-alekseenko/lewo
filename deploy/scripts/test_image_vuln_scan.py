#!/usr/bin/env python3
"""Regression tests for deploy/scripts/image-vuln-scan.sh (T304)."""

from __future__ import annotations

import importlib.util
import json
import os
import stat
import subprocess
import tempfile
import unittest
from pathlib import Path

if __package__:
    from .image_archive_test_fixtures import CONFIG_SECRET, VALID_ID, inspect_and_save_stub
else:
    from image_archive_test_fixtures import CONFIG_SECRET, VALID_ID, inspect_and_save_stub

SCRIPT = Path(__file__).with_name("image-vuln-scan.sh")
HELPER = Path(__file__).with_name("image_vuln_scan.py")
POLICY = Path(__file__).resolve().parents[1] / "SECURITY_SCAN_POLICY.md"
SPEC = importlib.util.spec_from_file_location("image_vuln_scan", HELPER)
assert SPEC and SPEC.loader
IV = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(IV)

PINNED_TRIVY = (
    "aquasec/trivy:0.76.2@"
    "sha256:8f6bb947dbc528902e11f2f5be52f7b519f6a39d5d148f41166f2040499768fb"
)
NONROOT = "65532:65532"
SECRET = "lewo-test-bearer-token-do-not-leak"
CLEAN_JSON = '{"SchemaVersion":2,"Results":[]}\n'
MISSING_RESULTS_JSON = '{"SchemaVersion":2}\n'
DESCRIPTION = f"advisory body must not leak {SECRET}"


def vuln_json(
    *,
    vuln_id: str = "CVE-2024-0001",
    pkg: str = "openssl",
    version: str = "3.0.11",
    severity: str = "HIGH",
    target: str = "debian 12",
) -> str:
    return json.dumps(
        {
            "SchemaVersion": 2,
            "Results": [
                {
                    "Target": target,
                    "Class": "os-pkgs",
                    "Vulnerabilities": [
                        {
                            "VulnerabilityID": vuln_id,
                            "PkgName": pkg,
                            "InstalledVersion": version,
                            "Severity": severity,
                            "Title": DESCRIPTION,
                            "Description": DESCRIPTION,
                            "PrimaryURL": "https://example.invalid/cve",
                        }
                    ],
                }
            ],
        }
    )


def write_executable(path: Path, body: str) -> None:
    path.write_text(body, encoding="utf-8")
    path.chmod(path.stat().st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)


def policy_with_exceptions(exceptions: list[dict[str, str]]) -> str:
    policy = IV.load_policy(POLICY)
    policy["exceptions"] = exceptions
    return "```json\n" + json.dumps(policy) + "\n```\n"


class ImageVulnHelperTests(unittest.TestCase):
    def setUp(self) -> None:
        self.tmpdir = Path(tempfile.mkdtemp(prefix="lewo-image-vuln-eval-"))

    def tearDown(self) -> None:
        subprocess.run(["rm", "-rf", str(self.tmpdir)], check=False)

    def test_policy_declares_fail_closed_image_vulnerability_scanning(self) -> None:
        text = POLICY.read_text(encoding="utf-8")
        self.assertIn("ADR-0006", text)
        self.assertIn("fails closed", text.lower())
        self.assertIn("image-vuln-scan.sh", text)
        self.assertIn(PINNED_TRIVY, text)
        self.assertIn("fail_severities", text)
        policy = IV.load_policy(POLICY)
        self.assertEqual(policy["scan"], "image-vulnerability")
        self.assertEqual(set(policy["fail_severities"]), {"CRITICAL", "HIGH"})

    def test_high_finding_fails_and_is_redacted(self) -> None:
        image_json = self.tmpdir / "image.json"
        redacted = self.tmpdir / "out" / "image.json"
        image_json.write_text(vuln_json(), encoding="utf-8")
        code = IV.cmd_evaluate(POLICY, image_json, redacted, VALID_ID)
        self.assertEqual(code, 1)
        published = redacted.read_text(encoding="utf-8")
        self.assertNotIn(SECRET, published)
        self.assertNotIn("Description", published)
        self.assertNotIn("Title", published)
        self.assertNotIn("Env", published)
        data = json.loads(published)
        self.assertEqual(data["image_digest"], VALID_ID)
        self.assertEqual(data["remaining_count"], 1)
        self.assertEqual(data["findings"][0]["vulnerability_id"], "CVE-2024-0001")

    def test_low_finding_does_not_fail_policy(self) -> None:
        image_json = self.tmpdir / "image.json"
        redacted = self.tmpdir / "out" / "image.json"
        image_json.write_text(vuln_json(severity="LOW"), encoding="utf-8")
        code = IV.cmd_evaluate(POLICY, image_json, redacted, VALID_ID)
        self.assertEqual(code, 0)
        data = json.loads(redacted.read_text(encoding="utf-8"))
        self.assertEqual(data["remaining_count"], 0)
        self.assertEqual(data["below_threshold_count"], 1)
        self.assertFalse(data["findings"][0]["fails_policy"])
        self.assertNotIn(SECRET, redacted.read_text(encoding="utf-8"))

    def test_allowlisted_cve_package_version_is_not_a_failure(self) -> None:
        policy_path = self.tmpdir / "SECURITY_SCAN_POLICY.md"
        policy_path.write_text(
            policy_with_exceptions(
                [
                    {
                        "vulnerability_id": "CVE-2024-0001",
                        "pkg_name": "openssl",
                        "installed_version": "3.0.11",
                        "reason": "temporary reviewed exception for the test fixture",
                    }
                ]
            ),
            encoding="utf-8",
        )
        image_json = self.tmpdir / "image.json"
        redacted = self.tmpdir / "out" / "image.json"
        image_json.write_text(vuln_json(), encoding="utf-8")
        code = IV.cmd_evaluate(policy_path, image_json, redacted, VALID_ID)
        self.assertEqual(code, 0)
        data = json.loads(redacted.read_text(encoding="utf-8"))
        self.assertEqual(data["remaining_count"], 0)
        self.assertTrue(data["findings"][0]["allowlisted"])
        self.assertNotIn(SECRET, redacted.read_text(encoding="utf-8"))

    def test_exception_does_not_match_different_installed_version(self) -> None:
        policy_path = self.tmpdir / "SECURITY_SCAN_POLICY.md"
        policy_path.write_text(
            policy_with_exceptions(
                [
                    {
                        "vulnerability_id": "CVE-2024-0001",
                        "pkg_name": "openssl",
                        "installed_version": "3.0.10",
                        "reason": "temporary reviewed exception for the test fixture",
                    }
                ]
            ),
            encoding="utf-8",
        )
        image_json = self.tmpdir / "image.json"
        redacted = self.tmpdir / "out" / "image.json"
        image_json.write_text(vuln_json(version="3.0.11"), encoding="utf-8")
        code = IV.cmd_evaluate(policy_path, image_json, redacted, VALID_ID)
        self.assertEqual(code, 1)
        data = json.loads(redacted.read_text(encoding="utf-8"))
        self.assertEqual(data["remaining_count"], 1)
        self.assertFalse(data["findings"][0]["allowlisted"])

    def test_wildcard_exception_is_rejected(self) -> None:
        policy_path = self.tmpdir / "SECURITY_SCAN_POLICY.md"
        policy_path.write_text(
            policy_with_exceptions(
                [
                    {
                        "vulnerability_id": "*",
                        "pkg_name": "openssl",
                        "installed_version": "3.0.11",
                        "reason": "blanket wildcard must not be accepted",
                    }
                ]
            ),
            encoding="utf-8",
        )
        with self.assertRaises(IV.ImageVulnScanError):
            IV.load_policy(policy_path)

    def test_invalid_digest_fails_closed(self) -> None:
        image_json = self.tmpdir / "image.json"
        image_json.write_text(CLEAN_JSON, encoding="utf-8")
        with self.assertRaises(IV.ImageVulnScanError):
            IV.cmd_evaluate(
                POLICY, image_json, self.tmpdir / "out" / "image.json", "sha256:abcd"
            )

    def test_invalid_json_fails_closed(self) -> None:
        image_json = self.tmpdir / "image.json"
        image_json.write_text("not-json\n", encoding="utf-8")
        with self.assertRaises(IV.ImageVulnScanError):
            IV.cmd_evaluate(
                POLICY, image_json, self.tmpdir / "out" / "image.json", VALID_ID
            )

    def test_missing_results_fails_without_clean_evidence(self) -> None:
        image_json = self.tmpdir / "image.json"
        redacted = self.tmpdir / "out" / "image.json"
        image_json.write_text(MISSING_RESULTS_JSON, encoding="utf-8")
        with self.assertRaises(IV.ImageVulnScanError) as raised:
            IV.cmd_evaluate(POLICY, image_json, redacted, VALID_ID)
        self.assertIn("unusable", str(raised.exception))
        self.assertFalse(redacted.exists())

    def test_missing_severity_is_unusable(self) -> None:
        image_json = self.tmpdir / "image.json"
        redacted = self.tmpdir / "out" / "image.json"
        image_json.write_text(
            json.dumps(
                {
                    "SchemaVersion": 2,
                    "Results": [
                        {
                            "Target": "debian 12",
                            "Vulnerabilities": [
                                {
                                    "VulnerabilityID": "CVE-2024-0001",
                                    "PkgName": "openssl",
                                    "InstalledVersion": "3.0.11",
                                }
                            ],
                        }
                    ],
                }
            ),
            encoding="utf-8",
        )
        with self.assertRaises(IV.ImageVulnScanError):
            IV.cmd_evaluate(POLICY, image_json, redacted, VALID_ID)
        self.assertFalse(redacted.exists())


class ImageVulnScriptTests(unittest.TestCase):
    def setUp(self) -> None:
        self.tmpdir = Path(tempfile.mkdtemp(prefix="lewo-image-vuln-scan-"))
        self.bin_dir = self.tmpdir / "bin"
        self.bin_dir.mkdir()
        self.repo = self.tmpdir / "repo"
        script_dir = self.repo / "deploy" / "scripts"
        script_dir.mkdir(parents=True)
        self.script = script_dir / "image-vuln-scan.sh"
        self.script.write_text(SCRIPT.read_text(encoding="utf-8"), encoding="utf-8")
        self.script.chmod(self.script.stat().st_mode | stat.S_IXUSR)
        (script_dir / "verify-image-archive.py").write_bytes(
            SCRIPT.with_name("verify-image-archive.py").read_bytes()
        )
        (script_dir / "image_vuln_scan.py").write_text(
            HELPER.read_text(encoding="utf-8"), encoding="utf-8"
        )
        (self.repo / "deploy" / "SECURITY_SCAN_POLICY.md").write_text(
            POLICY.read_text(encoding="utf-8"), encoding="utf-8"
        )
        self.out_dir = self.repo / "artifacts" / "security" / "image-vuln-scan"
        self.digest_path = self.repo / "artifacts" / "security" / "image-digest.txt"
        inherited_path = os.pathsep.join(
            part
            for part in os.environ.get("PATH", "").split(os.pathsep)
            if part and not (Path(part) / "trivy").exists()
        )
        self.env = {
            "PATH": f"{self.bin_dir}{os.pathsep}{inherited_path}",
            "HOME": str(self.tmpdir),
            "TMPDIR": str(self.tmpdir),
            "LEWO_POSTGRES_PASSWORD": SECRET,
        }

    def tearDown(self) -> None:
        subprocess.run(["rm", "-rf", str(self.tmpdir)], check=False)

    def install_docker(self, body: str) -> None:
        write_executable(self.bin_dir / "docker", body)

    def install_trivy(self, body: str) -> None:
        write_executable(self.bin_dir / "trivy", body)

    def inspect_and_save_prefix(self, **inspect: str) -> str:
        return inspect_and_save_stub(self.tmpdir, **inspect)

    def install_working_trivy(self, payload: str = CLEAN_JSON) -> None:
        image_file = self.tmpdir / "trivy-image.json"
        image_file.write_text(payload, encoding="utf-8")
        env_probe = self.tmpdir / "trivy-env-probe"
        self.install_trivy(
            "#!/bin/sh\n"
            "set -eu\n"
            f"touch '{self.tmpdir / 'scanner-invoked'}'\n"
            f"printf '%s' \"${{LEWO_POSTGRES_PASSWORD-UNSET}}\" > '{env_probe}'\n"
            "if [ -n \"${LEWO_POSTGRES_PASSWORD:-}\" ]; then\n"
            "  echo host secret environment forwarded to local trivy >&2\n"
            "  exit 1\n"
            "fi\n"
            "dest=\"\"\n"
            "saw_vuln=0\n"
            "saw_secret=0\n"
            "while [ $# -gt 0 ]; do\n"
            "  case \"$1\" in\n"
            "    --output) shift; dest=\"$1\" ;;\n"
            "    --scanners)\n"
            "      shift\n"
            "      if [ \"$1\" = vuln ]; then saw_vuln=1; fi\n"
            "      if [ \"$1\" = secret ]; then saw_secret=1; fi\n"
            "      ;;\n"
            "  esac\n"
            "  shift || true\n"
            "done\n"
            "if [ \"$saw_vuln\" != 1 ] || [ \"$saw_secret\" = 1 ]; then\n"
            "  echo expected --scanners vuln only >&2\n"
            "  exit 1\n"
            "fi\n"
            "mkdir -p \"$(dirname \"$dest\")\"\n"
            f"cat '{image_file}' > \"$dest\"\n"
        )

    def install_docker_fallback(self, payload: str = CLEAN_JSON, **inspect: str) -> None:
        image_file = self.tmpdir / "docker-trivy-image.json"
        image_file.write_text(payload, encoding="utf-8")
        prefix = self.inspect_and_save_prefix(**inspect)
        self.install_docker(
            prefix
            + "if [ \"${1:-}\" = run ]; then\n"
            f"  touch '{self.tmpdir / 'scanner-invoked'}'\n"
            "  host_out=\"\"\n"
            "  dest=\"\"\n"
            "  saw_sock=0\n"
            "  saw_vuln=0\n"
            "  saw_secret=0\n"
            "  shift\n"
            "  while [ $# -gt 0 ]; do\n"
            "    case \"$1\" in\n"
            "      -v)\n"
            "        shift\n"
            "        spec=\"$1\"\n"
            "        host=\"${spec%%:*}\"\n"
            "        rest=\"${spec#*:}\"\n"
            "        container=\"${rest%%:*}\"\n"
            "        if [ \"$container\" = \"/out\" ]; then\n"
            "          host_out=\"$host\"\n"
            "        fi\n"
            "        case \"$spec\" in\n"
            "          *docker.sock*) saw_sock=1 ;;\n"
            "        esac\n"
            "        ;;\n"
            "      --output)\n"
            "        shift\n"
            "        dest=\"$1\"\n"
            "        ;;\n"
            "      --scanners)\n"
            "        shift\n"
            "        if [ \"$1\" = vuln ]; then saw_vuln=1; fi\n"
            "        if [ \"$1\" = secret ]; then saw_secret=1; fi\n"
            "        ;;\n"
            "    esac\n"
            "    shift || true\n"
            "  done\n"
            "  if [ \"$saw_sock\" = 1 ]; then\n"
            "    echo docker.sock mounted >&2\n"
            "    exit 1\n"
            "  fi\n"
            "  if [ \"$saw_vuln\" != 1 ] || [ \"$saw_secret\" = 1 ]; then\n"
            "    echo expected --scanners vuln only >&2\n"
            "    exit 1\n"
            "  fi\n"
            "  name=$(basename \"$dest\")\n"
            f"  cat '{image_file}' > \"${{host_out}}/${{name}}\"\n"
            "  exit 0\n"
            "fi\n"
            "echo unexpected docker args >&2\n"
            "exit 1\n"
        )

    def install_inspect_and_save_docker(self, **inspect: str) -> None:
        prefix = self.inspect_and_save_prefix(**inspect)
        self.install_docker(
            prefix
            + "echo unexpected docker args >&2\n"
            "exit 1\n"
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

    def test_script_does_not_mount_docker_sock_or_forward_host_secrets(self) -> None:
        text = SCRIPT.read_text(encoding="utf-8")
        self.assertNotIn("docker.sock", text)
        self.assertNotIn("--env-file", text)
        self.assertNotIn("LEWO_POSTGRES_PASSWORD", text)
        self.assertIn("--user", text)
        self.assertIn("@sha256:", text)
        self.assertIn("SECURITY_SCAN_POLICY.md", text)
        self.assertIn("artifacts/security/image-vuln-scan", text)
        self.assertIn("artifacts/security/image-digest.txt", text)
        self.assertIn("--scanners vuln", text)
        self.assertNotIn("--scanners secret", text)
        self.assertIn("env -i", text)

    def test_missing_docker_does_not_invent_a_digest_or_clean_scan(self) -> None:
        self.env["PATH"] = str(self.bin_dir)
        result = self.run_script()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("image-vuln-scan FAIL:", result.stderr)
        self.assertIn("docker is required", result.stderr)
        self.assertFalse(self.digest_path.exists())
        self.assertFalse((self.out_dir / "image.json").exists())
        self.assertNotIn(SECRET, result.stdout + result.stderr)

    def test_missing_image_fails_closed(self) -> None:
        self.install_inspect_and_save_docker(missing=True)
        self.install_working_trivy()
        result = self.run_script()
        self.assertEqual(result.returncode, 1)
        self.assertIn("missing", result.stderr)
        self.assertFalse(self.digest_path.exists())
        self.assertFalse((self.out_dir / "image.json").exists())

    def test_root_image_does_not_record_a_digest(self) -> None:
        self.install_inspect_and_save_docker(user="root")
        self.install_working_trivy()
        result = self.run_script()
        self.assertEqual(result.returncode, 1)
        self.assertIn("numeric non-root", result.stderr)
        self.assertFalse(self.digest_path.exists())

    def test_truncated_digest_is_rejected(self) -> None:
        self.install_inspect_and_save_docker(image_id="sha256:abcd")
        self.install_working_trivy()
        result = self.run_script()
        self.assertEqual(result.returncode, 1)
        self.assertIn("not an immutable sha256 digest", result.stderr)
        self.assertFalse(self.digest_path.exists())

    def test_missing_policy_fails_closed(self) -> None:
        (self.repo / "deploy" / "SECURITY_SCAN_POLICY.md").unlink()
        self.install_inspect_and_save_docker()
        self.install_working_trivy()
        result = self.run_script()
        self.assertEqual(result.returncode, 1)
        self.assertIn("policy", result.stderr)
        self.assertFalse((self.out_dir / "image.json").exists())

    def test_unpinned_trivy_image_is_rejected(self) -> None:
        self.install_docker_fallback()
        self.env["LEWO_TRIVY_IMAGE"] = "aquasec/trivy:latest"
        result = self.run_script()
        self.assertEqual(result.returncode, 1)
        self.assertIn("digest-pinned", result.stderr)
        self.assertFalse((self.out_dir / "image.json").exists())

    def test_local_trivy_clean_scan_records_digest_and_evidence(self) -> None:
        self.install_docker_fallback()
        self.install_working_trivy()
        result = self.run_script()
        self.assertEqual(result.returncode, 0, result.stderr)
        # The stub retargets the original tag as soon as it resolves the ID.
        self.assertEqual((self.tmpdir / "exported-id").read_text(), VALID_ID)
        self.assertEqual(self.digest_path.read_text(encoding="utf-8"), VALID_ID + "\n")
        published = (self.out_dir / "image.json").read_text(encoding="utf-8")
        self.assertNotIn(SECRET, published)
        data = json.loads(published)
        self.assertEqual(data.get("schema_version"), 1)
        self.assertEqual(data.get("image_digest"), VALID_ID)
        self.assertEqual(data.get("remaining_count"), 0)
        self.assertNotIn("Env", published)
        self.assertNotIn("Description", published)
        self.assertIn("image-vuln-scan OK:", result.stdout)
        combined = result.stdout + result.stderr
        self.assertNotIn(SECRET, combined)
        self.assertNotIn("Config.Env", combined)
        self.assertNotIn("should-not-print", combined)

    def test_high_finding_fails_after_recording_digest(self) -> None:
        self.install_docker_fallback(payload=vuln_json())
        self.install_working_trivy(payload=vuln_json())
        result = self.run_script()
        self.assertEqual(result.returncode, 1)
        self.assertEqual(self.digest_path.read_text(encoding="utf-8"), VALID_ID + "\n")
        self.assertIn("image-vuln-scan FAIL:", result.stderr)
        self.assertIn("CVE-2024-0001", result.stderr)
        self.assertNotIn(SECRET, result.stdout + result.stderr)
        published = (self.out_dir / "image.json").read_text(encoding="utf-8")
        self.assertNotIn(SECRET, published)
        self.assertNotIn("Description", published)
        data = json.loads(published)
        self.assertEqual(data["remaining_count"], 1)
        self.assertEqual(data["image_digest"], VALID_ID)

    def test_low_finding_passes_with_recorded_digest(self) -> None:
        payload = vuln_json(severity="LOW")
        self.install_docker_fallback(payload=payload)
        self.install_working_trivy(payload=payload)
        result = self.run_script()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("image-vuln-scan OK:", result.stdout)
        data = json.loads((self.out_dir / "image.json").read_text(encoding="utf-8"))
        self.assertEqual(data["below_threshold_count"], 1)
        self.assertEqual(data["remaining_count"], 0)

    def test_unknown_finding_is_reported_without_failing_the_scan(self) -> None:
        payload = vuln_json(severity="UNKNOWN")
        self.install_docker_fallback(payload=payload)
        self.install_working_trivy(payload=payload)
        result = self.run_script()
        self.assertEqual(result.returncode, 0, result.stderr)
        data = json.loads((self.out_dir / "image.json").read_text(encoding="utf-8"))
        self.assertEqual(data["remaining_count"], 0)
        self.assertEqual(data["below_threshold_count"], 1)
        self.assertEqual(data["findings"][0]["severity"], "UNKNOWN")
        self.assertFalse(data["findings"][0]["fails_policy"])
        self.assertFalse(data["findings"][0]["allowlisted"])

    def test_docker_fallback_uses_pinned_trivy_image(self) -> None:
        self.install_docker_fallback()
        result = self.run_script()
        self.assertEqual(result.returncode, 0, result.stderr)
        # The stub retargets the original tag as soon as it resolves the ID.
        self.assertEqual((self.tmpdir / "exported-id").read_text(), VALID_ID)
        self.assertTrue((self.out_dir / "image.json").is_file())
        self.assertEqual(self.digest_path.read_text(encoding="utf-8"), VALID_ID + "\n")
        self.assertIn("image-vuln-scan OK:", result.stdout)

    def test_oci_archive_reaches_scanner_with_immutable_index_identity(self) -> None:
        self.install_docker_fallback(archive_kind="oci-matching")
        result = self.run_script()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue((self.tmpdir / "scanner-invoked").exists())
        exported = (self.tmpdir / "exported-id").read_text()
        self.assertRegex(exported, r"^sha256:[0-9a-f]{64}$")
        self.assertNotEqual(exported, VALID_ID)

    def test_invalid_archive_rejects_stale_reports_before_any_scanner_invocation(self) -> None:
        for kind in ("mismatch", "malformed", "missing", "ambiguous", "oci-mismatch"):
            for local in (False, True):
                with self.subTest(archive=kind, local=local):
                    (self.tmpdir / "tag-resolved").unlink(missing_ok=True)
                    (self.bin_dir / "trivy").unlink(missing_ok=True)
                    self.install_docker_fallback(archive_kind=kind)
                    if local:
                        self.install_working_trivy()
                    for path in (self.out_dir / "image.json",):
                        path.parent.mkdir(parents=True, exist_ok=True)
                        path.write_text("stale report", encoding="utf-8")
                    result = self.run_script()
                    self.assertNotEqual(result.returncode, 0)
                    self.assertIn("image archive identity FAIL:", result.stderr)
                    self.assertNotIn(CONFIG_SECRET, result.stdout + result.stderr)
                    self.assertFalse((self.tmpdir / "scanner-invoked").exists())
                    for path in (self.out_dir / "image.json",):
                        self.assertFalse(path.exists())

    def test_interrupted_scanner_leaves_no_stale_reports(self) -> None:
        self.install_docker_fallback()
        self.install_trivy("#!/bin/sh\nexit 143\n")
        for path in (self.out_dir / "image.json",):
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text("stale report", encoding="utf-8")
        result = self.run_script()
        self.assertNotEqual(result.returncode, 0)
        for path in (self.out_dir / "image.json",):
            self.assertFalse(path.exists())

    def test_explicit_immutable_id_cannot_resolve_to_a_different_id(self) -> None:
        self.install_docker_fallback()
        self.env["LEWO_APP_IMAGE"] = "sha256:" + "c" * 64
        result = self.run_script()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("differs from the requested immutable id", result.stderr)
        self.assertFalse((self.tmpdir / "scanner-invoked").exists())

    def test_default_trivy_image_pin_is_present(self) -> None:
        text = SCRIPT.read_text(encoding="utf-8")
        self.assertIn(PINNED_TRIVY, text)

    def test_invalid_scanner_json_is_not_a_clean_pass(self) -> None:
        for path in (self.out_dir / "image.json",):
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text("stale report", encoding="utf-8")
        self.install_docker_fallback(payload="not-json\n")
        self.install_working_trivy(payload="not-json\n")
        result = self.run_script()
        self.assertEqual(result.returncode, 1)
        self.assertIn("image-vuln-scan FAIL:", result.stderr)
        self.assertNotIn("image-vuln-scan OK:", result.stdout)
        self.assertFalse((self.out_dir / "image.json").exists())
        self.assertEqual(self.digest_path.read_text(encoding="utf-8"), VALID_ID + "\n")

    def test_local_trivy_does_not_observe_host_secret_environment(self) -> None:
        self.install_docker_fallback()
        self.install_working_trivy()
        result = self.run_script()
        self.assertEqual(result.returncode, 0, result.stderr)
        probe = (self.tmpdir / "trivy-env-probe").read_text(encoding="utf-8")
        self.assertEqual(probe, "UNSET")
        self.assertNotIn(SECRET, result.stdout + result.stderr)

    def test_missing_results_is_not_a_clean_pass(self) -> None:
        self.install_docker_fallback(payload=MISSING_RESULTS_JSON)
        self.install_working_trivy(payload=MISSING_RESULTS_JSON)
        result = self.run_script()
        self.assertEqual(result.returncode, 1)
        self.assertIn("unusable", result.stderr)
        self.assertNotIn("image-vuln-scan OK:", result.stdout)
        self.assertFalse((self.out_dir / "image.json").exists())


if __name__ == "__main__":
    unittest.main()
