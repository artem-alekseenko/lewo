#!/usr/bin/env python3
"""Regression tests for deploy/scripts/secret-scan.sh (T302)."""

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

SCRIPT = Path(__file__).with_name("secret-scan.sh")
HELPER = Path(__file__).with_name("secret_scan.py")
POLICY = Path(__file__).resolve().parents[1] / "SECURITY_SCAN_POLICY.md"
SPEC = importlib.util.spec_from_file_location("secret_scan", HELPER)
assert SPEC and SPEC.loader
SS = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(SS)

PINNED_TRIVY = (
    "aquasec/trivy:0.76.2@"
    "sha256:8f6bb947dbc528902e11f2f5be52f7b519f6a39d5d148f41166f2040499768fb"
)
SECRET = "lewo-test-bearer-token-do-not-leak"
CLEAN_JSON = '{"SchemaVersion":2,"Results":[]}\n'
MISSING_RESULTS_JSON = '{"SchemaVersion":2}\n'
FINDING_JSON = json.dumps(
    {
        "SchemaVersion": 2,
        "Results": [
            {
                "Target": "deploy/.env",
                "Class": "secret",
                "Secrets": [
                    {
                        "RuleID": "generic-api-key",
                        "Severity": "LOW",
                        "StartLine": 2,
                        "Match": SECRET,
                        "Code": {"Lines": [{"Content": SECRET, "Highlighted": SECRET}]},
                    }
                ],
            }
        ],
    }
)
ALLOWLISTED_JSON = json.dumps(
    {
        "SchemaVersion": 2,
        "Results": [
            {
                "Target": "backend/dependency-probes/fixtures/jwt/private_pkcs8.pem",
                "Class": "secret",
                "Secrets": [
                    {
                        "RuleID": "private-key",
                        "Severity": "CRITICAL",
                        "StartLine": 1,
                        "Match": SECRET,
                        "Code": {"Lines": [{"Content": SECRET}]},
                    }
                ],
            }
        ],
    }
)
NESTED_LOOKALIKE_JSON = json.dumps(
    {
        "SchemaVersion": 2,
        "Results": [
            {
                "Target": "untrusted/backend/dependency-probes/fixtures/jwt/private_pkcs8.pem",
                "Class": "secret",
                "Secrets": [
                    {
                        "RuleID": "private-key",
                        "Severity": "CRITICAL",
                        "StartLine": 1,
                        "Match": SECRET,
                    }
                ],
            }
        ],
    }
)


def write_executable(path: Path, body: str) -> None:
    path.write_text(body, encoding="utf-8")
    path.chmod(path.stat().st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)


class SecretScanHelperTests(unittest.TestCase):
    def setUp(self) -> None:
        self.tmpdir = Path(tempfile.mkdtemp(prefix="lewo-secret-scan-eval-"))

    def tearDown(self) -> None:
        subprocess.run(["rm", "-rf", str(self.tmpdir)], check=False)

    def test_policy_declares_fail_closed_secret_scanning(self) -> None:
        text = POLICY.read_text(encoding="utf-8")
        self.assertIn("FR-SEC-005", text)
        self.assertIn("ADR-0006", text)
        self.assertIn("fails closed", text.lower())
        self.assertIn("repository", text.lower())
        self.assertIn("image", text.lower())
        self.assertIn(PINNED_TRIVY, text)
        policy = SS.load_policy(POLICY)
        self.assertGreaterEqual(len(policy["skip_paths"]), 1)
        self.assertTrue(any("jwt" in item["path_prefix"] for item in policy["exceptions"]))

    def test_detected_secret_fails_and_is_redacted(self) -> None:
        repo_json = self.tmpdir / "repo.json"
        image_json = self.tmpdir / "image.json"
        redacted_repo = self.tmpdir / "out" / "repository.json"
        redacted_image = self.tmpdir / "out" / "image.json"
        repo_json.write_text(FINDING_JSON, encoding="utf-8")
        image_json.write_text(CLEAN_JSON, encoding="utf-8")
        code = SS.cmd_evaluate(POLICY, repo_json, image_json, redacted_repo, redacted_image)
        self.assertEqual(code, 1)
        published = redacted_repo.read_text(encoding="utf-8")
        self.assertNotIn(SECRET, published)
        self.assertNotIn("Match", published)
        self.assertNotIn("Env", published)
        self.assertIn("generic-api-key", published)

    def test_allowlisted_fixture_is_not_a_failure(self) -> None:
        repo_json = self.tmpdir / "repo.json"
        image_json = self.tmpdir / "image.json"
        redacted_repo = self.tmpdir / "out" / "repository.json"
        redacted_image = self.tmpdir / "out" / "image.json"
        repo_json.write_text(ALLOWLISTED_JSON, encoding="utf-8")
        image_json.write_text(CLEAN_JSON, encoding="utf-8")
        code = SS.cmd_evaluate(POLICY, repo_json, image_json, redacted_repo, redacted_image)
        self.assertEqual(code, 0)
        self.assertNotIn(SECRET, redacted_repo.read_text(encoding="utf-8"))

    def test_path_matches_requires_repository_relative_prefix(self) -> None:
        root = SS.repository_root_from_policy(POLICY)
        jwt = "backend/dependency-probes/fixtures/jwt/"
        allowed = "backend/dependency-probes/fixtures/jwt/private_pkcs8.pem"
        nested = "untrusted/backend/dependency-probes/fixtures/jwt/private_pkcs8.pem"
        self.assertTrue(SS.path_matches(allowed, jwt, repo_root=root))
        self.assertTrue(SS.path_matches(f"/in/repo/{allowed}", jwt, repo_root=root))
        self.assertTrue(SS.path_matches(str(root / allowed), jwt, repo_root=root))
        self.assertFalse(SS.path_matches(nested, jwt, repo_root=root))
        self.assertFalse(SS.path_matches(f"/in/repo/{nested}", jwt, repo_root=root))
        self.assertFalse(SS.path_matches(str(root / nested), jwt, repo_root=root))
        self.assertFalse(
            SS.path_matches(
                "backend/dependency-probes/fixtures/jwtextra/key.pem",
                jwt,
                repo_root=root,
            )
        )

    def test_nested_lookalike_path_is_not_allowlisted(self) -> None:
        repo_json = self.tmpdir / "repo.json"
        image_json = self.tmpdir / "image.json"
        redacted_repo = self.tmpdir / "out" / "repository.json"
        redacted_image = self.tmpdir / "out" / "image.json"
        repo_json.write_text(NESTED_LOOKALIKE_JSON, encoding="utf-8")
        image_json.write_text(CLEAN_JSON, encoding="utf-8")
        code = SS.cmd_evaluate(POLICY, repo_json, image_json, redacted_repo, redacted_image)
        self.assertEqual(code, 1)
        published = json.loads(redacted_repo.read_text(encoding="utf-8"))
        self.assertEqual(published["remaining_count"], 1)
        self.assertFalse(published["findings"][0]["allowlisted"])
        self.assertEqual(
            published["findings"][0]["path"],
            "untrusted/backend/dependency-probes/fixtures/jwt/private_pkcs8.pem",
        )
        self.assertNotIn(SECRET, redacted_repo.read_text(encoding="utf-8"))

    def test_image_google_api_key_is_allowlisted_private_key_is_not(self) -> None:
        repo_json = self.tmpdir / "repo.json"
        image_json = self.tmpdir / "image.json"
        redacted_repo = self.tmpdir / "out" / "repository.json"
        redacted_image = self.tmpdir / "out" / "image.json"
        repo_json.write_text(CLEAN_JSON, encoding="utf-8")
        image_json.write_text(
            json.dumps(
                {
                    "SchemaVersion": 2,
                    "Results": [
                        {
                            "Target": "var/lewo/web/dist/assets/index.js",
                            "Secrets": [
                                {
                                    "RuleID": "google-api-key",
                                    "StartLine": 4,
                                    "Match": SECRET,
                                }
                            ],
                        }
                    ],
                }
            ),
            encoding="utf-8",
        )
        self.assertEqual(
            SS.cmd_evaluate(POLICY, repo_json, image_json, redacted_repo, redacted_image),
            0,
        )
        image_json.write_text(
            json.dumps(
                {
                    "SchemaVersion": 2,
                    "Results": [
                        {
                            "Target": "usr/local/bin/api_runtime",
                            "Secrets": [
                                {
                                    "RuleID": "private-key",
                                    "StartLine": 1,
                                    "Match": SECRET,
                                }
                            ],
                        }
                    ],
                }
            ),
            encoding="utf-8",
        )
        self.assertEqual(
            SS.cmd_evaluate(POLICY, repo_json, image_json, redacted_repo, redacted_image),
            1,
        )
        self.assertNotIn(SECRET, redacted_image.read_text(encoding="utf-8"))

    def test_invalid_json_fails_closed(self) -> None:
        repo_json = self.tmpdir / "repo.json"
        image_json = self.tmpdir / "image.json"
        repo_json.write_text("not-json\n", encoding="utf-8")
        image_json.write_text(CLEAN_JSON, encoding="utf-8")
        with self.assertRaises(SS.SecretScanError):
            SS.cmd_evaluate(
                POLICY,
                repo_json,
                image_json,
                self.tmpdir / "out" / "repository.json",
                self.tmpdir / "out" / "image.json",
            )

    def _assert_missing_results_fails_without_clean_evidence(
        self, *, repo_payload: str, image_payload: str
    ) -> None:
        repo_json = self.tmpdir / "repo.json"
        image_json = self.tmpdir / "image.json"
        redacted_repo = self.tmpdir / "out" / "repository.json"
        redacted_image = self.tmpdir / "out" / "image.json"
        repo_json.write_text(repo_payload, encoding="utf-8")
        image_json.write_text(image_payload, encoding="utf-8")
        with self.assertRaises(SS.SecretScanError) as raised:
            SS.cmd_evaluate(POLICY, repo_json, image_json, redacted_repo, redacted_image)
        self.assertIn("unusable", str(raised.exception))
        self.assertFalse(redacted_repo.exists())
        self.assertFalse(redacted_image.exists())

    def test_missing_results_in_repository_report_fails_closed(self) -> None:
        self._assert_missing_results_fails_without_clean_evidence(
            repo_payload=MISSING_RESULTS_JSON, image_payload=CLEAN_JSON
        )

    def test_missing_results_in_image_report_fails_closed(self) -> None:
        self._assert_missing_results_fails_without_clean_evidence(
            repo_payload=CLEAN_JSON, image_payload=MISSING_RESULTS_JSON
        )


class SecretScanScriptTests(unittest.TestCase):
    def setUp(self) -> None:
        self.tmpdir = Path(tempfile.mkdtemp(prefix="lewo-secret-scan-"))
        self.bin_dir = self.tmpdir / "bin"
        self.bin_dir.mkdir()
        self.repo = self.tmpdir / "repo"
        script_dir = self.repo / "deploy" / "scripts"
        script_dir.mkdir(parents=True)
        self.script = script_dir / "secret-scan.sh"
        self.script.write_text(SCRIPT.read_text(encoding="utf-8"), encoding="utf-8")
        self.script.chmod(self.script.stat().st_mode | stat.S_IXUSR)
        (script_dir / "verify-image-archive.py").write_bytes(
            SCRIPT.with_name("verify-image-archive.py").read_bytes()
        )
        (script_dir / "secret_scan.py").write_text(
            HELPER.read_text(encoding="utf-8"), encoding="utf-8"
        )
        (self.repo / "deploy" / "SECURITY_SCAN_POLICY.md").write_text(
            POLICY.read_text(encoding="utf-8"), encoding="utf-8"
        )
        self.out_dir = self.repo / "artifacts" / "security" / "secret-scan"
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

    def install_inspect_only_docker(self, missing: bool = False) -> None:
        self.install_docker(inspect_and_save_stub(self.tmpdir, missing=missing)
                            + "exit 1\n")

    def install_working_trivy(
        self,
        filesystem_payload: str = CLEAN_JSON,
        image_payload: str = CLEAN_JSON,
    ) -> None:
        fs_file = self.tmpdir / "trivy-filesystem.json"
        image_file = self.tmpdir / "trivy-image.json"
        fs_file.write_text(filesystem_payload, encoding="utf-8")
        image_file.write_text(image_payload, encoding="utf-8")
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
            "mode=\"${1:-}\"\n"
            "while [ $# -gt 0 ]; do\n"
            "  case \"$1\" in\n"
            "    --output) shift; dest=\"$1\" ;;\n"
            "  esac\n"
            "  shift || true\n"
            "done\n"
            "mkdir -p \"$(dirname \"$dest\")\"\n"
            f"if [ \"$mode\" = filesystem ]; then\n"
            f"  cat '{fs_file}' > \"$dest\"\n"
            f"else\n"
            f"  cat '{image_file}' > \"$dest\"\n"
            f"fi\n"
        )

    def install_docker_fallback(
        self,
        filesystem_payload: str = CLEAN_JSON,
        image_payload: str = CLEAN_JSON,
        *,
        archive_kind: str = "matching",
    ) -> None:
        fs_file = self.tmpdir / "docker-trivy-filesystem.json"
        image_file = self.tmpdir / "docker-trivy-image.json"
        fs_file.write_text(filesystem_payload, encoding="utf-8")
        image_file.write_text(image_payload, encoding="utf-8")
        self.install_docker(
            inspect_and_save_stub(self.tmpdir, archive_kind=archive_kind)
            + "if [ \"${1:-}\" = run ]; then\n"
            f"  touch '{self.tmpdir / 'scanner-invoked'}'\n"
            "  host_out=\"\"\n"
            "  dest=\"\"\n"
            "  saw_sock=0\n"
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
            "    esac\n"
            "    shift || true\n"
            "  done\n"
            "  if [ \"$saw_sock\" = 1 ]; then\n"
            "    echo docker.sock mounted >&2\n"
            "    exit 1\n"
            "  fi\n"
            "  name=$(basename \"$dest\")\n"
            "  if [ \"$name\" = \"repository.json\" ]; then\n"
            f"    cat '{fs_file}' > \"${{host_out}}/${{name}}\"\n"
            f"  else\n"
            f"    cat '{image_file}' > \"${{host_out}}/${{name}}\"\n"
            f"  fi\n"
            "  exit 0\n"
            "fi\n"
            "echo unexpected docker args >&2\n"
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

    def output_paths(self) -> tuple[Path, Path]:
        return (
            self.out_dir / "repository.json",
            self.out_dir / "image.json",
        )

    def test_script_does_not_mount_docker_sock_or_forward_host_secrets(self) -> None:
        text = SCRIPT.read_text(encoding="utf-8")
        self.assertNotIn("docker.sock", text)
        self.assertNotIn("--env-file", text)
        self.assertNotIn("LEWO_POSTGRES_PASSWORD", text)
        self.assertIn("--user", text)
        self.assertIn("@sha256:", text)
        self.assertIn("SECURITY_SCAN_POLICY.md", text)
        self.assertIn("artifacts/security/secret-scan", text)
        self.assertIn("--scanners secret", text)
        self.assertIn("env -i", text)

    def test_missing_docker_does_not_invent_a_clean_scan(self) -> None:
        self.env["PATH"] = str(self.bin_dir)
        result = self.run_script()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("secret-scan FAIL:", result.stderr)
        self.assertIn("docker is required", result.stderr)
        for path in self.output_paths():
            self.assertFalse(path.exists())
        self.assertNotIn(SECRET, result.stdout + result.stderr)

    def test_missing_image_fails_closed(self) -> None:
        self.install_inspect_only_docker(missing=True)
        self.install_working_trivy()
        result = self.run_script()
        self.assertEqual(result.returncode, 1)
        self.assertIn("missing", result.stderr)
        for path in self.output_paths():
            self.assertFalse(path.exists())

    def test_missing_policy_fails_closed(self) -> None:
        (self.repo / "deploy" / "SECURITY_SCAN_POLICY.md").unlink()
        self.install_inspect_only_docker()
        self.install_working_trivy()
        result = self.run_script()
        self.assertEqual(result.returncode, 1)
        self.assertIn("policy", result.stderr)
        for path in self.output_paths():
            self.assertFalse(path.exists())

    def test_unpinned_trivy_image_is_rejected(self) -> None:
        self.install_docker_fallback()
        self.env["LEWO_TRIVY_IMAGE"] = "aquasec/trivy:latest"
        result = self.run_script()
        self.assertEqual(result.returncode, 1)
        self.assertIn("digest-pinned", result.stderr)
        for path in self.output_paths():
            self.assertFalse(path.exists())

    def test_local_trivy_clean_scan_writes_redacted_evidence(self) -> None:
        self.install_docker_fallback()
        self.install_working_trivy()
        result = self.run_script()
        self.assertEqual(result.returncode, 0, result.stderr)
        # The stub retargets the original tag as soon as it resolves the ID.
        self.assertEqual((self.tmpdir / "exported-id").read_text(), VALID_ID)
        for path in self.output_paths():
            self.assertTrue(path.is_file(), path)
            published = path.read_text(encoding="utf-8")
            self.assertNotIn(SECRET, published)
            data = json.loads(published)
            self.assertEqual(data.get("schema_version"), 1)
            self.assertNotIn("Env", published)
            self.assertNotIn("Packages", published)
            self.assertNotIn("Match", published)
        self.assertIn("secret-scan OK:", result.stdout)
        combined = result.stdout + result.stderr
        self.assertNotIn(SECRET, combined)
        self.assertNotIn("Config.Env", combined)
        self.assertNotIn("should-not-print", combined)

    def test_detected_secret_fails_even_when_severity_is_low(self) -> None:
        self.install_docker_fallback()
        self.install_working_trivy(filesystem_payload=FINDING_JSON)
        result = self.run_script()
        self.assertEqual(result.returncode, 1)
        self.assertIn("secret-scan FAIL:", result.stderr)
        self.assertIn("generic-api-key", result.stderr)
        self.assertNotIn(SECRET, result.stdout + result.stderr)
        for path in self.output_paths():
            self.assertTrue(path.is_file(), path)
            published = path.read_text(encoding="utf-8")
            self.assertNotIn(SECRET, published)
            self.assertNotIn("Match", published)
            self.assertNotIn("Env", published)

    def test_allowlisted_finding_passes(self) -> None:
        self.install_docker_fallback()
        self.install_working_trivy(filesystem_payload=ALLOWLISTED_JSON)
        result = self.run_script()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("secret-scan OK:", result.stdout)
        self.assertNotIn(SECRET, result.stdout + result.stderr)

    def test_nested_lookalike_path_fails_the_scan(self) -> None:
        self.install_docker_fallback()
        self.install_working_trivy(filesystem_payload=NESTED_LOOKALIKE_JSON)
        result = self.run_script()
        self.assertEqual(result.returncode, 1)
        self.assertIn("secret-scan FAIL:", result.stderr)
        self.assertIn("private-key", result.stderr)
        self.assertIn(
            "untrusted/backend/dependency-probes/fixtures/jwt/private_pkcs8.pem",
            result.stderr,
        )
        self.assertNotIn(SECRET, result.stdout + result.stderr)
        repo_out, _image_out = self.output_paths()
        published = json.loads(repo_out.read_text(encoding="utf-8"))
        self.assertEqual(published["remaining_count"], 1)
        self.assertFalse(published["findings"][0]["allowlisted"])

    def test_docker_fallback_uses_pinned_trivy_image(self) -> None:
        self.install_docker_fallback()
        result = self.run_script()
        self.assertEqual(result.returncode, 0, result.stderr)
        # The stub retargets the original tag as soon as it resolves the ID.
        self.assertEqual((self.tmpdir / "exported-id").read_text(), VALID_ID)
        for path in self.output_paths():
            self.assertTrue(path.is_file(), path)
        self.assertIn("secret-scan OK:", result.stdout)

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
                    for path in self.output_paths():
                        path.parent.mkdir(parents=True, exist_ok=True)
                        path.write_text("stale report", encoding="utf-8")
                    result = self.run_script()
                    self.assertNotEqual(result.returncode, 0)
                    self.assertIn("image archive identity FAIL:", result.stderr)
                    self.assertNotIn(CONFIG_SECRET, result.stdout + result.stderr)
                    self.assertFalse((self.tmpdir / "scanner-invoked").exists())
                    for path in self.output_paths():
                        self.assertFalse(path.exists())

    def test_interrupted_scanner_leaves_no_stale_reports(self) -> None:
        self.install_docker_fallback()
        self.install_trivy("#!/bin/sh\nexit 143\n")
        for path in self.output_paths():
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text("stale report", encoding="utf-8")
        result = self.run_script()
        self.assertNotEqual(result.returncode, 0)
        for path in self.output_paths():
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
        for path in self.output_paths():
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text("stale report", encoding="utf-8")
        self.install_docker_fallback()
        self.install_working_trivy(filesystem_payload="not-json\n")
        result = self.run_script()
        self.assertEqual(result.returncode, 1)
        self.assertIn("secret-scan FAIL:", result.stderr)
        self.assertNotIn(SECRET, result.stdout + result.stderr)
        for path in self.output_paths():
            self.assertFalse(path.exists(), path)

    def test_local_trivy_does_not_observe_host_secret_environment(self) -> None:
        self.install_docker_fallback()
        self.install_working_trivy()
        result = self.run_script()
        self.assertEqual(result.returncode, 0, result.stderr)
        probe = (self.tmpdir / "trivy-env-probe").read_text(encoding="utf-8")
        self.assertEqual(probe, "UNSET")
        self.assertNotIn(SECRET, result.stdout + result.stderr)

    def _assert_script_rejects_unusable_report(self, **payloads: str) -> None:
        self.install_docker_fallback()
        self.install_working_trivy(**payloads)
        result = self.run_script()
        self.assertEqual(result.returncode, 1)
        self.assertIn("secret-scan FAIL:", result.stderr)
        self.assertIn("unusable", result.stderr)
        self.assertNotIn("secret-scan OK:", result.stdout)
        self.assertNotIn(SECRET, result.stdout + result.stderr)
        for path in self.output_paths():
            self.assertFalse(path.exists(), path)

    def test_missing_results_in_repository_report_is_not_a_clean_pass(self) -> None:
        self._assert_script_rejects_unusable_report(
            filesystem_payload=MISSING_RESULTS_JSON
        )

    def test_missing_results_in_image_report_is_not_a_clean_pass(self) -> None:
        self._assert_script_rejects_unusable_report(image_payload=MISSING_RESULTS_JSON)


if __name__ == "__main__":
    unittest.main()
