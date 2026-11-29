#!/usr/bin/env bash
# LEWO encrypted off-host backup (TA013.3).
# Fail-closed: no success marker until staging + manifest + restic upload + check.
#
# Consistency boundary: Workers and Temporal server quiesced; Temporal database
# dumps via pg_dump (Model B: schema/data only — role/password authority stays
# with Ansible, not backup).

set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=lib.sh
source "${SCRIPT_DIR}/lib.sh"

BACKUP_CONF_DIR="${LEWO_BACKUP_CONF_DIR:-/etc/lewo-agent-orchestration/backup}"
RESTIC_BIN="${LEWO_RESTIC_BIN:-${LEWO_RELEASE_ROOT}/tools/restic}"
STAGE_ROOT="${LEWO_BACKUP_STAGE:-${LEWO_STATE_DIR}/backup-staging}"
SUCCESS_DIR="${LEWO_BACKUP_SUCCESS_DIR:-${LEWO_STATE_DIR}/backup-success}"
ATTEMPT_DIR="${LEWO_BACKUP_ATTEMPT_DIR:-${LEWO_STATE_DIR}/backup-attempts}"
COMPOSE_FILE="${LEWO_TEMPORAL_COMPOSE}"
COMPOSE_PROJECT="${LEWO_TEMPORAL_COMPOSE_PROJECT}"

config_fail_closed() {
  [[ "${LEWO_BACKUP_ENABLED:-false}" == "true" ]] || die "backup not enabled (LEWO_BACKUP_ENABLED)"
  [[ -n "${RESTIC_REPOSITORY_FILE:-}" && -f "${RESTIC_REPOSITORY_FILE}" ]] \
    || die "RESTIC_REPOSITORY_FILE missing; off-host authority unconfigured"
  [[ -n "${RESTIC_PASSWORD_FILE:-}" && -f "${RESTIC_PASSWORD_FILE}" ]] \
    || die "RESTIC_PASSWORD_FILE missing"
  [[ -x "$RESTIC_BIN" ]] || die "restic binary missing/not executable: $RESTIC_BIN"
  [[ -f "${BACKUP_CONF_DIR}/enabled" ]] || die "backup conf enabled marker missing"
}

write_attempt() {
  local result="$1"
  local code="$2"
  local reason="$3"
  mkdir -p "$ATTEMPT_DIR"
  local finished
  finished="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
  cat >"${ATTEMPT_DIR}/last-attempt.json.tmp" <<EOF
{
  "startedAtUtc": "${BACKUP_STARTED_AT}",
  "finishedAtUtc": "${finished}",
  "result": "${result}",
  "code": "${code}",
  "reason": "${reason}"
}
EOF
  mv -f "${ATTEMPT_DIR}/last-attempt.json.tmp" "${ATTEMPT_DIR}/last-attempt.json"
}

if [[ "${1:-}" == "--dry-run-config-check" ]]; then
  if [[ "${LEWO_BACKUP_ENABLED:-false}" != "true" ]]; then
    echo "config_check=fail_closed reason=backup_disabled"
    exit 2
  fi
  if [[ -z "${RESTIC_REPOSITORY_FILE:-}" || ! -f "${RESTIC_REPOSITORY_FILE:-}" ]]; then
    echo "config_check=fail_closed reason=missing_repository"
    exit 2
  fi
  if [[ -z "${RESTIC_PASSWORD_FILE:-}" || ! -f "${RESTIC_PASSWORD_FILE:-}" ]]; then
    echo "config_check=fail_closed reason=missing_password"
    exit 2
  fi
  echo "config_check=ok"
  exit 0
fi

BACKUP_STARTED_AT="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
config_fail_closed
acquire_lock backup "backup.sh"

WORKERS_WERE_ACTIVE=0
TEMPORAL_WAS_ACTIVE=0
if systemctl_safe is-active --quiet lewo-agent-orchestration.target 2>/dev/null; then
  WORKERS_WERE_ACTIVE=1
fi
if systemctl_safe is-active --quiet lewo-temporal-server.service 2>/dev/null; then
  TEMPORAL_WAS_ACTIVE=1
fi

on_fail() {
  local rc=$?
  write_attempt "failure" "backup_failed" "exit_${rc}"
  log "backup failed; restoring prior-active services only"
  restart_prior_active "$WORKERS_WERE_ACTIVE" "$TEMPORAL_WAS_ACTIVE" || true
  release_lock
  exit "$rc"
}
trap on_fail EXIT

BACKUP_ID="lewo-$(date -u +%Y%m%dT%H%M%SZ)-$(head -c 8 /dev/urandom | xxd -p)"
STAGE="${STAGE_ROOT}/${BACKUP_ID}"
rm -rf "$STAGE"
mkdir -p "$STAGE"/{temporal,filesystem/cap,git,deployment}

quiesce_workers
quiesce_temporal

log "creating Temporal database dumps (Model B: schema/data only; no global roles/passwords)"
mkdir -p "$STAGE/temporal"
for db in temporal temporal_visibility; do
  lewo_compose exec -T postgres \
    pg_dump -U temporal -d "$db" --clean --if-exists --no-owner --no-acl \
    >"$STAGE/temporal/${db}.sql" \
    || die "pg_dump failed for $db"
  [[ -s "$STAGE/temporal/${db}.sql" ]] || die "empty dump for $db"
done

printf '%s\n' \
  "{" \
  "  \"consistencyBoundary\": \"workers-and-temporal-quiesced\"," \
  "  \"databases\": [\"temporal\", \"temporal_visibility\"]," \
  "  \"format\": \"pg_dump_databases\"," \
  "  \"includesGlobalRoles\": false," \
  "  \"roleAuthority\": \"ansible-provisioned\"," \
  "  \"createdAtUtc\": \"$(date -u +%Y-%m-%dT%H:%M:%SZ)\"" \
  "}" >"$STAGE/temporal/cluster-meta.json"

log "staging capability roots as filesystem/cap/<id>/ (no symlink follow)"
CAP_BASE="${LEWO_BASE}/cap"
for cap in artifacts.workspace artifacts.executor artifacts.validation artifacts.reviewer \
  idempotency.workspace idempotency.executor idempotency.validation idempotency.reviewer idempotency.commit \
  idempotency.publisher \
  workspaces workspace-registry workspace-cleanup snapshot-authorizations snapshot-objects \
  executor-attempts reviewer-attempts reviewer-views reviewer-provider-state; do
  src="${CAP_BASE}/${cap}"
  dst="$STAGE/filesystem/cap/${cap}"
  mkdir -p "$dst"
  if [[ -d "$src" ]]; then
    if command -v rsync >/dev/null 2>&1; then
      rsync -a --safe-links "${src}/" "${dst}/"
    else
      tar -C "$src" --exclude='./lost+found' -cf - . | tar -C "$dst" -xf -
    fi
  else
    # Empty marker so required capability class is present
    printf '%s\n' "capability-empty" >"${dst}/.lewo-capability-present"
  fi
done

log "staging Git repository (canonical repository-relative structure)"
REPO_ROOT="${LEWO_REPOSITORY_ROOT:-/srv/lewo-repository}"
[[ -d "$REPO_ROOT/.git" || -f "$REPO_ROOT/HEAD" ]] || die "git repository missing at $REPO_ROOT"
GIT_META="$STAGE/git/repository-meta.json"
if [[ -d "$REPO_ROOT/.git" ]]; then
  printf '%s\n' '{"repositoryType":"non-bare","gitDirRelative":".git"}' >"$GIT_META"
  tar -C "$REPO_ROOT" -cf "$STAGE/git/repository.tar" .git
else
  printf '%s\n' '{"repositoryType":"bare","gitDirRelative":"."}' >"$GIT_META"
  tar -C "$REPO_ROOT" -cf "$STAGE/git/repository.tar" .
fi
# Keep legacy name as hardlink/copy of repository.tar for older restore paths
cp -a "$STAGE/git/repository.tar" "$STAGE/git/git-dir.tar"

CURRENT_SHA="$(readlink -f "${LEWO_RELEASE_ROOT}/current" 2>/dev/null | xargs basename || true)"
[[ "$CURRENT_SHA" =~ ^[0-9a-f]{7,64}$ ]] || die "applicationReleaseSha unresolved"
TARGET_REF="${LEWO_COMMIT_TARGET_REF:-refs/heads/main}"
PINS_FILE="${LEWO_PINS_FILE:-/etc/lewo-agent-orchestration/pins.json}"
PINS_CHECKSUM="unknown"
if [[ -f "$PINS_FILE" ]]; then
  PINS_CHECKSUM="$(sha256_file "$PINS_FILE")"
fi

# Runtime image authority from Compose-consumed env (not ignored side file).
RUNTIME_ENV="${LEWO_BASE}/temporal/runtime-images.env"
SERVER_IMAGE_REF="${LEWO_TEMPORAL_SERVER_IMAGE_REF:-}"
if [[ -z "$SERVER_IMAGE_REF" && -f "$RUNTIME_ENV" ]]; then
  # shellcheck disable=SC1090
  set -a; source "$RUNTIME_ENV"; set +a
  SERVER_IMAGE_REF="${LEWO_TEMPORAL_SERVER_IMAGE_REF:-}"
fi

NODE_BIN="${LEWO_NODE_BIN:-${LEWO_RELEASE_ROOT}/tools/node-v${LEWO_NODE_VERSION:-26.13.1}/bin/node}"
CLI="${LEWO_LIFECYCLE_CLI:-${LEWO_LIFECYCLE_LIB}/lifecycle-cli.cjs}"

cat >"$STAGE/deployment/meta.json" <<EOF
{
  "applicationReleaseSha": "${CURRENT_SHA}",
  "temporalServerVersion": "${LEWO_TEMPORAL_SERVER_VERSION:-}",
  "temporalServerImageRef": "${SERVER_IMAGE_REF}",
  "postgresImage": "${LEWO_POSTGRES_IMAGE:-}",
  "temporalNamespace": "${LEWO_TEMPORAL_NAMESPACE:-lewo-agent-production}",
  "repositoryKey": "${LEWO_REPOSITORY_KEY:-default}",
  "commitTargetRef": "${TARGET_REF}",
  "pinsChecksum": "${PINS_CHECKSUM}",
  "backupId": "${BACKUP_ID}",
  "createdAtUtc": "$(date -u +%Y-%m-%dT%H:%M:%SZ)"
}
EOF

# Durable 30d→37d retention authority ledger (fail closed if corrupt; empty OK).
LEDGER_SRC="${LEWO_STATE_DIR}/retention/scope-retention-authority-ledger.json"
LEDGER_DST="$STAGE/deployment/scope-retention-authority-ledger.json"
if [[ -f "$LEDGER_SRC" ]]; then
  "$NODE_BIN" "$CLI" verify-retention-ledger --ledger "$LEDGER_SRC" \
    || die "scope retention ledger integrity check failed"
  cp -a "$LEDGER_SRC" "$LEDGER_DST"
else
  "$NODE_BIN" "$CLI" write-empty-retention-ledger \
    --namespace "${LEWO_TEMPORAL_NAMESPACE:-lewo-agent-production}" \
    --out "$LEDGER_DST" \
    || die "failed to stage empty retention ledger"
fi

log "building canonical manifest via lifecycle CLI (complete recovery-set required)"
"$NODE_BIN" "$CLI" backup-manifest --stage "$STAGE" --out "$STAGE/MANIFEST.json" \
  || die "manifest generation failed"

"$NODE_BIN" "$CLI" verify-manifest --manifest "$STAGE/MANIFEST.json" --stage-root "$STAGE" \
  || die "manifest byte verification failed before upload"

SUCCESS_MARKER="${SUCCESS_DIR}/last-success.json"
mkdir -p "$SUCCESS_DIR"

export RESTIC_REPOSITORY_FILE RESTIC_PASSWORD_FILE
log "restic backup upload"
"$RESTIC_BIN" backup \
  --no-extra-verify \
  --tag "lewo-agent-orchestration" \
  --tag "backup-id:${BACKUP_ID}" \
  "$STAGE" \
  || die "restic backup failed"

log "restic repository integrity check"
"$RESTIC_BIN" check --read-data-subset="${LEWO_RESTIC_CHECK_SUBSET:-5%}" \
  || die "restic check failed"

cat >"${SUCCESS_MARKER}.tmp" <<EOF
{
  "backupId": "${BACKUP_ID}",
  "createdAtUtc": "$(date -u +%Y-%m-%dT%H:%M:%SZ)",
  "manifestPath": "MANIFEST.json",
  "rpoHours": 24,
  "result": "success"
}
EOF
mv -f "${SUCCESS_MARKER}.tmp" "$SUCCESS_MARKER"
printf '%s\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)" >"${SUCCESS_DIR}/last-success.timestamp"
write_attempt "success" "ok" "backup_complete"
log "backup success: $BACKUP_ID"

restart_prior_active "$WORKERS_WERE_ACTIVE" "$TEMPORAL_WAS_ACTIVE"
rm -rf "$STAGE"
trap - EXIT
release_lock
log "staging cleaned"
