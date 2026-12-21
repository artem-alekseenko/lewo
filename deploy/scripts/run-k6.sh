#!/usr/bin/env bash
# Compose load-profile wrapper for language-profile onboarding (T292, quickstart §10).
#
# Invokes the pinned k6 scenario against the local Compose topology:
#   docker compose -f deploy/compose.yaml --profile load run --rm k6
#
# The distroless app image cannot expose a Compose healthcheck binary, so this
# wrapper starts the default topology, waits until /live and /ready return HTTP
# 200 (redirects rejected), and only then runs k6. The k6 one-shot repeats that
# bounded wait on the Compose network so the equivalent compose command cannot
# start the scenario on a non-200 or redirected probe.
#
# Tokens are supplied at runtime. They are never printed, never used as log
# labels, and never invented. Distinct bearers are required so 25 sessions are
# 25 owners. Do not pass --http-debug (k6 would print Authorization headers).
#
# This wrapper does not parse p95/p99 gates, project monthly cost, or decide
# AI/media absence. Those remain later tasks.
#
# --vocabulary runs the 018 SC-002 scenario instead, through the override
# deploy/k6/vocabulary.compose.yaml. k6 fails that run when a threshold is missed.

set -euo pipefail

usage() {
  cat <<'EOF'
Usage:
  deploy/scripts/run-k6.sh
      Topology checks, start the local topology, wait until /live and /ready
      return HTTP 200, then docker compose --profile load run --rm k6.
  deploy/scripts/run-k6.sh --topology-only
      Repository topology checks only (compose load profile, pin, scenario,
      readiness gate).
  deploy/scripts/run-k6.sh --vocabulary [--topology-only]
      The same with the vocabulary scenario (018 SC-002): 25 users, 5 minutes.
      Needs LEWO_VOCABULARY_ENABLED=true with its database URLs, an active
      fixture snapshot and 25 onboarded users. The summary file is
      vocabulary-summary.json.

Environment:
  LEWO_K6_BEARER_TOKENS         JSON array or newline-separated bearers
  LEWO_K6_BEARER_TOKENS_FILE    JSON array or one bearer per line (wins if set)
  LEWO_K6_BASE_URL              Default http://app:8080 (Compose network)
  LEWO_K6_READY_BASE_URL        Host probe URL; default http://127.0.0.1:8080
  LEWO_K6_READY_TIMEOUT_SEC     Bounded /live+/ready wait; default 90
  LEWO_K6_SUMMARY_DIR           Optional writable host directory; remapped to
                                /run/lewo/k6/outgoing (uid 12345 must be able
                                to write; e.g. chmod 1777)

A full run fails closed unless 25 distinct bearer tokens are supplied.
Compose remaps host token/summary paths onto /run/lewo/k6/* as documented in
deploy/compose.yaml. Interpolated Compose config is never printed.
EOF
}

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"
COMPOSE_FILE="${REPO_ROOT}/deploy/compose.yaml"
SCENARIO_FILE="${REPO_ROOT}/deploy/k6/onboarding_capacity.js"
WAIT_SCRIPT="${REPO_ROOT}/deploy/k6/wait_and_run.sh"
VOCABULARY_SCENARIO_FILE="${REPO_ROOT}/deploy/k6/vocabulary_capacity.js"
VOCABULARY_COMPOSE_FILE="${REPO_ROOT}/deploy/k6/vocabulary.compose.yaml"
TOKEN_PLACEHOLDER="${REPO_ROOT}/deploy/k6/placeholders/absent"
SUMMARY_DIR_DEFAULT="${REPO_ROOT}/deploy/k6/outgoing"
K6_IMAGE_PIN="grafana/k6:2.4.0@sha256:d41bb79cd8de5a7ad619b53570e3712633e8bff0937010a5c6c57a4747e7a276"
CONCURRENT_SESSIONS=25
K6_USER="12345:12345"
READY_BASE_URL="${LEWO_K6_READY_BASE_URL:-http://127.0.0.1:8080}"
READY_TIMEOUT_SEC="${LEWO_K6_READY_TIMEOUT_SEC:-90}"

mode="run"
scenario="onboarding"
compose_files=(-f "${COMPOSE_FILE}")
while [[ $# -gt 0 ]]; do
  case "$1" in
    --topology-only) mode="topology" ;;
    --vocabulary)
      scenario="vocabulary"
      compose_files=(-f "${COMPOSE_FILE}" -f "${VOCABULARY_COMPOSE_FILE}")
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      usage >&2
      exit 2
      ;;
  esac
  shift
done

fail() {
  printf 'run-k6 FAIL: %s\n' "$1" >&2
  exit 1
}

pass() {
  printf 'run-k6 OK: %s\n' "$1"
}

require_file() {
  local path="$1"
  local label="$2"
  [[ -f "${path}" ]] || fail "${label} missing: ${path}"
}

extract_service() {
  local service="$1"
  awk -v svc="${service}" '
    /^services:[[:space:]]*$/ { in_services = 1; next }
    in_services && /^[^[:space:]]/ { in_services = 0 }
    in_services && /^  [A-Za-z0-9_-]+:/ {
      name = $1
      sub(":", "", name)
      in_svc = (name == svc)
    }
    in_services && in_svc { print }
  ' "${COMPOSE_FILE}"
}

require_service_block() {
  local service="$1"
  local block
  block="$(extract_service "${service}")"
  [[ -n "${block}" ]] || fail "compose service '${service}' not found"
  printf '%s\n' "${block}"
}

assert_profile_load() {
  local block
  block="$(require_service_block "k6")"
  printf '%s\n' "${block}" | grep -Eq "profiles:[[:space:]]*\[\"load\"\]" \
    || fail "service 'k6' must set profiles: [\"load\"]"
}

compose() {
  docker compose "${compose_files[@]}" "$@"
}

require_cmd() {
  local name="$1"
  command -v "${name}" >/dev/null 2>&1 || fail "${name} is required to run the load profile"
}

count_distinct_tokens() {
  python3 - "${CONCURRENT_SESSIONS}" <<'PY'
import json
import os
import sys

required = int(sys.argv[1])


def fail(message: str) -> None:
    print(f"run-k6 FAIL: {message}", file=sys.stderr)
    raise SystemExit(1)


def split_token_text(text: str) -> list[str]:
    trimmed = text.strip()
    if trimmed == "":
        return []
    if trimmed[0] == "[":
        try:
            parsed = json.loads(trimmed)
        except json.JSONDecodeError:
            fail("bearer token source is not valid JSON")
        if not isinstance(parsed, list):
            fail("bearer token JSON must be an array")
        tokens: list[str] = []
        for item in parsed:
            if not isinstance(item, str) or item == "":
                fail("bearer token JSON array entries must be non-empty strings")
            tokens.append(item)
        return tokens
    return [line.strip() for line in trimmed.splitlines() if line.strip() != ""]


path = os.environ.get("LEWO_K6_BEARER_TOKENS_FILE", "")
text = ""
if path:
    try:
        with open(path, encoding="utf-8") as handle:
            text = handle.read()
    except OSError:
        fail("bearer token file is not readable")

if text.strip() == "":
    text = os.environ.get("LEWO_K6_BEARER_TOKENS", "")

tokens = split_token_text(text)
if len(tokens) < required:
    fail(f"need {required} bearer tokens for concurrent onboarding sessions")
if len(set(tokens)) < required:
    fail(
        f"need {required} distinct bearer tokens; reused identities are not concurrent sessions"
    )
print(len(set(tokens)))
PY
}

wait_for_app_ready() {
  local timeout_sec="$1"
  local base_url="$2"
  case "${timeout_sec}" in
    ''|*[!0-9]*)
      fail "LEWO_K6_READY_TIMEOUT_SEC must be a non-negative integer"
      ;;
  esac
  if probe_app_ready "${timeout_sec}" "${base_url}"; then
    return 0
  fi
  fail "application /live and /ready did not return HTTP 200 within ${timeout_sec}s"
}

probe_app_ready() {
  local timeout_sec="$1"
  local base_url="$2"
  case "${timeout_sec}" in
    ''|*[!0-9]*)
      fail "LEWO_K6_READY_TIMEOUT_SEC must be a non-negative integer"
      ;;
  esac
  python3 - "${base_url}" "${timeout_sec}" <<'PY'
import sys
import time
import urllib.error
import urllib.request

base_url, timeout_s = sys.argv[1], int(sys.argv[2])
deadline = time.monotonic() + timeout_s
paths = ("/live", "/ready")
last_error = "unreachable"


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


opener = urllib.request.build_opener(NoRedirect)

while time.monotonic() < deadline:
    last_error = "unreachable"
    all_ok = True
    for path in paths:
        url = f"{base_url}{path}"
        try:
            with opener.open(url, timeout=5) as response:
                status = getattr(response, "status", response.getcode())
                if status != 200:
                    last_error = f"{path} http {status}"
                    all_ok = False
                    break
        except urllib.error.HTTPError as exc:
            last_error = f"{path} http {exc.code}"
            all_ok = False
            break
        except Exception as exc:
            last_error = str(exc)
            all_ok = False
            break
    if all_ok:
        sys.exit(0)
    time.sleep(1)

print(last_error, file=sys.stderr)
sys.exit(1)
PY
}

assert_readiness_gate() {
  require_file "${WAIT_SCRIPT}" "k6 readiness wait script"
  grep -Fq 'wget -q -S -O /dev/null' "${WAIT_SCRIPT}" \
    || fail "wait_and_run.sh must inspect wget server response without printing the body"
  grep -Fq '${base}/live' "${WAIT_SCRIPT}" \
    || fail "wait_and_run.sh must probe /live without printing the body"
  grep -Fq '${base}/ready' "${WAIT_SCRIPT}" \
    || fail "wait_and_run.sh must probe /ready without printing the body"
  grep -Fq '$1 ~ /^HTTP\//' "${WAIT_SCRIPT}" \
    || fail "wait_and_run.sh must parse the direct HTTP status from wget -S headers"
  grep -Fq '[ "${n}" = "1" ] && [ "${first}" = "200" ]' "${WAIT_SCRIPT}" \
    || fail "wait_and_run.sh must require exactly one HTTP 200 and reject redirects"
  grep -Fq 'exec k6 run "${scenario}"' "${WAIT_SCRIPT}" \
    || fail "wait_and_run.sh must exec the selected k6 scenario after readiness"
  grep -Fq 'onboarding) scenario=/scripts/onboarding_capacity.js ;;' "${WAIT_SCRIPT}" \
    || fail "wait_and_run.sh must run onboarding_capacity.js by default"
  if grep -Eq -- '--http-debug' "${WAIT_SCRIPT}"; then
    fail "wait_and_run.sh must not pass --http-debug"
  fi
  if grep -Eq '\$@' "${WAIT_SCRIPT}"; then
    fail "wait_and_run.sh must not forward extra arguments to k6"
  fi
  grep -Fq 'wait_for_app_ready' "${SCRIPT_DIR}/run-k6.sh" \
    || fail "run-k6.sh must wait for application readiness before invoking k6"
  awk '
    /run_load_profile\(\)/ { in_fn = 1 }
    in_fn && /wait_for_app_ready/ { seen_wait = 1 }
    in_fn && seen_wait && /compose --profile load run/ { found = 1 }
    in_fn && /^}/ { if (in_fn == 1 && found != 1) exit 1; in_fn = 0 }
    END { exit found ? 0 : 1 }
  ' "${SCRIPT_DIR}/run-k6.sh" \
    || fail "run-k6.sh must call wait_for_app_ready before compose --profile load run"
}

check_topology() {
  require_file "${COMPOSE_FILE}" "compose topology"
  require_file "${SCENARIO_FILE}" "k6 onboarding capacity scenario"
  require_file "${WAIT_SCRIPT}" "k6 readiness wait script"
  require_file "${TOKEN_PLACEHOLDER}" "k6 token bind-mount placeholder"
  [[ ! -s "${TOKEN_PLACEHOLDER}" ]] \
    || fail "k6 token bind-mount placeholder must be empty so it is not treated as a token source"
  [[ -d "${SUMMARY_DIR_DEFAULT}" ]] \
    || fail "k6 summary directory missing: ${SUMMARY_DIR_DEFAULT}"
  [[ -x "${SCRIPT_DIR}/run-k6.sh" ]] || fail "run-k6.sh must be executable"

  grep -Fq "export const CONCURRENT_SESSIONS = ${CONCURRENT_SESSIONS};" "${SCENARIO_FILE}" \
    || fail "scenario must declare ${CONCURRENT_SESSIONS} concurrent sessions"

  local k6_block app_block k6_image
  k6_block="$(require_service_block "k6")"
  app_block="$(require_service_block "app")"
  [[ -n "${app_block}" ]] || fail "compose service 'app' not found"
  printf '%s\n' "${app_block}" | grep -Fq 'LEWO_DATABASE_MAX_CONNECTIONS: ${LEWO_DATABASE_MAX_CONNECTIONS:-25}' \
    || fail "app database pools must support the approved ${CONCURRENT_SESSIONS} concurrent sessions"

  k6_image="$(printf '%s\n' "${k6_block}" | awk '
    /^    image:[[:space:]]*/ { print $2; exit }
  ')"
  [[ "${k6_image}" == "${K6_IMAGE_PIN}" ]] \
    || fail "k6 service must use pinned grafana/k6 2.1.0 digest"

  assert_profile_load

  printf '%s\n' "${k6_block}" | grep -Eq "^[[:space:]]+user:[[:space:]]*[\"']?${K6_USER}[\"']?[[:space:]]*$" \
    || fail "k6 service must set user ${K6_USER}"
  printf '%s\n' "${k6_block}" | grep -Fq "/scripts/onboarding_capacity.js" \
    || fail "k6 service must invoke deploy/k6/onboarding_capacity.js"
  printf '%s\n' "${k6_block}" | grep -Fq "/scripts/wait_and_run.sh" \
    || fail "k6 service must invoke deploy/k6/wait_and_run.sh before k6 run"
  printf '%s\n' "${k6_block}" | grep -Fq 'LEWO_K6_READY_TIMEOUT_SEC: ${LEWO_K6_READY_TIMEOUT_SEC:-90}' \
    || fail "k6 must bound LEWO_K6_READY_TIMEOUT_SEC (default 90s)"
  printf '%s\n' "${k6_block}" | grep -Fq 'entrypoint: ["/bin/sh", "/scripts/wait_and_run.sh"]' \
    || fail "k6 entrypoint must run wait_and_run.sh so compose run cannot skip the readiness gate"
  printf '%s\n' "${k6_block}" | grep -Eq "^[[:space:]]+app:[[:space:]]*$" \
    || fail "k6 must depend on the local app service"
  if printf '%s\n' "${k6_block}" | grep -Eq "condition:[[:space:]]*service_healthy"; then
    fail "k6 must not require app service_healthy; the distroless app image has no healthcheck probe"
  fi
  printf '%s\n' "${k6_block}" | grep -Eq "condition:[[:space:]]*service_started" \
    || fail "k6 must depend on app service_started so the Compose network name exists before the HTTP wait"
  assert_readiness_gate
  require_cmd python3
  if probe_app_ready 1 "http://127.0.0.1:1" >/dev/null 2>&1; then
    fail "readiness wait must fail closed when /live and /ready are unreachable"
  fi
  pass "readiness wait fails closed when the application is unreachable"
  if printf '%s\n' "${k6_block}" | grep -Eq -- '--http-debug'; then
    fail "k6 service must not pass --http-debug"
  fi
  printf '%s\n' "${k6_block}" | grep -Fq "LEWO_K6_BASE_URL: \${LEWO_K6_BASE_URL:-http://app:8080}" \
    || fail "k6 must default LEWO_K6_BASE_URL to http://app:8080 on the Compose network"
  printf '%s\n' "${k6_block}" | grep -Fq 'LEWO_K6_BEARER_TOKENS_FILE: ${LEWO_K6_BEARER_TOKENS_FILE:+/run/lewo/k6/tokens}' \
    || fail "k6 must remap LEWO_K6_BEARER_TOKENS_FILE to /run/lewo/k6/tokens"
  printf '%s\n' "${k6_block}" | grep -Fq "/run/lewo/k6/tokens:ro" \
    || fail "k6 must bind-mount bearer tokens read-only at /run/lewo/k6/tokens"
  printf '%s\n' "${k6_block}" | grep -Fq "/run/lewo/k6/outgoing" \
    || fail "k6 must mount a summary destination at /run/lewo/k6/outgoing"
  if printf '%s\n' "${k6_block}" | grep -Eq "/run/lewo/k6/outgoing[^[:space:]]*:ro"; then
    fail "k6 summary destination must not be read-only"
  fi
  printf '%s\n' "${k6_block}" | grep -Fq 'LEWO_K6_SUMMARY_PATH: ${LEWO_K6_SUMMARY_DIR:+/run/lewo/k6/outgoing/k6-summary.json}' \
    || fail "k6 must remap LEWO_K6_SUMMARY_DIR onto /run/lewo/k6/outgoing/k6-summary.json"
  if printf '%s\n' "${k6_block}" | grep -Eq "grafana/k6:.*-with-browser"; then
    fail "k6 load profile must use the HTTP image, not the browser variant"
  fi
  pass "compose load profile pins k6 2.1.0 and invokes onboarding_capacity.js against app"
}

check_vocabulary_topology() {
  require_file "${VOCABULARY_SCENARIO_FILE}" "k6 vocabulary capacity scenario"
  require_file "${VOCABULARY_COMPOSE_FILE}" "k6 vocabulary compose override"
  grep -Fq "export const CONCURRENT_USERS = ${CONCURRENT_SESSIONS};" "${VOCABULARY_SCENARIO_FILE}" \
    || fail "vocabulary scenario must declare ${CONCURRENT_SESSIONS} concurrent users"
  grep -Fq 'LEWO_K6_SCENARIO: vocabulary' "${VOCABULARY_COMPOSE_FILE}" \
    || fail "vocabulary override must select the vocabulary scenario"
  if grep -Eq '^[[:space:]]*entrypoint:' "${VOCABULARY_COMPOSE_FILE}"; then
    fail "vocabulary override must keep the wait_and_run.sh readiness entrypoint"
  fi
  grep -Fq 'vocabulary) scenario=/scripts/vocabulary_capacity.js ;;' "${WAIT_SCRIPT}" \
    || fail "wait_and_run.sh must map the vocabulary scenario after readiness"
  pass "vocabulary override runs vocabulary_capacity.js behind the readiness gate"
}

require_runtime_tokens() {
  require_cmd python3
  count_distinct_tokens >/dev/null
  pass "supplied ${CONCURRENT_SESSIONS} distinct bearer tokens without logging them"
}

run_load_profile() {
  require_cmd docker
  docker compose version >/dev/null 2>&1 || fail "docker compose v2 is required"
  require_cmd python3
  require_runtime_tokens

  compose up -d
  wait_for_app_ready "${READY_TIMEOUT_SEC}" "${READY_BASE_URL}"
  pass "application /live and /ready returned HTTP 200 before k6"

  if [[ -t 0 ]]; then
    compose --profile load run --rm k6
  else
    compose --profile load run --rm -T k6
  fi
}

check_topology
if [[ "${scenario}" == "vocabulary" ]]; then
  check_vocabulary_topology
  if [[ "${mode}" == "run" && "${LEWO_VOCABULARY_ENABLED:-}" != "true" ]]; then
    fail "the vocabulary scenario needs LEWO_VOCABULARY_ENABLED=true"
  fi
fi

case "${mode}" in
  topology)
    pass "topology-only checks complete"
    ;;
  run)
    run_load_profile
    pass "k6 load profile completed against the local topology"
    ;;
  *)
    fail "internal: unknown mode ${mode}"
    ;;
esac
