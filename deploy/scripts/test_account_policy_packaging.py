#!/usr/bin/env python3
"""Packaging checks for the account-policy admin binary and runtime DB role."""

from __future__ import annotations

import re
import unittest
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]
COMPOSE_FILE = REPO_ROOT / "deploy" / "compose.yaml"
CONTAINERFILE = REPO_ROOT / "deploy" / "Containerfile"
GRANT_SCRIPT = REPO_ROOT / "deploy" / "postgres" / "grant-local-logins.sh"

FIREBASE_BUILD_ARGS = (
    "VITE_FIREBASE_API_KEY",
    "VITE_FIREBASE_AUTH_DOMAIN",
    "VITE_FIREBASE_PROJECT_ID",
    "VITE_FIREBASE_APP_ID",
)


def service_block(text: str, service: str) -> str:
    lines = text.splitlines()
    collected: list[str] = []
    in_services = False
    in_service = False
    for line in lines:
        if line == "services:":
            in_services = True
            continue
        if in_services and line and not line.startswith(" "):
            in_services = False
        if not in_services:
            continue
        if re.match(r"^  [A-Za-z0-9_-]+:", line):
            name = line.strip().removesuffix(":")
            in_service = name == service
        if in_service:
            collected.append(line)
    if not collected:
        raise AssertionError(f"compose service {service!r} not found")
    return "\n".join(collected)


class AccountPolicyPackagingTests(unittest.TestCase):
    def setUp(self) -> None:
        self.containerfile = CONTAINERFILE.read_text(encoding="utf-8")
        self.compose = COMPOSE_FILE.read_text(encoding="utf-8")
        self.grant = GRANT_SCRIPT.read_text(encoding="utf-8")

    def test_dependency_layer_builds_with_the_production_cargo_flags(self) -> None:
        _, deps_and_rust = self.containerfile.split("FROM rust-chef AS rust-deps\n", 1)
        deps, rest = deps_and_rust.split("FROM rust-deps AS rust\n", 1)
        production_build, _ = rest.split("FROM rust AS rust-k6-fixture\n", 1)
        self.assertEqual(
            re.findall(r"(?m)^COPY .+$", deps),
            ["COPY --from=rust-planner /tmp/lewo-recipe.json /tmp/lewo-recipe.json"],
        )
        cook_flags = deps.split("RUN cargo chef cook --recipe-path /tmp/lewo-recipe.json ", 1)[1]
        build_flags = production_build.split("RUN cargo build ", 1)[1].split("&&", 1)[0]
        self.assertEqual(cook_flags.replace("\\\n", "").split(), build_flags.replace("\\\n", "").split())

    def test_production_image_builds_only_working_binaries_without_k6_feature(self) -> None:
        _, rust_and_runtime = self.containerfile.split("FROM rust-deps AS rust\n", 1)
        production_build, rest = rust_and_runtime.split("FROM rust AS rust-k6-fixture\n", 1)
        fixture_build, rest = rest.split("FROM ${RUNTIME_IMAGE} AS runtime\n", 1)
        runtime, rest = rest.split("FROM runtime AS k6-fixture-runtime\n", 1)
        fixture_runtime, _ = rest.split("FROM runtime AS production", 1)

        self.assertIn("RUN cargo build --locked --release -p api_runtime", production_build)
        self.assertEqual(
            re.findall(r"--bin (\w+)", production_build),
            [
                "api_runtime",
                "migrate",
                "import_catalogue",
                "account_policy_admin",
                "knowledge_import",
            ],
        )
        self.assertNotIn("--features", production_build)
        self.assertNotIn("provision_k6_identities", production_build)
        self.assertIn(
            "RUN cargo build --locked --release -p api_runtime --features k6-fixture",
            fixture_build,
        )
        self.assertEqual(re.findall(r"--bin (\w+)", fixture_build), ["provision_k6_identities"])

        self.assertIn(
            "COPY --from=rust /src/backend/target/release/account_policy_admin /app/account_policy_admin",
            runtime,
        )
        self.assertNotIn("--from=rust-k6-fixture", runtime)
        self.assertNotIn("provision_k6_identities", runtime)
        self.assertIn('ENTRYPOINT ["/usr/local/bin/api_runtime"]', runtime)
        self.assertIn(
            "COPY --from=rust-k6-fixture /src/backend/target/release/provision_k6_identities /app/provision_k6_identities",
            fixture_runtime,
        )
        fixture = service_block(self.compose, "policy-fixture")
        self.assertIn("target: k6-fixture-runtime", fixture)
        self.assertIn('entrypoint: ["/app/provision_k6_identities"]', fixture)

        self.assertTrue(self.containerfile.rstrip().endswith("FROM runtime AS production"))
        self.assertRegex(self.containerfile, r"(?m)^USER 65532:65532$")
        self.assertNotRegex(self.containerfile, r"(?m)^USER (0|root)\b")
        self.assertNotIn("ARG LEWO_DATABASE_", self.containerfile)
        self.assertNotRegex(self.containerfile, r"(?i)service-account")

    def test_firebase_build_binding_stays_limited_to_the_four_public_fields(self) -> None:
        args = re.findall(r"(?m)^ARG (VITE_FIREBASE_[A-Z0-9_]+)$", self.containerfile)
        self.assertEqual(args, list(FIREBASE_BUILD_ARGS))
        self.assertNotIn("VITE_FIREBASE_MEASUREMENT_ID", self.containerfile)
        self.assertNotIn("VITE_FIREBASE_STORAGE_BUCKET", self.containerfile)
        self.assertNotIn("VITE_FIREBASE_MESSAGING_SENDER_ID", self.containerfile)

    def test_http_and_fixture_receive_runtime_login_only(self) -> None:
        for service in ("app", "policy-fixture"):
            block = service_block(self.compose, service)
            self.assertIn(
                "LEWO_DATABASE_ACCOUNT_POLICY_URL: postgres://lewo_account_policy_runtime_login:",
                block,
                service,
            )
            self.assertNotIn("LEWO_DATABASE_ACCOUNT_POLICY_ADMIN_URL:", block, service)
            self.assertNotIn("lewo_account_policy_admin_login", block, service)
            self.assertNotIn("LEWO_ACCOUNT_POLICY_ADMIN_PASSWORD", block, service)
            self.assertNotIn("LEWO_ACCOUNT_POLICY_OPERATOR_ID", block, service)
            self.assertNotIn("account-policy-admin", block, service)

    def test_admin_profile_is_separate_and_not_on_the_app_startup_path(self) -> None:
        block = service_block(self.compose, "account-policy-admin")
        self.assertIn('profiles: ["admin"]', block)
        self.assertIn('entrypoint: ["/app/account_policy_admin"]', block)
        self.assertIn('user: "65532:65532"', block)
        self.assertIn(
            "LEWO_DATABASE_ACCOUNT_POLICY_ADMIN_URL: postgres://lewo_account_policy_admin_login:",
            block,
        )
        self.assertNotIn("LEWO_DATABASE_ACCOUNT_POLICY_URL:", block)
        self.assertNotIn("lewo_account_policy_runtime_login", block)
        self.assertIn("LEWO_ACCOUNT_POLICY_OPERATOR_ID: ${LEWO_ACCOUNT_POLICY_OPERATOR_ID:-}", block)
        self.assertIn("LEWO_KEY_OPERATION_DIGEST_HMAC_PATH: /run/lewo/keys/operation-digest.hmac", block)
        app = service_block(self.compose, "app")
        self.assertNotIn("account-policy-admin:", app)

    def test_knowledge_import_is_operator_only_and_vocabulary_is_off_by_default(self) -> None:
        self.assertIn(
            "COPY --from=rust /src/backend/target/release/knowledge_import /app/knowledge_import",
            self.containerfile,
        )
        block = service_block(self.compose, "knowledge-import")
        self.assertIn('profiles: ["admin"]', block)
        self.assertIn('entrypoint: ["/app/knowledge_import"]', block)
        self.assertEqual(
            re.findall(r"(?m)^      (LEWO_\w+):", block),
            ["LEWO_DATABASE_KNOWLEDGE_IMPORT_URL"],
        )
        app = service_block(self.compose, "app")
        self.assertIn("LEWO_VOCABULARY_ENABLED: ${LEWO_VOCABULARY_ENABLED:-false}", app)
        self.assertNotIn("LEWO_DATABASE_KNOWLEDGE_IMPORT_URL", app)

    def test_web_stage_copies_every_contract_tree_the_web_source_imports(self) -> None:
        imported = {
            tree
            for path in (REPO_ROOT / "web" / "src").rglob("*")
            if path.suffix in {".ts", ".vue"}
            for tree in re.findall(
                r"(?:\.\./)+(specs/[^/\"']+/contracts)/", path.read_text(encoding="utf-8")
            )
        }
        self.assertTrue(imported)
        web_stage = self.containerfile.split("AS web\n", 1)[1].split("RUN set -eu", 1)[0]
        for tree in sorted(imported):
            self.assertIn(f"COPY {tree} /src/{tree}\n", web_stage)

    def test_local_logins_keep_runtime_and_admin_membership_separate(self) -> None:
        self.assertIn(
            "CREATE ROLE lewo_account_policy_runtime_login LOGIN PASSWORD %L IN ROLE lewo_account_policy_runtime",
            self.grant,
        )
        self.assertIn(
            "CREATE ROLE lewo_account_policy_admin_login LOGIN PASSWORD %L IN ROLE lewo_account_policy_admin",
            self.grant,
        )
        self.assertIn(
            "GRANT lewo_account_policy_runtime TO lewo_account_policy_runtime_login;",
            self.grant,
        )
        self.assertIn(
            "GRANT lewo_account_policy_admin TO lewo_account_policy_admin_login;",
            self.grant,
        )
        self.assertNotIn(
            "GRANT lewo_account_policy_admin TO lewo_account_policy_runtime_login",
            self.grant,
        )
        self.assertNotIn(
            "GRANT lewo_account_policy_runtime TO lewo_account_policy_admin_login",
            self.grant,
        )
        self.assertNotIn("lewo_account_policy_migration_login", self.grant)
        self.assertNotRegex(self.grant, r"(?m)^\s*echo ")
        self.assertIn("GRANT CONNECT ON DATABASE %I TO lewo_account_policy_runtime_login", self.grant)
        self.assertIn("GRANT CONNECT ON DATABASE %I TO lewo_account_policy_admin_login", self.grant)
        login_roles = service_block(self.compose, "login-roles")
        self.assertIn("LEWO_ACCOUNT_POLICY_PASSWORD:", login_roles)
        self.assertIn("LEWO_ACCOUNT_POLICY_ADMIN_PASSWORD:", login_roles)

    def test_local_runners_can_interpolate_the_new_role_passwords(self) -> None:
        smoke = (REPO_ROOT / "deploy" / "scripts" / "smoke-local.sh").read_text(encoding="utf-8")
        hook = (REPO_ROOT / "deploy" / "k6-fixture" / "k6-identity-fixture.mjs").read_text(encoding="utf-8")
        recover = (REPO_ROOT / "deploy" / "k6-fixture" / "recover-local-runtime-config.mjs").read_text(
            encoding="utf-8"
        )
        self.assertIn("LEWO_ACCOUNT_POLICY_PASSWORD:-lewoLocalSmokeAccountPolicy1", smoke)
        self.assertIn("LEWO_ACCOUNT_POLICY_ADMIN_PASSWORD:-lewoLocalSmokeAccountAdmin1", smoke)
        self.assertIn('"LEWO_ACCOUNT_POLICY_PASSWORD"', hook)
        self.assertIn('"LEWO_ACCOUNT_POLICY_ADMIN_PASSWORD"', hook)
        self.assertNotIn("LEWO_DATABASE_ACCOUNT_POLICY_ADMIN_URL", hook)
        self.assertNotIn("LEWO_ACCOUNT_POLICY_OPERATOR_ID", hook)
        self.assertIn('requireValue(roleEnvironment, "LEWO_ACCOUNT_POLICY_PASSWORD")', recover)
        self.assertIn('requireValue(roleEnvironment, "LEWO_ACCOUNT_POLICY_ADMIN_PASSWORD")', recover)


if __name__ == "__main__":
    unittest.main()
