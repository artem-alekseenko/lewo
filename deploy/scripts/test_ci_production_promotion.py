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

if __package__:
    from .test_ci_quickstart_filter_wiring import CI_WORKFLOW, REPO_ROOT, job_block
else:
    from test_ci_quickstart_filter_wiring import CI_WORKFLOW, REPO_ROOT, job_block


REVISION = "a" * 40
OTHER_REVISION = "b" * 40
MANIFEST_FIXTURE = Path(__file__).with_name("fixtures") / "candidate-manifest-v2"
RECOVERY_INPUTS = {"inputs.revision": REVISION, "inputs.source_run": "42", "inputs.source_attempt": "3"}
DIGEST = "sha256:" + "d" * 64


def utc(clock):
    return f"2026-12-05T{clock}Z"


def shell_step(job, name):
    step = job.split(f"- name: {name}\n", 1)[1].split("\n      - ", 1)[0]
    return dedent(re.split(r"run: (?:\|\n)?", step, maxsplit=1)[1])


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
            r"(?m)^on:\n  push:\n    branches: \[main\]\n    tags: .*\n  pull_request:\n    paths:\n"
            r"(?:      - .*\n)+  workflow_dispatch:",
        )
        triggers = ci.split("\non:\n", 1)[1].split("\npermissions:", 1)[0]
        # Image checks read the scan policy, so a policy edit must still run CI.
        self.assertIn("      - 'deploy/SECURITY_SCAN_POLICY.md'\n", triggers)
        self.assertLess(triggers.index("'!**/*.md'"), triggers.index("'deploy/SECURITY_SCAN_POLICY.md'"))
        self.assertIn("  cancel-in-progress: ${{ github.ref != 'refs/heads/main' }}\n", ci)
        self.assertEqual(re.findall(r"(?m)^        required: (.*)$", triggers), ["false"] * 4)
        self.assertIn("      load_tests:\n", triggers)
        self.assertIn("        type: boolean\n        default: false\n", triggers)
        test_deploy = CI_WORKFLOW.with_name("deploy-test.yml").read_text()
        self.assertIn("\non:\n  push:\n    branches: [test]\n\n", test_deploy)
        self.assertIn("VITE_FIREBASE_PROJECT_ID: lewo-test", job_block(test_deploy, "build"))

    def test_jobs_for_manual_pr_and_push_events(self):
        ci = CI_WORKFLOW.read_text()
        jobs = ("verify", "quickstart-filters", "commitlint", "advisories", "check-image", "prebuilt-candidate")
        full = {"verify", "quickstart-filters"}
        pr = {"commitlint", "advisories", "check-image"}
        cases = (
            ("workflow_dispatch", "refs/heads/main", {}, full),
            ("workflow_dispatch", "refs/heads/topic", {}, full),
            ("workflow_dispatch", "refs/heads/main", RECOVERY_INPUTS, {"prebuilt-candidate"}),
            ("workflow_dispatch", "refs/heads/main", {"inputs.source_attempt": "3"}, {"prebuilt-candidate"}),
            ("workflow_dispatch", "refs/heads/topic", RECOVERY_INPUTS, set()),
            ("pull_request", "refs/pull/42/merge", {}, pr),
            ("push", "refs/heads/topic", {}, {"advisories", "check-image"}),
            ("push", "refs/heads/main", {}, {"commitlint", "prebuilt-candidate"}),
        )
        for event, ref, inputs, expected in cases:
            with self.subTest(event=event, ref=ref, inputs=inputs):
                context = {
                    "github.event_name": event, "github.ref": ref, "github.ref_name": ref.split("/", 2)[-1],
                    "github.repository": "artem-alekseenko/lewo", "github.event.repository.default_branch": "main",
                    "github.event.deleted": False, "github.event.before": REVISION if event == "push" else "",
                    **dict.fromkeys(RECOVERY_INPUTS, ""), **inputs,
                }
                self.assertEqual({job for job in jobs if guard_allows(job_block(ci, job), context)}, expected)
                has_candidate = "prebuilt-candidate" in expected and (event == "push" or inputs == RECOVERY_INPUTS)
                context["needs.prebuilt-candidate.result"] = "success" if has_candidate else "skipped"
                context["needs.prebuilt-candidate.outputs.source_run"] = "42" if has_candidate else ""
                self.assertEqual(guard_allows(job_block(ci, "deploy-production"), context), has_candidate)


class TestStandCacheWiringTests(unittest.TestCase):
    def test_build_uses_isolated_registry_cache_and_preserves_digest_handoff(self):
        workflow = CI_WORKFLOW.with_name("deploy-test.yml").read_text()
        build = job_block(workflow, "build")
        for line in (
            "github.repository == 'artem-alekseenko/lewo' && !github.event.deleted",
            "packages: write", "ref: ${{ github.sha }}", "registry: ghcr.io",
            "password: ${{ github.token }}", "digest: ${{ steps.publish.outputs.digest }}",
        ):
            self.assertIn(line, build)
        self.assertLess(build.index("docker/login-action@"), build.index("id: publish"))
        cache = "ghcr.io/artem-alekseenko/lewo-test-build-cache:test"
        image = "ghcr.io/artem-alekseenko/lewo-isolated-test-stand"
        self.assertIn(f"TEST_CACHE_REF: {cache}", build)
        self.assertIn(f"TEST_IMAGE: {image}", workflow)
        self.assertIn("DIGEST: ${{ needs.build.outputs.digest }}", job_block(workflow, "deploy"))
        script = dedent("""\
            docker() {
                printf '%s\\n' "$*"
                if [[ "$1 $2" == 'buildx create' ]]; then
                    return 0
                fi
                [[ "$1 $2" == 'buildx build' ]] || return 99
                [[ "$BUILD_FAIL" == 0 ]] || return 41
                printf '{"containerimage.digest":"%s"}\\n' "$FIXTURE_DIGEST" > "$RUNNER_TEMP/lewo-test-image.json"
            }
        """) + shell_step(build, "Build and publish by commit SHA")
        for fail in ("0", "1"):
            with self.subTest(build_fails=fail), TemporaryDirectory() as temp:
                output = Path(temp) / "output"
                result = subprocess.run(
                    ["bash", "-e", "-o", "pipefail", "-c", script],
                    env={
                        "PATH": os.environ["PATH"], "RUNNER_TEMP": temp, "GITHUB_OUTPUT": str(output),
                        "GITHUB_SHA": REVISION, "VITE_FIREBASE_API_KEY": "fixture",
                        "VITE_FIREBASE_APP_ID": "fixture", "TEST_CACHE_REF": cache,
                        "TEST_IMAGE": image, "FIXTURE_DIGEST": DIGEST, "BUILD_FAIL": fail,
                    },
                    capture_output=True, text=True,
                )
                create, publish = result.stdout.splitlines()
                self.assertEqual(create, "buildx create --name lewo-test --driver docker-container")
                self.assertIn("--builder lewo-test --progress=plain --push --platform linux/amd64 --target production", publish)
                self.assertIn(f"--cache-from type=registry,ref={cache} ", publish)
                self.assertIn(
                    f"--cache-to type=registry,ref={cache},mode=max,oci-mediatypes=true,image-manifest=true,ignore-error=true ",
                    publish,
                )
                self.assertIn(f"--tag {image}:{REVISION} ", publish)
                self.assertEqual(result.returncode, 41 if fail == "1" else 0, result.stderr)
                if fail == "1":
                    self.assertFalse(output.exists())
                else:
                    self.assertEqual(output.read_text(), f"digest={DIGEST}\n")


class ProductionPromotionFixture:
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
        event = {"ref": "refs/heads/main", "before": OTHER_REVISION, "after": REVISION}
        event_path = self.root / "push.json"
        event_path.write_text(json.dumps(event))
        self.server_run = {"id": 123, "run_attempt": 1, "status": "completed", "conclusion": "success",
                           "created_at": utc("12:01:00"), "run_started_at": utc("12:01:30"),
                           "updated_at": utc("12:05:05")}
        self.release_result = {
            "schema_version": 1, "run_id": 123, "run_attempt": 1, "revision": REVISION,
            "source_run": 42, "source_attempt": 3, "outcome": "deployed", "route": "app-only", "digest": DIGEST,
            "runner_started_at": utc("12:01:35"),
            "lock_requested_at": utc("12:01:40"), "lock_acquired_at": utc("12:02:00"),
            "backup_started_at": utc("12:02:01"), "backup_completed_at": utc("12:02:50"),
            "pull_started_at": utc("12:02:50"), "pull_completed_at": utc("12:03:05"),
            "switched_at": utc("12:04:50"), "root_ok_at": utc("12:04:55"), "live_ok_at": utc("12:04:56"),
            "ready_ok_at": utc("12:04:58"), "digest_verified_at": utc("12:05:00"),
        }
        self.env = {
            "PATH": f"{self.root}:{os.environ['PATH']}", "REAL_PYTHON": sys.executable,
            "GITHUB_SHA": REVISION, "FIXTURE_MAIN_TIP": REVISION,
            "GITHUB_REPOSITORY": "artem-alekseenko/lewo", "GITHUB_EVENT_NAME": "push",
            "GITHUB_ACTOR": "fixture-actor", "GITHUB_RUN_ID": "99",
            "GITHUB_RUN_ATTEMPT": "1", "GITHUB_EVENT_PATH": str(event_path),
            "PROMOTION_STARTED_AT": utc("12:00:12"), "EXPECTED_DIGEST": DIGEST,
            "GITHUB_OUTPUT": str(self.output), "GITHUB_STEP_SUMMARY": str(self.summary),
            "FIXTURE_PAYLOAD": str(self.payload), "FIXTURE_VERIFIER_ARGS": str(self.verifier_args),
            "GH_TOKEN": "fixture-dispatch", "LEWO_TOKEN": "fixture-lewo",
            "CONFIRMED_PRODUCTION": "", "REPLAY_RUN": "42", "REPLAY_ATTEMPT": "3",
            "REPLAY_REVISION": REVISION, "SOURCE_RUN": "42", "SOURCE_ATTEMPT": "3",
            "FIXTURE_RECEIVER_RUN_ID": "123",
            "FIXTURE_SERVER_RUN": json.dumps(self.server_run), "FIXTURE_RELEASE_RESULT": json.dumps(self.release_result),
            "FIXTURE_CI_RUN": json.dumps({"event": "push", "run_attempt": 1, "created_at": utc("12:00:03"),
                                          "run_started_at": utc("12:00:10")}),
            "FIXTURE_ACTIVITY": json.dumps([event | {"activity_type": "pr_merge", "timestamp": utc("12:00:00")}]),
            "FIXTURE_POLLED": str(self.root / "polled"), "FIXTURE_POLLS": str(self.root / "polls"),
            "VARIABLES_TOKEN": "fixture-variables", "FIXTURE_VARIABLE": str(self.root / "variable"),
            "FIXTURE_WRITES": str(self.root / "writes"),
            "FIXTURE_CANDIDATE_RUN": json.dumps({"status": "completed", "conclusion": "success", "run_attempt": 1}),
        }
        inputs = json.loads((MANIFEST_FIXTURE / "public-inputs.json").read_text())
        self.fingerprint = json.loads((MANIFEST_FIXTURE / "manifest.json").read_text())["public_input_sha256"]
        self.env.update({
            **inputs["build_args"], "LEWO_PROD_BUILDX_VERSION": inputs["buildx_version"],
            "LEWO_PROD_BUILDKIT_VERSION": inputs["buildkit_version"],
        })
        self.stub("gh", """
            fail_poll() {
              printf . >> "$FIXTURE_POLLS"
              if (( $(wc -c < "$FIXTURE_POLLS") <= ${FIXTURE_FAILED_POLLS:-0} )); then
                printf '%s\\n' '{"message":"Not Found","status":"404"}'
                echo 'gh: Not Found (HTTP 404)' >&2
                exit 1
              fi
            }
            case "$*" in
              'api repos/artem-alekseenko/lewo/git/ref/heads/main --jq .object.sha')
                printf '%s\\n' "$FIXTURE_MAIN_TIP" ;;
              'api --method POST -H X-GitHub-Api-Version: 2026-03-10 repos/artem-alekseenko/config-cherryserver/actions/workflows/lewo-production-release.yml/dispatches --input -')
                [[ "$GH_TOKEN" == fixture-dispatch ]] || exit 97
                cat > "$FIXTURE_PAYLOAD"
                printf '{"workflow_run_id":%s}\\n' "$FIXTURE_RECEIVER_RUN_ID" ;;
              "api repos/artem-alekseenko/config-cherryserver/actions/runs/$FIXTURE_RECEIVER_RUN_ID")
                printf '%s\\n' "$FIXTURE_SERVER_RUN" ;;
              "api repos/artem-alekseenko/config-cherryserver/actions/runs/$FIXTURE_RECEIVER_RUN_ID/attempts/1")
                [[ "$GH_TOKEN" == fixture-dispatch ]] || exit 97
                fail_poll
                if [[ "${FIXTURE_POLL_DELAY:-}" == 1 && ! -e "$FIXTURE_POLLED" ]]; then
                  touch "$FIXTURE_POLLED"
                  printf '%s\\n' '{"status":"in_progress"}'
                else
                  printf '%s\\n' "$FIXTURE_SERVER_RUN"
                fi ;;
              'api --method POST -H X-GitHub-Api-Version: 2026-03-10 repos/artem-alekseenko/lewo/actions/workflows/production-candidate.yml/dispatches --input -')
                [[ "$GH_TOKEN" == fixture-lewo-ci ]] || exit 97
                cat > "$FIXTURE_PAYLOAD"
                printf '{"workflow_run_id":77}\\n' ;;
              'api repos/artem-alekseenko/lewo/actions/runs/77')
                fail_poll
                if [[ ! -e "$FIXTURE_POLLED" ]]; then
                  touch "$FIXTURE_POLLED"
                  printf '%s\\n' '{"status":"in_progress"}'
                else
                  printf '%s\\n' "$FIXTURE_CANDIDATE_RUN"
                fi ;;
              'api repos/artem-alekseenko/lewo/actions/runs/99/attempts/1')
                [[ "$GH_TOKEN" == fixture-lewo ]] || exit 97
                printf '%s\\n' "$FIXTURE_CI_RUN" ;;
              'api repos/artem-alekseenko/lewo/activity?ref=refs%2Fheads%2Fmain&per_page=100')
                [[ "$GH_TOKEN" == fixture-lewo ]] || exit 97
                printf '%s\\n' "$FIXTURE_ACTIVITY" ;;
              "run download $FIXTURE_RECEIVER_RUN_ID --repo artem-alekseenko/config-cherryserver --name production-release-result-1 --dir "*)
                [[ "$GH_TOKEN" == fixture-dispatch ]] || exit 97
                printf '%s\\n' "$FIXTURE_RELEASE_RESULT" > "$9/release-result.json" ;;
              'api repos/artem-alekseenko/lewo/actions/variables/LEWO_CONFIRMED_PRODUCTION')
                [[ "$GH_TOKEN" == fixture-variables ]] || exit 97
                if [[ ! -e "$FIXTURE_VARIABLE" ]]; then
                  echo 'gh: Not Found (HTTP 404)' >&2
                  exit 1
                fi
                cat "$FIXTURE_VARIABLE" ;;
              'api --method PATCH repos/artem-alekseenko/lewo/actions/variables/LEWO_CONFIRMED_PRODUCTION --input -' | \
              'api --method POST repos/artem-alekseenko/lewo/actions/variables --input -')
                [[ "$GH_TOKEN" == fixture-variables ]] || exit 97
                if [[ "${FIXTURE_WRITE_FAILS:-}" == 1 ]]; then
                  echo 'gh: Resource not accessible by integration (HTTP 403)' >&2
                  exit 1
                fi
                printf '%s\n' "$3" >> "$FIXTURE_WRITES"
                cat > "$FIXTURE_VARIABLE" ;;
              'api repos/artem-alekseenko/lewo/compare/'*)
                [[ "$GH_TOKEN" == fixture-lewo ]] || exit 97
                case "${FIXTURE_COMPARE:-ahead}" in
                  404) echo 'gh: Not Found (HTTP 404)' >&2; exit 1 ;;
                  502) echo 'gh: Bad Gateway (HTTP 502)' >&2; exit 1 ;;
                  *) printf '{"status":"%s"}\n' "${FIXTURE_COMPARE:-ahead}" ;;
                esac ;;
              'api --hostname github.com '*)
                [[ -n "${FIXTURE_CANDIDATE_API:-}" ]] || exit 97
                exec "$REAL_PYTHON" "$FIXTURE_CANDIDATE_API" "$@" ;;
              *) exit 97 ;;
            esac
        """)
        self.stub("sleep", "[[ \"$1\" == 15 || \"$1\" == 30 ]]")
        self.stub("docker", """
            case "$*" in
              'login ghcr.io --username fixture-actor --password-stdin') [[ "$(cat)" == "$GH_TOKEN" ]] ;;
              'buildx version') printf '%s\\n' "$LEWO_PROD_BUILDX_VERSION" ;;
              'buildx inspect --bootstrap default') printf 'BuildKit: %s\\n' "$LEWO_PROD_BUILDKIT_VERSION" ;;
              "manifest inspect --verbose ${FIXTURE_IMAGE_REF:-}") printf '%s\\n' "$FIXTURE_IMAGE" ;;
              *) exit 98 ;;
            esac
        """)
        self.stub("python3", """
            if [[ "$1" == deploy/scripts/verify_production_candidate.py ]]; then
              printf '%s\\n' "$@" > "$FIXTURE_VERIFIER_ARGS"
              if [[ -n "${FIXTURE_VERIFIER_DRIVER:-}" ]]; then
                shift
                exec "$REAL_PYTHON" "$FIXTURE_VERIFIER_DRIVER" "$@"
              fi
              [[ "${FIXTURE_MISSING_CANDIDATE:-}" != 1 ]] || exit 1
              printf '{"run_id":42,"run_attempt":3,"registry_manifest_digest":"%s"}\\n' "$EXPECTED_DIGEST"
            else
              exec "$REAL_PYTHON" "$@"
            fi
        """)

    def stub(self, tool, body):
        path = self.root / tool
        path.write_text("#!/bin/bash\n" + dedent(body))
        path.chmod(0o700)

    def run_step(self, job, name, *, cwd=REPO_ROOT, **env):
        return subprocess.run(
            ["bash", "--noprofile", "--norc", "-e", "-o", "pipefail", "-c", shell_step(job, name)],
            env=self.env | env, cwd=cwd, text=True, capture_output=True, timeout=15,
        )

    def assert_passed(self, result):
        self.assertEqual(result.returncode, 0, result.stderr or result.stdout)


class CandidateCacheTests(ProductionPromotionFixture, unittest.TestCase):
    def setUp(self):
        super().setUp()
        workflow = CI_WORKFLOW.with_name("production-candidate.yml").read_text()
        self.build = job_block(workflow, "build-candidate")
        self.publish = job_block(workflow, "publish-production-cache")
        self.cache_ref = re.search(r"(?m)^  PRODUCTION_CACHE_REF: (\S+)$", workflow)[1]

    def test_candidate_cache_permissions_and_exact_main_publication(self):
        self.assertIn("name: Build and publish verified candidate / Build production image", self.build)
        self.assertIn("packages: read", self.build)
        self.assertNotIn("packages: write", self.build)
        self.assertIn("fromJSON(needs.resolve.outputs.source).pr_number == null", self.build)
        self.assertIn("if: env.EXPORT_PRODUCTION_CACHE == 'true'", self.build)
        self.assertIn("needs: [resolve, build-candidate, candidate]", self.publish)
        self.assertIn("fromJSON(needs.resolve.outputs.source).pr_number == null", self.publish)
        self.assertIn("needs.build-candidate.outputs.attempt == github.run_attempt", self.publish)
        self.assertIn("needs.build-candidate.outputs.cache_artifact_id != ''", self.publish)
        self.assertIn("packages: write", self.publish)
        self.assertNotIn("actions/checkout", self.publish)
        self.assertIn("artifact-ids: ${{ needs.build-candidate.outputs.cache_artifact_id }}", self.publish)
        # The PR image check may read main's cache, never write it.
        check = job_block(self.workflow, "check-image")
        self.assertIn("packages: read", check)
        self.assertNotIn("packages: write", check)
        image = CI_WORKFLOW.with_name("check-image.yml").read_text()
        overlay = (REPO_ROOT / ".github/ci/compose.check-image-cache.yaml").read_text()
        self.assertIn(f"type=registry,ref={self.cache_ref}\n", overlay)
        self.assertNotIn("cache_to", overlay)
        self.assertNotIn("cache-to", image.split("- name: Build the check image\n", 1)[1].split("\n      - ", 1)[0])
        self.assertIn("COMPOSE_FILE: compose.yaml:.github/ci/compose.check-image-cache.yaml", image)
        self.assertIn("docker compose build app\n          # Later steps run repository scripts; they get no registry credentials.\n          docker logout ghcr.io\n", image)
        self.assertEqual(self.cache_ref, "ghcr.io/artem-alekseenko/lewo-production-build-cache:main")

    def test_candidate_build_fingerprints_and_uses_same_builder(self):
        def revision(ref):
            return subprocess.check_output(["git", "rev-parse", ref], cwd=REPO_ROOT, text=True).strip()

        sha = revision("HEAD")
        tree = revision("HEAD^{tree}")
        (self.root / "candidate-tooling").symlink_to(REPO_ROOT)
        build_args = self.root / "build-args"
        self.stub("docker", """
            case "$*" in
              "buildx create --name lewo-candidate --driver docker-container --driver-opt image=moby/buildkit:$LEWO_PROD_BUILDKIT_VERSION") ;;
              'buildx version') printf '%s\\n' "$LEWO_PROD_BUILDX_VERSION" ;;
              'buildx inspect --bootstrap lewo-candidate') printf 'BuildKit version: %s\\n' "$LEWO_PROD_BUILDKIT_VERSION" ;;
              'buildx build '*) printf '%s\\n' "$@" > "$FIXTURE_BUILD_ARGS" ;;
              'image inspect '*) printf '%s\\n' "$EXPECTED_DIGEST" ;;
              'image save '*) ;;
              *) exit 98 ;;
            esac
        """)
        for pr_number in (42, None):
            with self.subTest(pr_number=pr_number):
                source = json.dumps({
                    "attempt": "1", "repository": self.env["GITHUB_REPOSITORY"],
                    "build_sha": sha, "build_tree": tree, "pr_number": pr_number,
                })
                self.output.write_text("")
                self.assert_passed(self.run_step(
                    self.build, "Build the production image", CANDIDATE_SOURCE=source,
                    LEWO_BUILD_SHA=sha, GITHUB_WORKSPACE=str(self.root), RUNNER_TEMP=str(self.root),
                    FIXTURE_BUILD_ARGS=str(build_args), PRODUCTION_CACHE_REF=self.cache_ref,
                    EXPORT_PRODUCTION_CACHE=str(pr_number is None).lower(),
                ))
                args = build_args.read_text().splitlines()
                self.assertEqual(args[:6], ["buildx", "build", "--builder", "lewo-candidate",
                                            "--cache-from", f"type=registry,ref={self.cache_ref}"])
                self.assertEqual("--cache-to" in args, pr_number is None)
                if pr_number is None:
                    self.assertIn(f"type=local,dest={self.root}/production-build-cache,mode=max,"
                                  "oci-mediatypes=true,image-manifest=true,ignore-error=true", args)
                self.assertIn(f"public_input_sha256={self.fingerprint}\n", self.output.read_text())
                self.assertIn(f"image_id={DIGEST}\nattempt=1\n", self.output.read_text())
        missing = self.run_step(self.build, "Build the production image", LEWO_PROD_BUILDKIT_VERSION="",
                                LEWO_BUILD_SHA=sha, GITHUB_WORKSPACE=str(self.root))
        self.assertNotEqual(missing.returncode, 0)
        self.assertIn("Set LEWO_PROD_BUILDKIT_VERSION", missing.stderr)

    def test_invalid_cache_index_never_contacts_registry(self):
        cache = self.root / "production-build-cache"
        cache.mkdir()
        (cache / "index.json").write_text(json.dumps({"manifests": [{"digest": "invalid"}]}))
        self.stub("oras", 'touch "$FIXTURE_PAYLOAD"')
        result = self.run_step(self.publish, "Upload the cache manifest and layers to GHCR",
                               RUNNER_TEMP=str(self.root), PRODUCTION_CACHE_REF=self.cache_ref)
        self.assertNotEqual(result.returncode, 0)
        self.assertFalse(self.payload.exists())


class ProductionPromotionTests(ProductionPromotionFixture, unittest.TestCase):
    def test_promotion_has_no_build_or_write_permissions(self):
        self.assertNotIn("LEWO_PRODUCTION_RELEASE_PROTOCOL", self.workflow)
        self.assertIn("needs: prebuilt-candidate", self.deployment)
        self.assertIn("needs.prebuilt-candidate.result == 'success'", self.deployment)
        self.assertIn("needs.prebuilt-candidate.outputs.source_run != ''", self.deployment)
        self.assertIn("packages: read", self.candidate)
        for forbidden in ("packages: write", "docker buildx", "docker compose build", "docker push", "cargo test", "private-key:"):
            self.assertNotIn(forbidden, self.candidate)

    def test_v2_push_and_exact_main_replay_verify_and_forward_the_same_candidate(self):
        for event in ("push", "workflow_dispatch"):
            with self.subTest(event=event):
                self.output.write_text("")
                self.assert_passed(self.run_step(self.candidate, "Check the destination", GITHUB_EVENT_NAME=event))
                self.assert_passed(self.run_step(self.candidate, "Resolve and verify the candidate for main", GITHUB_EVENT_NAME=event))
                outputs = dict(line.split("=", 1) for line in self.output.read_text().splitlines())
                self.assertRegex(outputs.pop("promotion_started_at"), r"^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ$")
                self.assertEqual(outputs, {"current": "true", "source_run": "42", "source_attempt": "3",
                                           "digest": DIGEST, "fingerprint": self.fingerprint})
                args = self.verifier_args.read_text().splitlines()
                self.assertEqual(args[1:3], ["--destination", REVISION])
                self.assertEqual(args[3:5], ["--public-input-sha256", self.fingerprint])
                self.assertEqual(args[5:], ["--run-id", "42", "--run-attempt", "3"] if event == "workflow_dispatch" else [])
                self.assert_passed(self.run_step(self.deployment, "Dispatch the production release and wait for verification",
                                                SOURCE_RUN=outputs["source_run"], SOURCE_ATTEMPT=outputs["source_attempt"],
                                                EXPECTED_DIGEST=outputs["digest"], FIXTURE_CI_RUN=json.dumps(
                                                    json.loads(self.env["FIXTURE_CI_RUN"]) | {"event": event},
                                                )))
                self.assertEqual(json.loads(self.payload.read_text()), {"ref": "main", "inputs": {
                    "protocol_version": "2", "revision": REVISION, "source_run": "42", "source_attempt": "3",
                }})
                if event == "workflow_dispatch":
                    self.assertIn('"trigger": "recovery"', self.summary.read_text())
        self.assertIn("Recovery requested by `fixture-actor`", self.summary.read_text())

    def test_stale_destination_is_never_dispatched(self):
        name = "Dispatch the production release and wait for verification"
        self.assert_passed(self.run_step(self.deployment, name, FIXTURE_MAIN_TIP=OTHER_REVISION))
        self.assertFalse(self.payload.exists())
        self.assertIn("Superseded", self.summary.read_text())

    def test_dispatch_requires_candidate_run_and_attempt(self):
        name = "Dispatch the production release and wait for verification"
        for missing in ("SOURCE_RUN", "SOURCE_ATTEMPT"):
            with self.subTest(missing=missing):
                result = self.run_step(self.deployment, name, **{missing: ""})
                self.assertNotEqual(result.returncode, 0)
                self.assertFalse(self.payload.exists())

    def measure(self, result, **env):
        self.summary.write_text("")
        process = self.run_step(self.deployment, "Dispatch the production release and wait for verification",
                                FIXTURE_RELEASE_RESULT=json.dumps(result), **env)
        blocks = self.summary.read_text().split("```json\n", 1)
        self.assertEqual(len(blocks), 2, process.stderr or process.stdout)
        return process, json.loads(blocks[1].split("```", 1)[0])

    def test_on_time_deployment_preserves_readiness_across_delayed_poll(self):
        process, report = self.measure(self.release_result)
        self.assert_passed(process)
        self.assertEqual(report["budget_status"], "on-time")
        self.assertEqual(report["elapsed_to_ready_seconds"], 300)
        self.assertEqual(report["ready_ok_at"], utc("12:04:58"))
        self.assertEqual(report["server_ready_at"], utc("12:05:00"))
        self.assertEqual(report["main_event_intake_seconds"], 3)
        self.assertEqual(report["ci_actions_wait_seconds"], 7)
        self.assertEqual(report["ci_created_to_promotion_seconds"], 9)
        self.assertEqual(report["server_actions_wait_seconds"], 30)
        self.assertEqual(report["server_created_to_runner_seconds"], 35)
        self.assertEqual(report["lock_wait_seconds"], 20)
        self.assertEqual(report["backup_seconds"], 49)
        self.assertEqual(report["pull_seconds"], 15)
        process, delayed = self.measure(self.release_result, FIXTURE_POLL_DELAY="1", FIXTURE_SERVER_RUN=json.dumps(
            self.server_run | {"updated_at": utc("12:07:00")},
        ))
        self.assert_passed(process)
        self.assertTrue(Path(self.env["FIXTURE_POLLED"]).exists())
        self.assertEqual(delayed, report)

    def test_receiver_poll_errors_do_not_fail_a_deployment(self):
        name = "Dispatch the production release and wait for verification"
        self.assert_passed(self.run_step(self.deployment, name, FIXTURE_FAILED_POLLS="19"))
        self.assertIn("deployed", self.summary.read_text())
        Path(self.env["FIXTURE_POLLS"]).unlink()
        self.summary.unlink()
        result = self.run_step(self.deployment, name, FIXTURE_FAILED_POLLS="20")
        self.assertEqual(result.returncode, 1)
        self.assertIn("It may still be running", result.stderr)
        self.assertIn("Outcome `unknown`", self.summary.read_text())

    def test_over_budget_deployment_stays_successful_and_labels_the_proxy(self):
        result = self.release_result | {"ready_ok_at": utc("12:05:04")}
        process, report = self.measure(result, FIXTURE_ACTIVITY="[]")
        self.assert_passed(process)
        self.assertEqual(report["origin_source"], "workflow_created_at_approximation")
        self.assertIsNone(report["main_event_intake_seconds"])
        self.assertEqual(report["elapsed_to_ready_seconds"], 301)
        self.assertEqual(report["budget_status"], "over-budget")

    def test_superseded_receiver_needs_no_readiness_evidence(self):
        result = {key: self.release_result[key] for key in (
            "schema_version", "revision", "source_run", "source_attempt", "run_id", "run_attempt",
        )} | {"outcome": "superseded", "route": None}
        process, report = self.measure(result)
        self.assert_passed(process)
        self.assertEqual(report["outcome"], "superseded")
        self.assertIsNone(report["server_ready_at"])
        self.assertEqual(report["budget_status"], "not-applicable")

    def test_receiver_wrong_digest_fails_without_claiming_readiness(self):
        process, report = self.measure(self.release_result | {"digest": "sha256:" + "e" * 64})
        self.assertEqual(process.returncode, 1)
        self.assertEqual(report["outcome"], "failed")
        self.assertIsNone(report["server_ready_at"])

    def test_missing_candidate_on_replay_fails_and_writes_no_dispatch_inputs(self):
        result = self.run_step(self.candidate, "Resolve and verify the candidate for main",
                               GITHUB_EVENT_NAME="workflow_dispatch", FIXTURE_MISSING_CANDIDATE="1")
        self.assertEqual(result.returncode, 1)
        self.assertIn("::error::No verified production candidate", result.stdout)
        self.assertFalse(self.output.exists())

    def rebuild(self, **env):
        name = "Build and verify a candidate for exact main"
        return self.run_step(self.candidate, name, GH_TOKEN="fixture-lewo-ci", FINGERPRINT=self.fingerprint, **env)

    def test_missing_candidate_on_push_requests_an_exact_main_build(self):
        self.assert_passed(self.run_step(self.candidate, "Resolve and verify the candidate for main",
                                        FIXTURE_MISSING_CANDIDATE="1"))
        outputs = dict(line.split("=", 1) for line in self.output.read_text().splitlines())
        self.assertEqual(outputs, {"fingerprint": self.fingerprint, "rebuild": "true"})
        self.assertIn("steps.rebuilt.outputs.source_run", self.candidate)
        self.assertIn("actions: write", self.candidate)

    def test_exact_main_build_is_verified_and_forwarded(self):
        self.assert_passed(self.rebuild())
        self.assertEqual(json.loads(self.payload.read_text()), {"ref": "main"})
        args = self.verifier_args.read_text().splitlines()
        self.assertEqual(args[1:], ["--destination", REVISION, "--public-input-sha256", self.fingerprint,
                                    "--run-id", "77", "--run-attempt", "1"])
        outputs = dict(line.split("=", 1) for line in self.output.read_text().splitlines())
        self.assertEqual(outputs, {"source_run": "42", "source_attempt": "3", "digest": DIGEST})

    def test_failed_exact_main_build_fails_without_outputs(self):
        failed = json.dumps({"status": "completed", "conclusion": "failure", "run_attempt": 1})
        result = self.rebuild(FIXTURE_CANDIDATE_RUN=failed)
        self.assertEqual(result.returncode, 1)
        self.assertIn("::error::Exact-main candidate run 77 did not succeed", result.stdout)
        self.assertFalse(self.verifier_args.exists())
        self.assertFalse(self.output.exists())

    def test_exact_main_build_tolerates_failed_polls(self):
        self.assert_passed(self.rebuild(FIXTURE_FAILED_POLLS="9"))
        self.assertTrue(self.output.exists())
        self.output.unlink()
        self.verifier_args.unlink()
        Path(self.env["FIXTURE_POLLS"]).unlink()
        result = self.rebuild(FIXTURE_FAILED_POLLS="10")
        self.assertEqual(result.returncode, 1)
        self.assertIn("::error::Could not read the status of exact-main candidate run 77", result.stdout)
        self.assertFalse(self.verifier_args.exists())
        self.assertFalse(self.output.exists())

    def test_exact_main_build_for_superseded_main_is_not_forwarded(self):
        self.assert_passed(self.rebuild(FIXTURE_MAIN_TIP=OTHER_REVISION))
        self.assertIn("Outcome `superseded`", self.summary.read_text())
        self.assertFalse(self.verifier_args.exists())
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
        result = self.run_step(self.candidate, "Check the destination",
                               GITHUB_EVENT_NAME="workflow_dispatch", REPLAY_REVISION=OTHER_REVISION)
        self.assertEqual(result.returncode, 1)
        self.assertIn("::error::Replay requires the exact main SHA", result.stdout)
        self.assertFalse(self.output.exists())

    def test_replay_rejects_missing_attempt(self):
        result = self.run_step(self.candidate, "Check the destination",
                               GITHUB_EVENT_NAME="workflow_dispatch", REPLAY_ATTEMPT="")
        self.assertEqual(result.returncode, 1)
        self.assertIn("::error::Replay requires the exact main SHA", result.stdout)
        self.assertFalse(self.output.exists())


class ConfirmedProductionTests(ProductionPromotionFixture, unittest.TestCase):
    DISPATCH = "Dispatch the production release and wait for verification"

    def setUp(self):
        super().setUp()
        self.variable = Path(self.env["FIXTURE_VARIABLE"])
        self.writes = Path(self.env["FIXTURE_WRITES"])
        self.expected = {"revision": REVISION, "public_input_sha256": self.fingerprint}

    def outputs(self):
        lines = self.output.read_text().splitlines() if self.output.exists() else []
        return dict(line.split("=", 1) for line in lines)

    def mark(self, value):
        self.variable.write_text(json.dumps({"name": "LEWO_CONFIRMED_PRODUCTION", "value": value}))

    def recorded(self):
        return json.loads(json.loads(self.variable.read_text())["value"])

    def record(self, **env):
        self.summary.write_text("")
        return self.run_step(self.deployment, "Record the confirmed release",
                             **{"PUBLIC_INPUT_SHA256": self.fingerprint} | env)

    def release(self, result, **env):
        """Run the dispatch step, then the recording step under its workflow condition."""
        self.output.write_text("")
        process = self.run_step(self.deployment, self.DISPATCH, FIXTURE_RELEASE_RESULT=json.dumps(result), **env)
        if process.returncode == 0 and self.outputs().get("confirmed") == "true":
            self.assert_passed(self.record())
        return process

    def test_recording_uses_a_separate_token_and_never_fails_the_job(self):
        steps = {step.split("\n", 1)[0]: step for step in self.deployment.split("\n      - name: ")[1:]}
        token = steps["Create a token to record the confirmed release"]
        record = steps["Record the confirmed release"]
        for step in (token, record):
            self.assertIn("if: steps.release.outputs.confirmed == 'true'\n", step)
            self.assertIn("continue-on-error: true\n", step)
        self.assertIn("INPUT_PERMISSION-ACTIONS-VARIABLES: write\n", token)
        self.assertIn("repositories: lewo\n", token)
        self.assertNotIn(" permission-", token)
        self.assertEqual(self.workflow.count("INPUT_PERMISSION-"), 1)
        self.assertEqual(self.workflow.count("steps.recorder.outputs.token"), 1)
        self.assertIn("VARIABLES_TOKEN: ${{ steps.recorder.outputs.token }}\n", record)
        self.assertIn("PUBLIC_INPUT_SHA256: ${{ needs.prebuilt-candidate.outputs.public_input_sha256 }}\n", record)
        self.assertIn("id: release\n", steps[self.DISPATCH])
        self.assertIn("public_input_sha256: ${{ steps.candidate.outputs.fingerprint }}\n", self.candidate)
        dispatcher = steps["Create a token to dispatch the infrastructure workflow"]
        self.assertIn("repositories: config-cherryserver\n          permission-actions: write\n", dispatcher)

    def test_confirmed_release_records_the_verified_fingerprint_for_both_candidate_paths(self):
        for missing in ("", "1"):
            for outcome in ("deployed", "unchanged"):
                with self.subTest(exact_main_build=missing, outcome=outcome):
                    self.mark(json.dumps({"revision": OTHER_REVISION, "public_input_sha256": "c" * 64}))
                    self.output.write_text("")
                    self.assert_passed(self.run_step(self.candidate, "Resolve and verify the candidate for main",
                                                    FIXTURE_MISSING_CANDIDATE=missing))
                    fingerprint = self.outputs()["fingerprint"]
                    if missing:
                        self.assert_passed(self.run_step(
                            self.candidate, "Build and verify a candidate for exact main",
                            GH_TOKEN="fixture-lewo-ci", FINGERPRINT=fingerprint,
                        ))
                    # The candidate was verified against the same fingerprint that is recorded.
                    self.assertIn(fingerprint, self.verifier_args.read_text().splitlines())
                    self.assert_passed(self.release(self.release_result | {"outcome": outcome}))
                    self.assertEqual(self.recorded(), self.expected | {"public_input_sha256": fingerprint})
                    self.assertIn(f"updated to `{REVISION}`", self.summary.read_text())

    def test_other_results_and_foreign_evidence_leave_the_mark(self):
        self.mark("old")
        before = self.variable.read_text()
        foreign = {"digest": "sha256:" + "e" * 64}
        failed_run = {"FIXTURE_SERVER_RUN": json.dumps(self.server_run | {"conclusion": "failure"})}
        cases = (
            ({"outcome": "failed"}, {}, 1), ({"outcome": "rollback"}, {}, 1),
            ({"outcome": "missing-candidate"}, {}, 1), ({"outcome": "superseded"}, {}, 0),
            (foreign, {}, 1), ({"outcome": "unchanged"} | foreign, {}, 1),
            ({"outcome": "unchanged", "digest": None}, {}, 1), ({"revision": OTHER_REVISION}, {}, 1),
            ({}, failed_run, 1), ({}, {"FIXTURE_FAILED_POLLS": "20"}, 1),
            ({}, {"FIXTURE_MAIN_TIP": OTHER_REVISION}, 0),
        )
        for changes, env, code in cases:
            with self.subTest(changes=changes, env=env):
                Path(self.env["FIXTURE_POLLS"]).unlink(missing_ok=True)
                self.assertEqual(self.release(self.release_result | changes, **env).returncode, code)
                self.assertNotIn("confirmed", self.outputs())
                self.assertEqual(self.variable.read_text(), before)
        self.assertFalse(self.writes.exists())

    def test_newer_mark_is_kept(self):
        self.mark(json.dumps({"revision": OTHER_REVISION, "public_input_sha256": self.fingerprint}))
        self.assert_passed(self.record(FIXTURE_COMPARE="behind"))
        self.assertEqual(self.recorded()["revision"], OTHER_REVISION)
        self.assertFalse(self.writes.exists())
        self.assertIn("kept at the newer revision", self.summary.read_text())

    def test_missing_or_damaged_mark_is_replaced(self):
        unknown = json.dumps({"revision": OTHER_REVISION, "public_input_sha256": self.fingerprint})
        for value, compare, method in (
            (None, "502", "POST"), ("", "502", "PATCH"), ("{", "502", "PATCH"), ("[]", "502", "PATCH"),
            ('{"revision":"short"}', "502", "PATCH"), (unknown, "404", "PATCH"),
        ):
            with self.subTest(value=value):
                self.variable.unlink(missing_ok=True)
                self.writes.unlink(missing_ok=True)
                if value is not None:
                    self.mark(value)
                self.assert_passed(self.record(FIXTURE_COMPARE=compare))
                self.assertEqual(self.recorded(), self.expected)
                self.assertEqual(self.writes.read_text(), f"{method}\n")

    def test_repeated_recording_writes_once(self):
        for _ in range(2):
            process = self.record()
            self.assert_passed(process)
            self.assertNotIn("::warning::", process.stdout)
        self.assertEqual(self.writes.read_text(), "POST\n")

    def test_recording_errors_warn_and_print_the_value_for_a_manual_update(self):
        self.mark(json.dumps({"revision": OTHER_REVISION, "public_input_sha256": self.fingerprint}))
        before = self.variable.read_text()
        for env in ({"FIXTURE_WRITE_FAILS": "1"}, {"VARIABLES_TOKEN": ""}, {"FIXTURE_COMPARE": "502"}):
            with self.subTest(env=env):
                process = self.record(**env)
                self.assert_passed(process)
                self.assertRegex(process.stdout, r"\A::warning::The release succeeded, but .+\n\Z")
                self.assertNotIn("fixture-variables", process.stdout + process.stderr)
                value = self.summary.read_text().split("```json\n", 1)[1].split("\n```", 1)[0]
                self.assertEqual(json.loads(value), self.expected)
                self.assertEqual(self.variable.read_text(), before)


if __name__ == "__main__":
    unittest.main()
