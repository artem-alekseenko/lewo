#!/usr/bin/env python3
"""Regression tests for local-smoke env preparation in smoke-local.sh (T297)."""

from __future__ import annotations

import os
import stat
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).with_name("smoke-local.sh")


class SmokeLocalEnvTests(unittest.TestCase):
    def setUp(self) -> None:
        self.tmpdir = Path(tempfile.mkdtemp(prefix="lewo-smoke-local-env-"))
        self.env = {
            "PATH": os.environ.get("PATH", ""),
            "HOME": str(self.tmpdir),
            "TMPDIR": str(self.tmpdir),
        }

    def tearDown(self) -> None:
        subprocess.run(["rm", "-rf", str(self.tmpdir)], check=False)

    def test_topology_only_does_not_require_runtime_secrets(self) -> None:
        result = subprocess.run(
            ["/bin/bash", str(SCRIPT), "--topology-only"],
            cwd=str(SCRIPT.parents[2]),
            env=self.env,
            text=True,
            capture_output=True,
            check=False,
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("smoke-local OK:", result.stdout)
        combined = result.stdout + result.stderr
        self.assertNotIn("lewoLocalSmokeMigrate1", combined)
        self.assertNotIn("lewoLocalSmokeIdentity1", combined)

    def test_prepare_local_runtime_env_exports_without_printing_secrets(self) -> None:
        result = subprocess.run(
            [
                "/bin/bash",
                "-c",
                "set -euo pipefail; "
                f"source '{SCRIPT}'; "
                "prepare_local_runtime_env; "
                'printf "keydir=%s\\n" "${LEWO_KEY_MATERIAL_DIR}"',
            ],
            cwd=str(SCRIPT.parents[2]),
            env=self.env,
            text=True,
            capture_output=True,
            check=False,
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        combined = result.stdout + result.stderr
        self.assertNotIn("lewoLocalSmokeMigrate1", combined)
        self.assertNotIn("lewoLocalSmokeIdentity1", combined)
        self.assertNotIn("lewoLocalSmokeProfile1", combined)
        self.assertNotIn("lewoLocalSmokeOnboarding1", combined)
        self.assertNotIn("lewoLocalSmokeCatalogue1", combined)
        self.assertNotIn("lewoLocalSmokeAccountPolicy1", combined)
        self.assertNotIn("lewoLocalSmokeAccountAdmin1", combined)
        key_line = [line for line in result.stdout.splitlines() if line.startswith("keydir=")]
        self.assertEqual(len(key_line), 1)
        key_dir = Path(key_line[0].split("=", 1)[1])
        self.assertTrue(key_dir.is_dir())
        mode = stat.S_IMODE(key_dir.stat().st_mode)
        self.assertEqual(mode, 0o755)
        for name in (
            "deleted-identity.hmac",
            "operation-digest.hmac",
            "event-digest.hmac",
            "timing-anchor.hmac",
        ):
            path = key_dir / name
            self.assertTrue(path.is_file(), name)
            self.assertEqual(path.stat().st_size, 32, name)
            self.assertEqual(stat.S_IMODE(path.stat().st_mode), 0o644, name)


if __name__ == "__main__":
    unittest.main()
