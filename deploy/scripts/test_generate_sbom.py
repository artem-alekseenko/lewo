#!/usr/bin/env python3
"""Regression tests for deploy/scripts/generate-sbom.sh (T299)."""

from __future__ import annotations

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

SCRIPT = Path(__file__).with_name("generate-sbom.sh")
PINNED_SYFT = (
    "anchore/syft:v1.57.2@"
    "sha256:e97e20b6e6d1699c60296b66ab337941724f9bd06ac279d893eda89601fc4b2a"
)
MIN_CDX = (
    '{"bomFormat":"CycloneDX","specVersion":"1.6","version":1,'
    '"components":[{"type":"library","name":"stub","version":"0.0.0"}]}\n'
)
SECRET = "lewo-test-bearer-token-do-not-leak"


def write_executable(path: Path, body: str) -> None:
    path.write_text(body, encoding="utf-8")
    path.chmod(path.stat().st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)


class GenerateSbomTests(unittest.TestCase):
    def setUp(self) -> None:
        self.tmpdir = Path(tempfile.mkdtemp(prefix="lewo-generate-sbom-"))
        self.bin_dir = self.tmpdir / "bin"
        self.bin_dir.mkdir()
        self.repo = self.tmpdir / "repo"
        script_dir = self.repo / "deploy" / "scripts"
        script_dir.mkdir(parents=True)
        self.script = script_dir / "generate-sbom.sh"
        self.script.write_text(SCRIPT.read_text(encoding="utf-8"), encoding="utf-8")
        self.script.chmod(self.script.stat().st_mode | stat.S_IXUSR)
        (script_dir / "verify-image-archive.py").write_bytes(
            SCRIPT.with_name("verify-image-archive.py").read_bytes()
        )
        (self.repo / "backend").mkdir()
        (self.repo / "web").mkdir()
        (self.repo / "backend" / "Cargo.lock").write_text("# cargo lock\n", encoding="utf-8")
        (self.repo / "web" / "package-lock.json").write_text("{}\n", encoding="utf-8")
        self.out_dir = self.repo / "artifacts" / "security" / "sbom"
        inherited_path = os.pathsep.join(
            part
            for part in os.environ.get("PATH", "").split(os.pathsep)
            if part and not (Path(part) / "syft").exists()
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

    def install_syft(self, body: str) -> None:
        write_executable(self.bin_dir / "syft", body)

    def install_inspect_only_docker(self, missing: bool = False) -> None:
        self.install_docker(inspect_and_save_stub(self.tmpdir, missing=missing)
                            + "exit 1\n")

    def install_docker_fallback(self, *, archive_kind: str = "matching") -> None:
        self.install_docker(
            inspect_and_save_stub(self.tmpdir, archive_kind=archive_kind)
            + "if [ \"${1:-}\" = run ]; then\n"
            f"  touch '{self.tmpdir / 'scanner-invoked'}'\n"
            "  host_out=\"\"\n"
            "  dest=\"\"\n"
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
            "        ;;\n"
            "      -o)\n"
            "        shift\n"
            "        dest=\"${1#cyclonedx-json=}\"\n"
            "        ;;\n"
            "    esac\n"
            "    shift || true\n"
            "  done\n"
            "  name=$(basename \"$dest\")\n"
            f"  printf '%s' '{MIN_CDX}' > \"${{host_out}}/${{name}}\"\n"
            "  exit 0\n"
            "fi\n"
            "echo unexpected docker args >&2\n"
            "exit 1\n"
        )

    def install_working_syft(self) -> None:
        self.install_syft(
            "#!/bin/sh\n"
            "set -eu\n"
            f"touch '{self.tmpdir / 'scanner-invoked'}'\n"
            "case \"$2\" in\n"
            "  docker-archive:*) [ -f \"${2#docker-archive:}\" ] ;;\n"
            "  docker:*) exit 1 ;;\n"
            "esac\n"
            "dest=\"\"\n"
            "while [ $# -gt 0 ]; do\n"
            "  case \"$1\" in\n"
            "    -o)\n"
            "      shift\n"
            "      dest=\"${1#cyclonedx-json=}\"\n"
            "      ;;\n"
            "  esac\n"
            "  shift || true\n"
            "done\n"
            "mkdir -p \"$(dirname \"$dest\")\"\n"
            f"printf '%s' '{MIN_CDX}' > \"$dest\"\n"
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

    def output_paths(self) -> tuple[Path, Path, Path]:
        return (
            self.out_dir / "application-image.cdx.json",
            self.out_dir / "backend-cargo.cdx.json",
            self.out_dir / "web-npm.cdx.json",
        )

    def test_script_does_not_mount_docker_sock_or_forward_host_secrets(self) -> None:
        text = SCRIPT.read_text(encoding="utf-8")
        self.assertNotIn("docker.sock", text)
        self.assertNotIn("--env-file", text)
        self.assertNotIn("LEWO_POSTGRES_PASSWORD", text)
        self.assertIn("--user", text)
        self.assertIn("@sha256:", text)
        self.assertIn("artifacts/security/sbom", text)

    def test_missing_docker_does_not_invent_sboms(self) -> None:
        self.env["PATH"] = str(self.bin_dir)
        result = self.run_script()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("generate-sbom FAIL:", result.stderr)
        self.assertIn("docker is required", result.stderr)
        for path in self.output_paths():
            self.assertFalse(path.exists())
        self.assertNotIn(SECRET, result.stdout + result.stderr)

    def test_missing_image_does_not_invent_sboms(self) -> None:
        self.install_inspect_only_docker(missing=True)
        self.install_working_syft()
        result = self.run_script()
        self.assertEqual(result.returncode, 1)
        self.assertIn("missing", result.stderr)
        for path in self.output_paths():
            self.assertFalse(path.exists())

    def test_missing_cargo_lock_fails_closed(self) -> None:
        (self.repo / "backend" / "Cargo.lock").unlink()
        self.install_inspect_only_docker()
        self.install_working_syft()
        result = self.run_script()
        self.assertEqual(result.returncode, 1)
        self.assertIn("Cargo.lock", result.stderr)
        for path in self.output_paths():
            self.assertFalse(path.exists())

    def test_missing_package_lock_fails_closed(self) -> None:
        (self.repo / "web" / "package-lock.json").unlink()
        self.install_inspect_only_docker()
        self.install_working_syft()
        result = self.run_script()
        self.assertEqual(result.returncode, 1)
        self.assertIn("package-lock.json", result.stderr)
        for path in self.output_paths():
            self.assertFalse(path.exists())

    def test_invalid_syft_json_is_not_published(self) -> None:
        for path in self.output_paths():
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text("stale report", encoding="utf-8")
        self.install_inspect_only_docker()
        self.install_syft(
            "#!/bin/sh\n"
            "set -eu\n"
            "dest=\"\"\n"
            "while [ $# -gt 0 ]; do\n"
            "  case \"$1\" in\n"
            "    -o) shift; dest=\"${1#cyclonedx-json=}\" ;;\n"
            "  esac\n"
            "  shift || true\n"
            "done\n"
            "printf 'not-json\\n' > \"$dest\"\n"
        )
        result = self.run_script()
        self.assertEqual(result.returncode, 1)
        self.assertIn("generate-sbom FAIL:", result.stderr)
        for path in self.output_paths():
            self.assertFalse(path.exists())

    def test_empty_components_are_not_published(self) -> None:
        self.install_inspect_only_docker()
        empty = (
            '{"bomFormat":"CycloneDX","specVersion":"1.6","version":1,'
            '"components":[]}\n'
        )
        self.install_syft(
            "#!/bin/sh\n"
            "set -eu\n"
            "dest=\"\"\n"
            "while [ $# -gt 0 ]; do\n"
            "  case \"$1\" in\n"
            "    -o) shift; dest=\"${1#cyclonedx-json=}\" ;;\n"
            "  esac\n"
            "  shift || true\n"
            "done\n"
            f"printf '%s' '{empty}' > \"$dest\"\n"
        )
        result = self.run_script()
        self.assertEqual(result.returncode, 1)
        self.assertIn("no components", result.stderr)
        for path in self.output_paths():
            self.assertFalse(path.exists())

    def test_local_syft_writes_image_and_dependency_sboms(self) -> None:
        self.install_inspect_only_docker()
        self.install_working_syft()
        result = self.run_script()
        self.assertEqual(result.returncode, 0, result.stderr)
        # The stub retargets the original tag as soon as it resolves the ID.
        self.assertEqual((self.tmpdir / "exported-id").read_text(), VALID_ID)
        for path in self.output_paths():
            self.assertTrue(path.is_file(), path)
            self.assertIn("CycloneDX", path.read_text(encoding="utf-8"))
            self.assertNotIn(SECRET, path.read_text(encoding="utf-8"))
        self.assertIn("generate-sbom OK:", result.stdout)
        combined = result.stdout + result.stderr
        self.assertNotIn(SECRET, combined)
        self.assertNotIn("Config.Env", combined)

    def test_docker_fallback_uses_pinned_syft_image(self) -> None:
        self.install_docker_fallback()
        result = self.run_script()
        self.assertEqual(result.returncode, 0, result.stderr)
        # The stub retargets the original tag as soon as it resolves the ID.
        self.assertEqual((self.tmpdir / "exported-id").read_text(), VALID_ID)
        for path in self.output_paths():
            self.assertTrue(path.is_file(), path)
            self.assertIn("CycloneDX", path.read_text(encoding="utf-8"))
        self.assertIn("generate-sbom OK:", result.stdout)

    def test_unpinned_syft_image_is_rejected(self) -> None:
        self.install_docker_fallback()
        self.env["LEWO_SYFT_IMAGE"] = "anchore/syft:latest"
        result = self.run_script()
        self.assertEqual(result.returncode, 1)
        self.assertIn("digest-pinned", result.stderr)
        for path in self.output_paths():
            self.assertFalse(path.exists())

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
                    (self.bin_dir / "syft").unlink(missing_ok=True)
                    self.install_docker_fallback(archive_kind=kind)
                    if local:
                        self.install_working_syft()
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
        self.install_syft("#!/bin/sh\nexit 143\n")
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

    def test_default_syft_image_pin_is_present(self) -> None:
        text = SCRIPT.read_text(encoding="utf-8")
        self.assertIn(PINNED_SYFT, text)


if __name__ == "__main__":
    unittest.main()
