#!/usr/bin/env python3
"""Regression tests for deploy/scripts/record-image-digest.sh (T297)."""

from __future__ import annotations

import os
import stat
import subprocess
import tempfile
import unittest
from pathlib import Path

if __package__:
    from .image_archive_test_fixtures import inspect_and_save_stub
else:
    from image_archive_test_fixtures import inspect_and_save_stub

SCRIPT = Path(__file__).with_name("record-image-digest.sh")
VALID_ID = "sha256:" + ("ab" * 32)
NONROOT = "65532:65532"


def write_executable(path: Path, body: str) -> None:
    path.write_text(body, encoding="utf-8")
    path.chmod(path.stat().st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)


class RecordImageDigestTests(unittest.TestCase):
    def setUp(self) -> None:
        self.tmpdir = Path(tempfile.mkdtemp(prefix="lewo-record-image-digest-"))
        self.bin_dir = self.tmpdir / "bin"
        self.bin_dir.mkdir()
        self.repo = self.tmpdir / "repo"
        script_dir = self.repo / "deploy" / "scripts"
        script_dir.mkdir(parents=True)
        self.script = script_dir / "record-image-digest.sh"
        self.script.write_text(SCRIPT.read_text(encoding="utf-8"), encoding="utf-8")
        self.script.chmod(self.script.stat().st_mode | stat.S_IXUSR)
        self.output = self.repo / "artifacts" / "security" / "image-digest.txt"
        self.env = {
            "PATH": f"{self.bin_dir}{os.pathsep}{os.environ.get('PATH', '')}",
            "HOME": str(self.tmpdir),
        }

    def tearDown(self) -> None:
        subprocess.run(["rm", "-rf", str(self.tmpdir)], check=False)

    def install_docker(self, body: str) -> None:
        write_executable(self.bin_dir / "docker", body)

    def run_script(self) -> subprocess.CompletedProcess[str]:
        return subprocess.run(
            ["/bin/bash", str(self.script)],
            cwd=str(self.repo),
            env=self.env,
            text=True,
            capture_output=True,
            check=False,
        )

    def test_missing_docker_does_not_invent_a_digest(self) -> None:
        # Invoke bash by absolute path and give PATH no docker executable.
        self.env["PATH"] = str(self.bin_dir)
        result = self.run_script()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("record-image-digest FAIL:", result.stderr)
        self.assertFalse(self.output.exists())

    def test_missing_image_does_not_invent_a_digest(self) -> None:
        self.install_docker(
            "#!/bin/sh\n"
            "echo missing >&2\n"
            "exit 1\n"
        )
        result = self.run_script()
        self.assertEqual(result.returncode, 1)
        self.assertIn("record-image-digest FAIL:", result.stderr)
        self.assertIn("missing", result.stderr)
        self.assertFalse(self.output.exists())

    def test_tag_retargeting_does_not_change_the_user_inspection(self) -> None:
        self.install_docker(inspect_and_save_stub(self.tmpdir, image_id=VALID_ID) + "exit 1\n")
        result = self.run_script()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.output.read_text(encoding="utf-8"), VALID_ID + "\n")

    def test_failed_inspection_removes_previous_digest(self) -> None:
        self.output.parent.mkdir(parents=True)
        self.output.write_text(VALID_ID + "\n", encoding="utf-8")
        self.install_docker("#!/bin/sh\nexit 1\n")
        result = self.run_script()
        self.assertNotEqual(result.returncode, 0)
        self.assertFalse(self.output.exists())

    def test_rejects_non_digest_image_id(self) -> None:
        self.install_docker(
            "#!/bin/sh\n"
            "if [ \"$1\" = image ] && [ \"$2\" = inspect ]; then\n"
            "  case \"$3\" in\n"
            "    --format)\n"
            "      if echo \"$4\" | grep -q Config.User; then echo 65532:65532; else echo not-a-digest; fi\n"
            "      exit 0\n"
            "      ;;\n"
            "  esac\n"
            "fi\n"
            "exit 1\n"
        )
        result = self.run_script()
        self.assertEqual(result.returncode, 1)
        self.assertIn("not an immutable sha256 digest", result.stderr)
        self.assertFalse(self.output.exists())

    def test_rejects_truncated_digest(self) -> None:
        self.install_docker(
            "#!/bin/sh\n"
            "if [ \"$1\" = image ] && [ \"$2\" = inspect ]; then\n"
            "  case \"$3\" in\n"
            "    --format)\n"
            "      if echo \"$4\" | grep -q Config.User; then echo 65532:65532; else echo sha256:abcd; fi\n"
            "      exit 0\n"
            "      ;;\n"
            "  esac\n"
            "fi\n"
            "exit 1\n"
        )
        result = self.run_script()
        self.assertEqual(result.returncode, 1)
        self.assertIn("not an immutable sha256 digest", result.stderr)
        self.assertFalse(self.output.exists())

    def test_rejects_root_image(self) -> None:
        self.install_docker(
            "#!/bin/sh\n"
            f"VALID={VALID_ID}\n"
            "if [ \"$1\" = image ] && [ \"$2\" = inspect ]; then\n"
            "  case \"$3\" in\n"
            "    --format)\n"
            "      if echo \"$4\" | grep -q Config.User; then echo root; else echo \"$VALID\"; fi\n"
            "      exit 0\n"
            "      ;;\n"
            "  esac\n"
            "fi\n"
            "exit 1\n"
        )
        result = self.run_script()
        self.assertEqual(result.returncode, 1)
        self.assertIn("numeric non-root", result.stderr)
        self.assertFalse(self.output.exists())

    def test_records_immutable_digest_for_nonroot_image(self) -> None:
        self.install_docker(
            "#!/bin/sh\n"
            f"VALID={VALID_ID}\n"
            f"USER={NONROOT}\n"
            "if [ \"$1\" = image ] && [ \"$2\" = inspect ]; then\n"
            "  case \"$3\" in\n"
            "    --format)\n"
            "      if echo \"$4\" | grep -q Config.User; then echo \"$USER\"; else echo \"$VALID\"; fi\n"
            "      exit 0\n"
            "      ;;\n"
            "  esac\n"
            "fi\n"
            "exit 1\n"
        )
        result = self.run_script()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue(self.output.is_file())
        self.assertEqual(self.output.read_text(encoding="utf-8"), VALID_ID + "\n")
        self.assertIn("record-image-digest OK:", result.stdout)


if __name__ == "__main__":
    unittest.main()
