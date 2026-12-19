#!/usr/bin/env python3
"""Regression tests for the T297 root Compose build-only entry."""

from __future__ import annotations

import json
import os
import subprocess
import unittest
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]
COMPOSE_FILE = REPO_ROOT / "compose.yaml"
DEPLOY_COMPOSE = REPO_ROOT / "deploy" / "compose.yaml"
CONTAINERFILE = REPO_ROOT / "deploy" / "Containerfile"


class ComposeBuildAppTests(unittest.TestCase):
    def test_root_compose_is_build_only_and_does_not_include_runtime_topology(self) -> None:
        text = COMPOSE_FILE.read_text(encoding="utf-8")
        self.assertNotRegex(text, r"(?m)^include:")
        self.assertNotIn(":?LEWO_", text)
        self.assertNotIn("path: deploy/compose.yaml", text)
        self.assertIn("lewo-language-profile-onboarding:local", text)
        self.assertIn("deploy/Containerfile", text)
        self.assertTrue(DEPLOY_COMPOSE.is_file())

    def test_docker_compose_config_parses_without_runtime_secrets(self) -> None:
        env = {
            key: value
            for key, value in os.environ.items()
            if not key.startswith("LEWO_") and not key.startswith("VITE_")
        }
        result = subprocess.run(
            ["docker", "compose", "-f", str(COMPOSE_FILE), "config"],
            cwd=str(REPO_ROOT),
            env=env,
            text=True,
            capture_output=True,
            check=False,
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertNotIn("required variable", result.stderr)
        self.assertIn("lewo-language-profile-onboarding:local", result.stdout)
        self.assertIn("deploy/Containerfile", result.stdout)
        self.assertNotIn("LEWO_POSTGRES_PASSWORD", result.stdout)
        self.assertNotIn("LEWO_KEY_MATERIAL_DIR", result.stdout)

    def test_runtime_volumes_are_project_scoped(self) -> None:
        env = {
            key: value
            for key, value in os.environ.items()
            if not key.startswith("LEWO_") and not key.startswith("VITE_")
        }
        env.update({
            "COMPOSE_PROJECT_NAME": "lewo-volume-scope-test",
            "LEWO_KEY_MATERIAL_DIR": "/nonexistent",
            "LEWO_FIREBASE_PROJECT_ID": "x", "LEWO_TRUSTED_PROXY_PEER": "127.0.0.1",
            "VITE_FIREBASE_API_KEY": "x", "VITE_FIREBASE_AUTH_DOMAIN": "x",
            "VITE_FIREBASE_PROJECT_ID": "x", "VITE_FIREBASE_APP_ID": "x",
        })
        for name in ("POSTGRES", "IDENTITY_ACCESS", "LANGUAGE_PROFILE", "ONBOARDING",
                     "CATALOGUE_PUBLISH", "ACCOUNT_POLICY", "ACCOUNT_POLICY_ADMIN"):
            env[f"LEWO_{name}_PASSWORD"] = "x"
        result = subprocess.run(
            ["docker", "compose", "-f", str(DEPLOY_COMPOSE), "--profile", "recovery",
             "config", "--format", "json"],
            cwd=str(REPO_ROOT), env=env, text=True, capture_output=True, check=False,
        )
        self.assertEqual(result.returncode, 0, "docker compose config failed")
        config = json.loads(result.stdout)
        names = {key: value.get("name") for key, value in config["volumes"].items()}
        self.assertEqual(names, {
            "postgres-data": "lewo-volume-scope-test_postgres-data",
            "postgres-recovery-data": "lewo-volume-scope-test_postgres-recovery-data",
        })

    def test_production_image_excludes_nonproduction_k6_fixture(self) -> None:
        compose = DEPLOY_COMPOSE.read_text(encoding="utf-8")
        containerfile = CONTAINERFILE.read_text(encoding="utf-8")
        self.assertIn("target: production", compose)
        self.assertIn("target: k6-fixture-runtime", compose)
        self.assertIn("FROM runtime AS k6-fixture-runtime", containerfile)
        self.assertTrue(containerfile.rstrip().endswith("FROM runtime AS production"))

    def test_runtime_pool_default_matches_capacity_scenario(self) -> None:
        compose = DEPLOY_COMPOSE.read_text(encoding="utf-8")
        self.assertIn(
            "LEWO_DATABASE_MAX_CONNECTIONS: ${LEWO_DATABASE_MAX_CONNECTIONS:-25}",
            compose,
        )


if __name__ == "__main__":
    unittest.main()
