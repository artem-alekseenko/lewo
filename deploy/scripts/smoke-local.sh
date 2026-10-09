#!/usr/bin/env bash
# Local Compose smoke for language-profile onboarding (T287, quickstart §2).
#
# Checks:
#   - /live process health
#   - /ready PostgreSQL and signing-key readiness
#   - application image/process runs as numeric non-root user 65532
#   - migrate one-shot completes before the app starts
#   - catalogue-import runs after migrate and before the app
#   - onboarding feature seed migration 3004 is present
#
# Secrets, tokens, and interpolated Compose config are never printed.

set -euo pipefail

usage() {
  cat <<'EOF'
Usage:
  deploy/scripts/smoke-local.sh
      Topology checks plus runtime probes of the local Compose stack.
  deploy/scripts/smoke-local.sh --topology-only
      Repository topology checks only (compose, Containerfile, feature seed).
  deploy/scripts/smoke-local.sh --http-only
      Topology checks plus /live and /ready against LEWO_SMOKE_BASE_URL.
  deploy/scripts/smoke-local.sh --up
      Recreate the local Compose volume, docker compose up -d (no --build),
      then full runtime probes. Uses local-smoke public identifiers and
      URL-safe database passwords when operator env is unset. Secrets are
      never printed.

Environment:
  LEWO_SMOKE_BASE_URL   Default http://127.0.0.1:8080
EOF
}

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"
COMPOSE_FILE="${REPO_ROOT}/deploy/compose.yaml"
CONTAINERFILE="${REPO_ROOT}/deploy/Containerfile"
FEATURE_SEED="${REPO_ROOT}/backend/migrations/onboarding/3004_seed_language_profile_onboarding_feature.sql"
FEATURE_KEY="language-profile-onboarding-enabled"
NONROOT_USER="65532:65532"
BASE_URL="${LEWO_SMOKE_BASE_URL:-http://127.0.0.1:8080}"
HTTP_TIMEOUT_SEC="${LEWO_SMOKE_HTTP_TIMEOUT_SEC:-90}"
ONESHOT_TIMEOUT_SEC="${LEWO_SMOKE_ONESHOT_TIMEOUT_SEC:-120}"

mode="full"
do_up=0

while [[ $# -gt 0 ]]; do
  case "$1" in
    --topology-only) mode="topology" ;;
    --http-only) mode="http" ;;
    --up) do_up=1 ;;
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

if [[ "${mode}" == "topology" && "${do_up}" -eq 1 ]]; then
  echo "error: --up cannot be combined with --topology-only" >&2
  exit 2
fi

fail() {
  printf 'smoke-local FAIL: %s\n' "$1" >&2
  exit 1
}

pass() {
  printf 'smoke-local OK: %s\n' "$1"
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

assert_service_user_nonroot() {
  local service="$1"
  local block
  block="$(require_service_block "${service}")"
  printf '%s\n' "${block}" | grep -Eq "^[[:space:]]+user:[[:space:]]*[\"']?${NONROOT_USER}[\"']?[[:space:]]*$" \
    || fail "service '${service}' must set user ${NONROOT_USER}"
}

assert_completed_dependency() {
  local service="$1"
  local dep="$2"
  local block
  block="$(require_service_block "${service}")"
  printf '%s\n' "${block}" | awk -v dep="${dep}" '
    BEGIN { looking = 0; ok = 0 }
    $0 ~ "^[[:space:]]+" dep ":[[:space:]]*$" { looking = 1; next }
    looking && $0 ~ /condition:[[:space:]]*service_completed_successfully/ { ok = 1; exit }
    looking && $0 ~ /condition:/ { exit }
    looking && $0 ~ /^[[:space:]]+[A-Za-z0-9_-]+:/ { exit }
    END { exit ok ? 0 : 1 }
  ' || fail "service '${service}' must depend on '${dep}' with service_completed_successfully"
}

assert_entrypoint() {
  local service="$1"
  local expected="$2"
  local block
  block="$(require_service_block "${service}")"
  printf '%s\n' "${block}" | grep -Fq "${expected}" \
    || fail "service '${service}' must invoke ${expected}"
}

assert_no_migrate_entrypoint() {
  local block
  block="$(require_service_block "app")"
  if printf '%s\n' "${block}" | grep -Eq '^[[:space:]]+entrypoint:[[:space:]]*\[.*/app/migrate'; then
    fail "app must not migrate on startup; migrate is a one-shot"
  fi
}

check_topology() {
  require_file "${COMPOSE_FILE}" "compose topology"
  require_file "${CONTAINERFILE}" "application Containerfile"
  require_file "${FEATURE_SEED}" "onboarding feature seed migration"

  grep -Eq '^USER[[:space:]]+65532:65532[[:space:]]*$' "${CONTAINERFILE}" \
    || fail "Containerfile production stage must use USER 65532:65532"
  if grep -Eq '^USER[[:space:]]+(0|root)([[:space:]]|:|$)' "${CONTAINERFILE}"; then
    fail "Containerfile must not set USER root"
  fi
  pass "application image is numeric non-root (${NONROOT_USER})"

  grep -F "${FEATURE_KEY}" "${FEATURE_SEED}" >/dev/null \
    || fail "feature seed must name ${FEATURE_KEY}"
  pass "onboarding feature seed migration 3004 is present"

  assert_service_user_nonroot "app"
  assert_service_user_nonroot "migrate"
  assert_service_user_nonroot "catalogue-import"

  assert_entrypoint "migrate" "/app/migrate"
  assert_entrypoint "catalogue-import" "/app/import_catalogue"
  assert_no_migrate_entrypoint

  assert_completed_dependency "app" "migrate"
  assert_completed_dependency "catalogue-import" "migrate"
  assert_completed_dependency "app" "catalogue-import"
  pass "migrate completes before app; catalogue-import is between migrate and app"
}

compose() {
  docker compose -f "${COMPOSE_FILE}" "$@"
}

# deploy/compose.yaml fail-closes interpolation when runtime env is missing.
# T297's trusted command is exactly `bash deploy/scripts/smoke-local.sh --up`,
# so local-smoke defaults are applied here when the operator did not export
# values. Database passwords are URL-safe. HMAC files are world-readable so
# container uid 65532 can read the bind mount. Values are never printed.
prepare_local_runtime_env() {
  export VITE_FIREBASE_API_KEY="${VITE_FIREBASE_API_KEY:-lewo-local-smoke-public-api-key}"
  export VITE_FIREBASE_AUTH_DOMAIN="${VITE_FIREBASE_AUTH_DOMAIN:-lewo-local-smoke.firebaseapp.com}"
  export VITE_FIREBASE_PROJECT_ID="${VITE_FIREBASE_PROJECT_ID:-lewo-local-smoke}"
  export VITE_FIREBASE_APP_ID="${VITE_FIREBASE_APP_ID:-1:0:web:lewolocalsmoke}"
  export LEWO_FIREBASE_PROJECT_ID="${LEWO_FIREBASE_PROJECT_ID:-lewo-local-smoke}"
  export LEWO_TRUSTED_PROXY_PEER="${LEWO_TRUSTED_PROXY_PEER:-127.0.0.1}"
  export LEWO_POSTGRES_PASSWORD="${LEWO_POSTGRES_PASSWORD:-lewoLocalSmokeMigrate1}"
  export LEWO_IDENTITY_ACCESS_PASSWORD="${LEWO_IDENTITY_ACCESS_PASSWORD:-lewoLocalSmokeIdentity1}"
  export LEWO_LANGUAGE_PROFILE_PASSWORD="${LEWO_LANGUAGE_PROFILE_PASSWORD:-lewoLocalSmokeProfile1}"
  export LEWO_ONBOARDING_PASSWORD="${LEWO_ONBOARDING_PASSWORD:-lewoLocalSmokeOnboarding1}"
  export LEWO_CATALOGUE_PUBLISH_PASSWORD="${LEWO_CATALOGUE_PUBLISH_PASSWORD:-lewoLocalSmokeCatalogue1}"
  export LEWO_ACCOUNT_POLICY_PASSWORD="${LEWO_ACCOUNT_POLICY_PASSWORD:-lewoLocalSmokeAccountPolicy1}"
  export LEWO_ACCOUNT_POLICY_ADMIN_PASSWORD="${LEWO_ACCOUNT_POLICY_ADMIN_PASSWORD:-lewoLocalSmokeAccountAdmin1}"

  if [[ -z "${LEWO_KEY_MATERIAL_DIR:-}" ]]; then
    local key_dir
    key_dir="$(mktemp -d "${TMPDIR:-/tmp}/lewo-local-smoke-keys.XXXXXX")"
    chmod 0755 "${key_dir}"
    local name
    for name in deleted-identity.hmac operation-digest.hmac event-digest.hmac timing-anchor.hmac; do
      head -c 32 /dev/urandom > "${key_dir}/${name}"
      chmod 0644 "${key_dir}/${name}"
    done
    export LEWO_KEY_MATERIAL_DIR="${key_dir}"
  fi
}

require_cmd() {
  local name="$1"
  command -v "${name}" >/dev/null 2>&1 || fail "${name} is required for runtime smoke"
}

container_id() {
  local service="$1"
  compose ps -a -q "${service}" | awk 'NR==1 { print; exit }'
}

inspect_fmt() {
  local cid="$1"
  local fmt="$2"
  docker inspect --format "${fmt}" "${cid}"
}

rfc3339_le() {
  python3 - "$1" "$2" <<'PY'
import sys
from datetime import datetime

def parse(value: str) -> datetime:
    text = value.strip()
    if text.endswith("Z"):
        text = text[:-1] + "+00:00"
    return datetime.fromisoformat(text)

left, right = sys.argv[1], sys.argv[2]
sys.exit(0 if parse(left) <= parse(right) else 1)
PY
}

wait_oneshot_exit() {
  local service="$1"
  local waited=0
  local cid=""
  local status=""
  local exit_code=""

  while [[ "${waited}" -lt "${ONESHOT_TIMEOUT_SEC}" ]]; do
    cid="$(container_id "${service}")"
    if [[ -n "${cid}" ]]; then
      status="$(inspect_fmt "${cid}" '{{.State.Status}}')"
      exit_code="$(inspect_fmt "${cid}" '{{.State.ExitCode}}')"
      if [[ "${status}" == "exited" ]]; then
        [[ "${exit_code}" == "0" ]] || fail "${service} exited ${exit_code}"
        return 0
      fi
    fi
    sleep 1
    waited=$((waited + 1))
  done
  fail "${service} did not exit successfully within ${ONESHOT_TIMEOUT_SEC}s"
}

probe_http() {
  local path="$1"
  local expected="$2"
  local url="${BASE_URL}${path}"
  python3 - "${url}" "${expected}" "${HTTP_TIMEOUT_SEC}" <<'PY'
import json
import sys
import time
import urllib.error
import urllib.request

url, expected, timeout_s = sys.argv[1], sys.argv[2], int(sys.argv[3])
deadline = time.monotonic() + timeout_s
last_error = "unreachable"

class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None

opener = urllib.request.build_opener(NoRedirect)

while time.monotonic() < deadline:
    try:
        with opener.open(url, timeout=5) as response:
            status = getattr(response, "status", response.getcode())
            body = json.loads(response.read().decode("utf-8"))
            reason = body.get("reason")
            if status == 200 and body.get("status") == expected:
                sys.exit(0)
            last_error = f"http {status} status={body.get('status')!r}"
            if reason:
                last_error += f" reason={reason!r}"
    except urllib.error.HTTPError as exc:
        try:
            payload = json.loads(exc.read().decode("utf-8"))
            last_error = f"http {exc.code} status={payload.get('status')!r}"
            if payload.get("reason"):
                last_error += f" reason={payload['reason']!r}"
        except Exception:
            last_error = f"http {exc.code}"
    except Exception as exc:
        last_error = str(exc)
    time.sleep(1)

print(last_error, file=sys.stderr)
sys.exit(1)
PY
}

assert_container_nonroot() {
  local service="$1"
  local cid="$2"
  local user pid uid=""
  user="$(inspect_fmt "${cid}" '{{.Config.User}}')"
  case "${user}" in
    "${NONROOT_USER}" | "65532") ;;
    "" | "0" | "0:0" | "root" | "root:root")
      fail "${service} user must be ${NONROOT_USER}, got '${user}'"
      ;;
    *)
      fail "${service} user must be ${NONROOT_USER}, got '${user}'"
      ;;
  esac

  pid="$(inspect_fmt "${cid}" '{{.State.Pid}}')"
  if [[ -n "${pid}" && "${pid}" != "0" && -r "/proc/${pid}/status" ]]; then
    uid="$(awk '/^Uid:/{ print $2; exit }' "/proc/${pid}/status")"
    [[ "${uid}" == "65532" ]] || fail "${service} process uid must be 65532, got '${uid}'"
  fi
  pass "${service} runs as non-root ${user}"
}

check_http() {
  probe_http "/live" "live" || fail "/live is not healthy at ${BASE_URL}/live"
  pass "/live reports process health"
  probe_http "/ready" "ready" || fail "/ready is not ready at ${BASE_URL}/ready"
  pass "/ready reports PostgreSQL and signing-key readiness"
}

check_runtime_docker() {
  require_cmd docker
  docker compose version >/dev/null 2>&1 || fail "docker compose v2 is required"

  prepare_local_runtime_env

  if [[ "${do_up}" -eq 1 ]]; then
    # Recreate the local smoke volume so leftover postgres data cannot keep a
    # previous password and block login-roles / migrate.
    compose down --volumes --remove-orphans
    compose up -d
  fi

  wait_oneshot_exit "migrate"
  wait_oneshot_exit "catalogue-import"

  local migrate_id import_id app_id
  migrate_id="$(container_id migrate)"
  import_id="$(container_id catalogue-import)"
  app_id="$(container_id app)"
  [[ -n "${app_id}" ]] || fail "app container is not present"

  local migrate_finished import_started import_finished app_started
  migrate_finished="$(inspect_fmt "${migrate_id}" '{{.State.FinishedAt}}')"
  import_started="$(inspect_fmt "${import_id}" '{{.State.StartedAt}}')"
  import_finished="$(inspect_fmt "${import_id}" '{{.State.FinishedAt}}')"
  app_started="$(inspect_fmt "${app_id}" '{{.State.StartedAt}}')"

  rfc3339_le "${migrate_finished}" "${import_started}" \
    || fail "catalogue-import started before migrate finished"
  rfc3339_le "${import_finished}" "${app_started}" \
    || fail "app started before catalogue-import finished"
  rfc3339_le "${migrate_finished}" "${app_started}" \
    || fail "app started before migrate finished"
  pass "runtime order: migrate -> catalogue-import -> app"

  assert_container_nonroot "app" "${app_id}"

  local seed_row feature_row
  seed_row="$(compose exec -T postgres \
    psql -U lewo_migrate -d lewo -tAc \
    "SELECT 1 FROM public._sqlx_migrations WHERE version = 3004")"
  [[ "${seed_row}" == "1" ]] || fail "applied ledger does not include feature seed 3004"

  feature_row="$(compose exec -T postgres \
    psql -U lewo_migrate -d lewo -tAc \
    "SELECT 1 FROM onboarding.onboarding_feature_configurations WHERE feature_key = '${FEATURE_KEY}' AND enabled = true AND default_behavior = 'guided'")"
  [[ "${feature_row}" == "1" ]] || fail "onboarding feature seed row ${FEATURE_KEY} is missing"
  pass "applied onboarding feature seed 3004 (${FEATURE_KEY}) is present"
}

main() {
  check_topology

  case "${mode}" in
    topology)
      pass "topology-only checks complete"
      ;;
    http)
      require_cmd python3
      check_http
      ;;
    full)
      require_cmd python3
      check_runtime_docker
      check_http
      ;;
    *)
      fail "internal: unknown mode ${mode}"
      ;;
  esac

  pass "local smoke checks complete"
}

if [[ "${BASH_SOURCE[0]}" == "${0}" ]]; then
  main
fi
