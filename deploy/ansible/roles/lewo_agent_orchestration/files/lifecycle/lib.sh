#!/usr/bin/env bash
# Shared helpers for LEWO lifecycle scripts (TA013.3).
# Secrets must never appear in argv echoes or normal logs.

set -euo pipefail

LEWO_BASE="${LEWO_BASE:-/var/lib/lewo-agent-orchestration}"
LEWO_RELEASE_ROOT="${LEWO_RELEASE_ROOT:-/opt/lewo-agent-orchestration}"
LEWO_STATE_DIR="${LEWO_STATE_DIR:-${LEWO_BASE}/lifecycle}"
LEWO_LOCK_PATH="${LEWO_LOCK_PATH:-/run/lewo-agent-orchestration/maintenance.lock}"
LEWO_LIFECYCLE_LIB="${LEWO_LIFECYCLE_LIB:-/usr/local/lib/lewo-agent-orchestration/lifecycle}"
LEWO_TEMPORAL_RUNTIME_IMAGES_ENV="${LEWO_TEMPORAL_RUNTIME_IMAGES_ENV:-${LEWO_BASE}/temporal/runtime-images.env}"
LEWO_TEMPORAL_COMPOSE="${LEWO_TEMPORAL_COMPOSE:-${LEWO_BASE}/temporal/docker-compose.yml}"
LEWO_TEMPORAL_COMPOSE_PROJECT="${LEWO_TEMPORAL_COMPOSE_PROJECT:-lewo-agent-orchestration-prod}"

# Canonical Compose invocation: always --env-file runtime-images.env + -f + -p.
# Do not depend on caller PWD. Do not rely on a .env copy.
lewo_compose() {
  local env_file="${LEWO_TEMPORAL_RUNTIME_IMAGES_ENV}"
  local compose_file="${LEWO_TEMPORAL_COMPOSE}"
  local project="${LEWO_TEMPORAL_COMPOSE_PROJECT}"
  [[ -f "$env_file" ]] || die "runtime-images.env missing: $env_file"
  [[ -f "$compose_file" ]] || die "compose file missing: $compose_file"
  docker compose --env-file "$env_file" -f "$compose_file" -p "$project" "$@"
}

log() { printf '%s %s\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "$*" >&2; }
die() { log "ERROR: $*"; exit 1; }

require_cmd() {
  command -v "$1" >/dev/null 2>&1 || die "missing required command: $1"
}

boot_id() {
  cat /proc/sys/kernel/random/boot_id
}

# Read a secret from a file path; never print contents.
read_secret_file() {
  local path="$1"
  [[ -n "$path" && -f "$path" ]] || die "secret file missing: ${path:-<empty>}"
  local mode
  mode="$(stat -c '%a' "$path")"
  [[ "$mode" == "400" || "$mode" == "600" || "$mode" == "440" || "$mode" == "640" ]] \
    || die "insecure secret file mode $mode for $path"
  cat "$path"
}

lifecycle_cli() {
  local node_bin="${LEWO_NODE_BIN:-${LEWO_RELEASE_ROOT}/tools/node-v${LEWO_NODE_VERSION:-26.13.1}/bin/node}"
  local cli="${LEWO_LIFECYCLE_CLI:-${LEWO_LIFECYCLE_LIB}/lifecycle-cli.cjs}"
  [[ -x "$node_bin" && -f "$cli" ]] || return 1
  "$node_bin" "$cli" "$@"
}

acquire_lock() {
  local op="$1"
  local holder="${2:-lewo-lifecycle}"
  mkdir -p "$(dirname "$LEWO_LOCK_PATH")"
  if lifecycle_cli lock-acquire --lock "$LEWO_LOCK_PATH" --operation "$op" --holder "$holder"; then
    return 0
  fi
  # Production NEVER falls back to rm -f / O_EXCL-only helper without typed CLI.
  if ! lifecycle_cli lock-fallback-allowed \
      --runtime-mode "${LEWO_RUNTIME_MODE:-production}" \
      --allow-fallback "${LEWO_LIFECYCLE_ALLOW_LOCK_FALLBACK:-false}"; then
    die "failed to acquire maintenance lock for $op (typed CLI required in production)"
  fi
  local payload
  payload="$(printf '{"schemaVersion":"lewo-maintenance-lock/v2","holderKind":"process","bootId":"%s","pid":%s,"startedAtUtc":"%s","operation":"%s","holder":"%s"}\n' \
    "$(boot_id)" "$$" "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "$op" "$holder")"
  if ! (set -C; umask 022; printf '%s' "$payload" >"$LEWO_LOCK_PATH"); then
    die "maintenance lock held (fallback acquire failed)"
  fi
}

release_lock() {
  if lifecycle_cli lock-release --lock "$LEWO_LOCK_PATH" --pid "$$"; then
    return 0
  fi
  if ! lifecycle_cli lock-fallback-allowed \
      --runtime-mode "${LEWO_RUNTIME_MODE:-production}" \
      --allow-fallback "${LEWO_LIFECYCLE_ALLOW_LOCK_FALLBACK:-false}"; then
    die "failed to release maintenance lock (typed CLI required in production)"
  fi
  # Non-production render/test only — never reachable for production destructive ops.
  rm -f "$LEWO_LOCK_PATH"
}

services_enabled() {
  [[ "${LEWO_ENABLE_SERVICES:-false}" == "true" || "${LEWO_ENABLE_SERVICES:-0}" == "1" ]]
}

systemctl_safe() {
  if command -v systemctl >/dev/null 2>&1; then
    systemctl "$@"
  else
    log "systemctl unavailable; skipped: systemctl $*"
    return 0
  fi
}

# Capture prior-active state, stop, wait bounded, PROVE stopped. Fail closed.
quiesce_unit_fail_closed() {
  local unit="$1"
  local deadline="${2:-60}"
  local was_active=0
  if systemctl_safe is-active --quiet "$unit" 2>/dev/null; then
    was_active=1
  fi
  # Record for caller via global name if provided
  if [[ -n "${3:-}" ]]; then
    printf '%s' "$was_active" >"$3"
  fi
  systemctl_safe stop "$unit" || log "systemctl stop $unit returned non-zero; proving inactive"
  local i
  for i in $(seq 1 "$deadline"); do
    if ! systemctl_safe is-active --quiet "$unit" 2>/dev/null; then
      return 0
    fi
    sleep 1
  done
  if systemctl_safe is-active --quiet "$unit" 2>/dev/null; then
    die "quiesce fail-closed: $unit still active after ${deadline}s"
  fi
}

quiesce_workers() {
  log "quiescing Workers (lewo-agent-orchestration.target)"
  quiesce_unit_fail_closed lewo-agent-orchestration.target \
    "${LEWO_QUIESCE_DEADLINE_SEC:-60}" \
    "${LEWO_QUIESCE_WORKERS_STATE_FILE:-}"
}

quiesce_temporal() {
  log "quiescing Temporal server"
  quiesce_unit_fail_closed lewo-temporal-server.service \
    "${LEWO_QUIESCE_DEADLINE_SEC:-60}" \
    "${LEWO_QUIESCE_TEMPORAL_STATE_FILE:-}"
}

# Restore only services that were active before backup/maintenance.
restart_prior_active() {
  local workers_were_active="${1:-0}"
  local temporal_was_active="${2:-0}"
  if ! services_enabled; then
    log "LEWO_ENABLE_SERVICES!=true; not restarting workloads"
    return 0
  fi
  if [[ "$temporal_was_active" -eq 1 ]]; then
    log "restoring Temporal (was active)"
    systemctl_safe start lewo-temporal-ready.target
  else
    log "Temporal was inactive before quiesce; not starting"
  fi
  if [[ "$workers_were_active" -eq 1 ]]; then
    log "restoring Workers (were active)"
    systemctl_safe start lewo-agent-orchestration.target
  else
    log "Workers were inactive before quiesce; not starting"
  fi
}

# Back-compat name used by backup.sh
restart_after_backup() {
  restart_prior_active "${WORKERS_WERE_ACTIVE:-0}" "${TEMPORAL_WAS_ACTIVE:-0}"
}

sha256_file() {
  sha256sum "$1" | awk '{print $1}'
}

# Structured poller presence via lifecycle CLI (same parser for deploy/rollback/probe).
# Exit 0 = at least one matching poller; non-zero = unavailable / fail closed.
task_queue_has_matching_poller() {
  local describe_out="$1"
  local node_bin="${LEWO_NODE_BIN:-${LEWO_RELEASE_ROOT}/tools/node-v${LEWO_NODE_VERSION:-26.13.1}/bin/node}"
  local cli="${LEWO_LIFECYCLE_CLI:-${LEWO_LIFECYCLE_LIB}/lifecycle-cli.cjs}"
  if [[ -x "$node_bin" && -f "$cli" ]]; then
    printf '%s' "$describe_out" | "$node_bin" "$cli" parse-poller-presence
    return $?
  fi
  # Fail closed when CLI unavailable — never fall back to plaintext grep.
  return 2
}

# Verify seven Worker pollers via Temporal task-queue describe (admin mTLS).
# Requires: systemd unit active AND describe succeeded AND poller count > 0.
verify_worker_pollers() {
  local namespace="${LEWO_TEMPORAL_NAMESPACE:-lewo-agent-production}"
  local roles=(orchestration workspace executor validation report-validator reviewer commit)
  local role
  for role in "${roles[@]}"; do
    local queue="lewo-${role}"
    if ! systemctl_safe is-active --quiet "lewo-agent-${role}.service" 2>/dev/null; then
      die "Worker systemd unit inactive for role=$role"
    fi
    if [[ -n "${LEWO_POLLER_PROBE_CMD:-}" ]]; then
      # Test seam: command receives role and must exit 0 when poller present.
      $LEWO_POLLER_PROBE_CMD "$role" || die "Worker poller missing for role=$role"
      continue
    fi
    local out
    if ! out="$(lewo_compose --profile admin run --rm --entrypoint temporal \
      -v "${LEWO_BASE}/tls:/run/lewo-tls:ro" \
      admin-tools \
      task-queue describe \
      --task-queue "$queue" \
      --namespace "$namespace" \
      --address temporal:7233 \
      --tls-ca-path /run/lewo-tls/ca.pem \
      --tls-cert-path /run/lewo-tls/clients/admin/cert.pem \
      --tls-key-path /run/lewo-tls/clients/admin/key.pem \
      --tls-server-name temporal-frontend \
      --output json 2>&1)"; then
      die "task-queue describe failed for $queue"
    fi
    task_queue_has_matching_poller "$out" || die "no structured poller evidence for queue=$queue"
  done
}

# Exact Model B Temporal PostgreSQL reconstruction (fresh databases, not overlay).
# Database names are a fixed allowlist — never interpolated from operator input.
# Role/password authority remains Ansible/Vault-provisioned (outside backup).
#
# Prerequisites (caller must prove):
#   - Workers + Temporal server quiesced / stopped
#   - PostgreSQL available with current trusted credentials
#
# Set LEWO_PG_PSQL_DOCKER_CTR to a disposable container name for restore-drill;
# production uses lewo_compose exec against the Temporal postgres service.
lewo_restore_temporal_databases_exact() {
  local dump_temporal="$1"
  local dump_visibility="$2"
  [[ -f "$dump_temporal" ]] || die "temporal dump missing: $dump_temporal"
  [[ -f "$dump_visibility" ]] || die "temporal_visibility dump missing: $dump_visibility"

  local -a allowlist=(temporal temporal_visibility)
  log "proving database replacement is bounded to exactly: temporal, temporal_visibility"
  for db in "${allowlist[@]}"; do
    case "$db" in
      temporal|temporal_visibility) ;;
      *) die "refusing unvalidated database name: $db" ;;
    esac
  done

  local ctr="${LEWO_PG_PSQL_DOCKER_CTR:-}"
  drop_create_one() {
    local db="$1"
    if [[ -n "$ctr" ]]; then
      docker exec "$ctr" psql -U temporal -d postgres -v ON_ERROR_STOP=1 -c \
        "DROP DATABASE IF EXISTS ${db} WITH (FORCE);" >/dev/null \
        || die "DROP DATABASE failed for ${db}"
      docker exec "$ctr" psql -U temporal -d postgres -v ON_ERROR_STOP=1 -c \
        "CREATE DATABASE ${db};" >/dev/null \
        || die "CREATE DATABASE failed for ${db}"
    else
      lewo_compose exec -T postgres \
        psql -U temporal -d postgres -v ON_ERROR_STOP=1 -c \
        "DROP DATABASE IF EXISTS ${db} WITH (FORCE);" >/dev/null \
        || die "DROP DATABASE failed for ${db}"
      lewo_compose exec -T postgres \
        psql -U temporal -d postgres -v ON_ERROR_STOP=1 -c \
        "CREATE DATABASE ${db};" >/dev/null \
        || die "CREATE DATABASE failed for ${db}"
    fi
  }

  for db in "${allowlist[@]}"; do
    log "fresh reconstruct: DROP+CREATE ${db}"
    drop_create_one "$db"
  done

  log "restoring temporal.sql with ON_ERROR_STOP=1"
  if [[ -n "$ctr" ]]; then
    docker exec -i "$ctr" psql -U temporal -d temporal -v ON_ERROR_STOP=1 \
      <"$dump_temporal" \
      || die "psql restore failed for temporal (ON_ERROR_STOP)"
  else
    lewo_compose exec -T postgres \
      psql -U temporal -d temporal -v ON_ERROR_STOP=1 <"$dump_temporal" \
      || die "psql restore failed for temporal (ON_ERROR_STOP)"
  fi

  log "restoring temporal_visibility.sql with ON_ERROR_STOP=1"
  if [[ -n "$ctr" ]]; then
    docker exec -i "$ctr" psql -U temporal -d temporal_visibility -v ON_ERROR_STOP=1 \
      <"$dump_visibility" \
      || die "psql restore failed for temporal_visibility (ON_ERROR_STOP)"
  else
    lewo_compose exec -T postgres \
      psql -U temporal -d temporal_visibility -v ON_ERROR_STOP=1 <"$dump_visibility" \
      || die "psql restore failed for temporal_visibility (ON_ERROR_STOP)"
  fi

  # Prove both DBs exist after reconstruction.
  local listed
  if [[ -n "$ctr" ]]; then
    listed="$(docker exec "$ctr" psql -U temporal -d postgres -v ON_ERROR_STOP=1 -tAc \
      "SELECT datname FROM pg_database WHERE datname IN ('temporal','temporal_visibility') ORDER BY 1")"
  else
    listed="$(lewo_compose exec -T postgres \
      psql -U temporal -d postgres -v ON_ERROR_STOP=1 -tAc \
      "SELECT datname FROM pg_database WHERE datname IN ('temporal','temporal_visibility') ORDER BY 1")"
  fi
  echo "$listed" | tr -d ' ' | grep -qx 'temporal' \
    || die "temporal database missing after exact restore"
  echo "$listed" | tr -d ' ' | grep -q 'temporal_visibility' \
    || die "temporal_visibility database missing after exact restore"
}
