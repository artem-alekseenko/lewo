#!/usr/bin/env python3
"""Offline fixtures for the CI production promotion and dispatch steps."""

import json
import os
from pathlib import Path
import re
import subprocess
import sys
from tempfile import TemporaryDirectory
from textwrap import dedent
import unittest

from test_ci_quickstart_filter_wiring import CI_WORKFLOW, REPO_ROOT, job_block


REVISION = "a" * 40
OTHER_REVISION = "b" * 40
MANIFEST_FIXTURE = Path(__file__).with_name("fixtures") / "candidate-manifest-v2"
RECOVERY_INPUTS = {"inputs.revision": REVISION, "inputs.source_run": "42", "inputs.source_attempt": "3"}


def shell_step(job, name):
    step = job.split(f"- name: {name}\n", 1)[1].split("\n      - ", 1)[0]
    return dedent(step.split("run: |\n", 1)[1])


def guard_allows(job, context):
    guard = re.search(r"(?m)^    if: >-\n((?:      .+\n)+)", job)[1]
    operators = {"&&": "and", "||": "or", "!": "not", "!=": "!=", "==": "==", "(": "(", ")": ")"}
    context = context | {"cancelled()": False}
    # Translate only the operators, literals and context keys used by these guards.
    tokens = []
    for token in re.findall(r"cancelled\(\)|'[^']*'|&&|\|\||!=|==|[\w.-]+|\S", guard):
        if token in operators:
            tokens.append(operators[token])
        else:
            value = token[1:-1] if token.startswith("'") and token.endswith("'") else context[token]
            tokens.append(repr(value.casefold() if isinstance(value, str) else value))
    return bool(eval(" ".join(tokens), {"__builtins__": {}}))


class CiEventWiringTests(unittest.TestCase):
    def test_ci_event_filters_keep_test_pushes_in_the_test_workflow(self):
        ci = CI_WORKFLOW.read_text()
        self.assertRegex(
            ci,
            r"(?m)^on:\n  push:\n    branches-ignore: \[test\]\n    tags: .*\n  pull_request:\n  workflow_dispatch:",
        )
        triggers = ci.split("\non:\n", 1)[1].split("\npermissions:", 1)[0]
        self.assertEqual(re.findall(r"(?m)^        required: (.*)$", triggers), ["false"] * 3)
        test_deploy = CI_WORKFLOW.with_name("deploy-test.yml").read_text()
        self.assertIn("\non:\n  push:\n    branches: [test]\n\n", test_deploy)
        self.assertIn("VITE_FIREBASE_PROJECT_ID: lewo-test", job_block(test_deploy, "build"))

    def test_jobs_for_manual_pr_and_push_events(self):
        ci = CI_WORKFLOW.read_text()
        jobs = (
            "verify", "quickstart-filters", "commitlint", "advisories",
            "check-image", "prebuilt-candidate", "production-image",
        )
        full = {"verify", "quickstart-filters"}
        pr = {"commitlint", "advisories", "check-image"}
        legacy_main = full | {"commitlint", "advisories", "production-image"}
        cases = (
            ("workflow_dispatch", "refs/heads/main", "v2", {}, full),
            ("workflow_dispatch", "refs/heads/topic", "v2", {}, full),
            ("workflow_dispatch", "refs/heads/main", "v2", RECOVERY_INPUTS, {"prebuilt-candidate"}),
            ("workflow_dispatch", "refs/heads/main", "v2", {"inputs.source_attempt": "3"}, {"prebuilt-candidate"}),
            ("pull_request", "refs/pull/42/merge", "v2", {}, pr),
            ("push", "refs/heads/topic", "v2", {}, {"advisories", "check-image"}),
            ("push", "refs/heads/main", "v2", {}, {"commitlint", "prebuilt-candidate"}),
            ("push", "refs/heads/main", "", {}, legacy_main),
            ("push", "refs/heads/main", "v1", {}, legacy_main),
            ("pull_request", "refs/pull/42/merge", "v1", {}, full | pr),
        )
        for event, ref, protocol, inputs, expected in cases:
            with self.subTest(event=event, ref=ref, protocol=protocol, inputs=inputs):
                context = {
                    "github.event_name": event, "github.ref": ref, "github.ref_name": ref.split("/", 2)[-1],
                    "github.repository": "artem-alekseenko/lewo", "github.event.repository.default_branch": "main",
                    "github.event.deleted": False, "github.event.before": REVISION if event == "push" else "",
                    "vars.LEWO_PRODUCTION_RELEASE_PROTOCOL": protocol,
                    **dict.fromkeys(RECOVERY_INPUTS, ""), **inputs,
                    **{f"needs.{job}.result": "success" if job in expected else "skipped" for job in jobs},
                }
                self.assertEqual({job for job in jobs if guard_allows(job_block(ci, job), context)}, expected)
                has_candidate = "prebuilt-candidate" in expected and (event == "push" or inputs == RECOVERY_INPUTS)
                context["needs.prebuilt-candidate.outputs.source_run"] = "42" if has_candidate else ""
                self.assertEqual(
                    guard_allows(job_block(ci, "deploy-production"), context),
                    has_candidate or "production-image" in expected,
                )


class ProductionPromotionTests(unittest.TestCase):
    def setUp(self):
        self.workflow = CI_WORKFLOW.read_text()
        self.candidate = job_block(self.workflow, "prebuilt-candidate")
        self.deployment = job_block(self.workflow, "deploy-production")
        root = TemporaryDirectory()
        self.addCleanup(root.cleanup)
        self.root = Path(root.name)
        self.output = self.root / "output"
        self.summary = self.root / "summary"
        self.payload = self.root / "payload"
        self.verifier_args = self.root / "verifier-args"
        self.env = {
            "PATH": f"{self.root}:{os.environ['PATH']}", "REAL_PYTHON": sys.executable,
            "GITHUB_SHA": REVISION, "FIXTURE_MAIN_TIP": REVISION,
            "GITHUB_REPOSITORY": "artem-alekseenko/lewo", "GITHUB_EVENT_NAME": "push",
            "GITHUB_ACTOR": "fixture-actor", "GITHUB_RUN_ID": "99", "V2_ENABLED": "true",
            "GITHUB_OUTPUT": str(self.output), "GITHUB_STEP_SUMMARY": str(self.summary),
            "FIXTURE_PAYLOAD": str(self.payload), "FIXTURE_VERIFIER_ARGS": str(self.verifier_args),
            "GH_TOKEN": "fixture-dispatch", "LEWO_TOKEN": "fixture-lewo",
            "CONFIRMED_PRODUCTION": "", "REPLAY_RUN": "42", "REPLAY_ATTEMPT": "3",
            "REPLAY_REVISION": REVISION, "SOURCE_RUN": "42", "SOURCE_ATTEMPT": "3",
        }
        inputs = json.loads((MANIFEST_FIXTURE / "public-inputs.json").read_text())
        self.fingerprint = json.loads((MANIFEST_FIXTURE / "manifest.json").read_text())["public_input_sha256"]
        self.env.update({
            **inputs["build_args"], "LEWO_PROD_BUILDX_VERSION": inputs["buildx_version"],
            "LEWO_PROD_BUILDKIT_VERSION": inputs["buildkit_version"],
        })
        self.stub("gh", """
            case "$*" in
              'api repos/artem-alekseenko/lewo/git/ref/heads/main --jq .object.sha')
                printf '%s\\n' "$FIXTURE_MAIN_TIP" ;;
              'api --method POST -H X-GitHub-Api-Version: 2026-03-10 repos/artem-alekseenko/config-cherryserver/actions/workflows/lewo-production-release.yml/dispatches --input -')
                [[ "$GH_TOKEN" == fixture-dispatch ]] || exit 97
                cat > "$FIXTURE_PAYLOAD"
                printf '%s\\n' '{"workflow_run_id":123}' ;;
              'api repos/artem-alekseenko/config-cherryserver/actions/runs/123 --jq '*)
                printf '%s\\n' success ;;
              *) exit 97 ;;
            esac
        """)
        self.stub("docker", """
            [[ "$*" == 'login ghcr.io --username fixture-actor --password-stdin' ]] || exit 98
            [[ "$(cat)" == "$GH_TOKEN" ]]
        """)
        self.stub("python3", """
            if [[ "$1" == deploy/scripts/verify_production_candidate.py ]]; then
              printf '%s\\n' "$@" > "$FIXTURE_VERIFIER_ARGS"
              [[ "${FIXTURE_MISSING_CANDIDATE:-}" != 1 ]] || exit 1
              printf '%s\\n' '{"run_id":42,"run_attempt":3}'
            else
              exec "$REAL_PYTHON" "$@"
            fi
        """)

    def stub(self, tool, body):
        path = self.root / tool
        path.write_text("#!/bin/bash\n" + dedent(body))
        path.chmod(0o700)

    def run_step(self, job, name, **env):
        return subprocess.run(
            ["bash", "--noprofile", "--norc", "-e", "-o", "pipefail", "-c", shell_step(job, name)],
            env=self.env | env, cwd=REPO_ROOT, text=True, capture_output=True, timeout=15,
        )

    def assert_passed(self, result):
        self.assertEqual(result.returncode, 0, result.stderr or result.stdout)

    def test_promotion_has_no_build_or_write_permissions(self):
        self.assertIn("vars.LEWO_PRODUCTION_RELEASE_PROTOCOL == 'v2'", self.candidate)
        self.assertIn("needs.prebuilt-candidate.result == 'success'", self.deployment)
        self.assertIn("needs.prebuilt-candidate.outputs.source_run != ''", self.deployment)
        self.assertIn("packages: read", self.candidate)
        for forbidden in ("packages: write", "docker buildx", "docker compose build", "docker push", "cargo test", "private-key:"):
            self.assertNotIn(forbidden, self.candidate)

    def test_v2_push_and_exact_main_replay_verify_and_forward_the_same_candidate(self):
        for event in ("push", "workflow_dispatch"):
            with self.subTest(event=event):
                self.output.write_text("")
                self.assert_passed(self.run_step(self.candidate, "Require v2 and check the destination", GITHUB_EVENT_NAME=event))
                self.assert_passed(self.run_step(self.candidate, "Resolve and verify the candidate for main", GITHUB_EVENT_NAME=event))
                outputs = dict(line.split("=", 1) for line in self.output.read_text().splitlines())
                self.assertEqual(outputs, {"current": "true", "source_run": "42", "source_attempt": "3"})
                args = self.verifier_args.read_text().splitlines()
                self.assertEqual(args[1:3], ["--destination", REVISION])
                self.assertEqual(args[3:5], ["--public-input-sha256", self.fingerprint])
                self.assertEqual(args[5:], ["--run-id", "42", "--run-attempt", "3"] if event == "workflow_dispatch" else [])
                self.assert_passed(self.run_step(self.deployment, "Dispatch the production release and wait for verification",
                                                SOURCE_RUN=outputs["source_run"], SOURCE_ATTEMPT=outputs["source_attempt"]))
                self.assertEqual(json.loads(self.payload.read_text()), {"ref": "main", "inputs": {
                    "protocol_version": "2", "revision": REVISION, "source_run": "42", "source_attempt": "3",
                }})
        self.assertIn("Recovery requested by `fixture-actor`", self.summary.read_text())

    def test_legacy_payload_and_stale_destination(self):
        name = "Dispatch the production release and wait for verification"
        self.assert_passed(self.run_step(self.deployment, name, FIXTURE_MAIN_TIP=OTHER_REVISION))
        self.assertFalse(self.payload.exists())
        self.assertIn("Superseded", self.summary.read_text())
        self.assert_passed(self.run_step(self.deployment, name, SOURCE_RUN="", SOURCE_ATTEMPT=""))
        self.assertEqual(json.loads(self.payload.read_text()), {"ref": "main", "inputs": {
            "revision": REVISION, "source_run": "99",
        }})

    def test_missing_candidate_fails_and_writes_no_dispatch_inputs(self):
        result = self.run_step(self.candidate, "Resolve and verify the candidate for main", FIXTURE_MISSING_CANDIDATE="1")
        self.assertEqual(result.returncode, 1)
        self.assertIn("::error::No verified production candidate", result.stdout)
        self.assertFalse(self.output.exists())

    def test_confirmed_deployment_with_identical_inputs_skips_dispatch(self):
        sha = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=REPO_ROOT, text=True).strip()
        confirmed = json.dumps({"revision": sha, "public_input_sha256": self.fingerprint})
        self.assert_passed(self.run_step(self.candidate, "Resolve and verify the candidate for main",
                                        GITHUB_SHA=sha, CONFIRMED_PRODUCTION=confirmed))
        self.assertIn("No production release needed", self.summary.read_text())
        self.assertFalse(self.verifier_args.exists())
        self.assertFalse(self.output.exists())

    def test_replay_rejects_a_different_revision(self):
        result = self.run_step(self.candidate, "Require v2 and check the destination",
                               GITHUB_EVENT_NAME="workflow_dispatch", REPLAY_REVISION=OTHER_REVISION)
        self.assertEqual(result.returncode, 1)
        self.assertIn("::error::Replay requires the exact main SHA", result.stdout)
        self.assertFalse(self.output.exists())

    def test_replay_rejects_missing_attempt(self):
        result = self.run_step(self.candidate, "Require v2 and check the destination",
                               GITHUB_EVENT_NAME="workflow_dispatch", REPLAY_ATTEMPT="")
        self.assertEqual(result.returncode, 1)
        self.assertIn("::error::Replay requires the exact main SHA", result.stdout)
        self.assertFalse(self.output.exists())


if __name__ == "__main__":
    unittest.main()
