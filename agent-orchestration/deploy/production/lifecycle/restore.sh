#!/usr/bin/env bash
# LEWO restore workflow (TA013.3).
# NEVER part of normal Ansible convergence.
# Default: disposable/staging restore for verification.
# Production destructive restore is a TRUE two-phase transaction:
#   Phase 1: --destructive-production --data-only --restore-operation-id OP
#            restore durable data ONCE; write data-restore evidence; DO NOT start Temporal
#   Ansible: reapply ownership/TLS/secrets; write authority-reapplication.json
#   Phase 2: --destructive-production --resume-after-authority --restore-operation-id OP
#            --authority-evidence-dir DIR
#            NO restic/pg/capability/git data restore — only validate + start
# Destructive production restore NEVER marks restore-drill success.

set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=lib.sh
source "${SCRIPT_DIR}/lib.sh"

RESTIC_BIN="${LEWO_RESTIC_BIN:-${LEWO_RELEASE_ROOT}/tools/restic}"
MODE="staging"
BACKUP_ID=""
STAGE_OUT="${LEWO_RESTORE_STAGE:-${LEWO_STATE_DIR}/restore-staging}"
START_WORKERS=0
AUTHORITY_EVIDENCE_DIR=""
DATA_ONLY=0
RESUME_AFTER_AUTHORITY=0
RESTORE_OPERATION_ID=""
TX_TOKEN=""

CAP_VALIDATOR="${LEWO_CAPABILITY_VALIDATOR:-/usr/local/lib/lewo-agent-orchestration/capability_map_validate.py}"
GIT_VALIDATOR="${LEWO_GIT_VALIDATOR:-/usr/local/lib/lewo-agent-orchestration/git_target_ref_validate.py}"

# Fake-command counters for operational proofs (tests inject wrappers).
: "${LEWO_RESTORE_RESTIC_COUNT_FILE:=}"
: "${LEWO_RESTORE_PG_COUNT_FILE:=}"
: "${LEWO_RESTORE_CAP_COUNT_FILE:=}"
: "${LEWO_RESTORE_GIT_COUNT_FILE:=}"

bump_counter() {
  local f="$1"
  [[ -n "$f" ]] || return 0
  local n=0
  [[ -f "$f" ]] && n="$(cat "$f" 2>/dev/null || echo 0)"
  printf '%s\n' "$((n + 1))" >"$f"
}

usage() {
  cat <<'EOF'
Usage:
  Staging:
    restore.sh --backup-id <id> [--staging-dir DIR]

  Destructive phase 1 (data only):
    restore.sh --backup-id <id> --destructive-production --data-only \
      --restore-operation-id <op>

  Destructive phase 2 (after Ansible authority):
    restore.sh --backup-id <id> --destructive-production --resume-after-authority \
      --restore-operation-id <op> --authority-evidence-dir <dir> [--start-workers]

Ambiguous destructive invocation (neither --data-only nor --resume-after-authority)
is rejected. --authority-reapplied is hard-failed (removed).
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --backup-id) BACKUP_ID="$2"; shift 2 ;;
    --staging-dir) STAGE_OUT="$2"; shift 2 ;;
    --destructive-production) MODE="destructive"; shift ;;
    --data-only) DATA_ONLY=1; shift ;;
    --resume-after-authority) RESUME_AFTER_AUTHORITY=1; shift ;;
    --restore-operation-id) RESTORE_OPERATION_ID="$2"; shift 2 ;;
    --authority-evidence-dir) AUTHORITY_EVIDENCE_DIR="$2"; shift 2 ;;
    --authority-reapplied)
      die "--authority-reapplied removed; production requires playbook-generated --authority-evidence-dir"
      ;;
    --start-workers) START_WORKERS=1; shift ;;
    --tx-token) TX_TOKEN="$2"; shift 2 ;;
    -h|--help) usage; exit 0 ;;
    *) die "unknown arg: $1" ;;
  esac
done

[[ -n "$BACKUP_ID" ]] || die "explicit --backup-id required"

if [[ "$MODE" == "destructive" ]]; then
  [[ "${LEWO_ALLOW_DESTRUCTIVE_RESTORE:-false}" == "true" ]] \
    || die "destructive restore fail-closed: set LEWO_ALLOW_DESTRUCTIVE_RESTORE=true"
  if [[ "$DATA_ONLY" -eq 1 && "$RESUME_AFTER_AUTHORITY" -eq 1 ]]; then
    die "cannot combine --data-only and --resume-after-authority"
  fi
  if [[ "$DATA_ONLY" -eq 0 && "$RESUME_AFTER_AUTHORITY" -eq 0 ]]; then
    die "destructive restore requires --data-only (phase 1) or --resume-after-authority (phase 2)"
  fi
  [[ -n "$RESTORE_OPERATION_ID" ]] || die "--restore-operation-id required for destructive restore"
fi

if [[ "$DATA_ONLY" -eq 1 && "$MODE" != "destructive" ]]; then
  die "--data-only requires --destructive-production"
fi
if [[ "$RESUME_AFTER_AUTHORITY" -eq 1 && "$MODE" != "destructive" ]]; then
  die "--resume-after-authority requires --destructive-production"
fi
if [[ "$DATA_ONLY" -eq 1 && "$START_WORKERS" -eq 1 ]]; then
  die "--data-only cannot start Workers/Temporal"
fi

NODE_BIN="${LEWO_NODE_BIN:-${LEWO_RELEASE_ROOT}/tools/node-v${LEWO_NODE_VERSION:-26.13.1}/bin/node}"
CLI="${LEWO_LIFECYCLE_CLI:-${LEWO_LIFECYCLE_LIB}/lifecycle-cli.cjs}"
EVIDENCE_DIR="${LEWO_STATE_DIR}/restore-evidence"
mkdir -p "$EVIDENCE_DIR"
chmod 700 "$EVIDENCE_DIR"
PHASE1_EVIDENCE="${EVIDENCE_DIR}/data-restore-${RESTORE_OPERATION_ID:-staging}.json"
TX_TOKEN_FILE="${EVIDENCE_DIR}/.tx-token-${RESTORE_OPERATION_ID:-none}"

# --- Phase 2: resume after authority (NO data mutation) ---
if [[ "$RESUME_AFTER_AUTHORITY" -eq 1 ]]; then
  [[ -n "$AUTHORITY_EVIDENCE_DIR" ]] || die "--authority-evidence-dir required for phase 2"
  [[ -f "$PHASE1_EVIDENCE" ]] || die "phase-1 data-restore evidence missing: $PHASE1_EVIDENCE"
  [[ -f "${AUTHORITY_EVIDENCE_DIR}/authority-reapplication.json" ]] \
    || die "authority-reapplication.json missing"

  # Renew/hold operator transaction across phase 2.
  if [[ -z "$TX_TOKEN" && -f "$TX_TOKEN_FILE" ]]; then
    TX_TOKEN="$(cat "$TX_TOKEN_FILE")"
  fi
  [[ -n "$TX_TOKEN" ]] || die "transaction token required for phase 2 resume"
  "$NODE_BIN" "$CLI" transaction-renew \
    --lock "$LEWO_LOCK_PATH" \
    --operation-id "$RESTORE_OPERATION_ID" \
    --token "$TX_TOKEN" \
    || die "failed to renew restore transaction lease"

  "$NODE_BIN" "$CLI" validate-authority-evidence \
    --phase1 "$PHASE1_EVIDENCE" \
    --authority "${AUTHORITY_EVIDENCE_DIR}/authority-reapplication.json" \
    || die "authority evidence validation failed (stale/mismatch/incompatible)"

  # Prove counters stay at zero for data paths (tests assert these files).
  # Phase 2 MUST NOT invoke restic restore / psql data restore / rsync / tar.

  systemctl_safe start lewo-temporal-schema.service || die "schema service failed"
  systemctl_safe start lewo-temporal-server.service || die "temporal server start failed"
  systemctl_safe start lewo-temporal-namespace.service || die "namespace bootstrap failed"
  systemctl_safe start lewo-temporal-ready.target || die "temporal ready failed"

  if [[ -x "${LEWO_BASE}/temporal/temporal-ready-probe.sh" ]]; then
    "${LEWO_BASE}/temporal/temporal-ready-probe.sh" || die "Temporal readiness failed"
  fi

  if [[ "$START_WORKERS" -eq 1 ]]; then
    services_enabled || die "refusing Worker start: LEWO_ENABLE_SERVICES!=true"
    systemctl_safe start lewo-agent-orchestration.target
  else
    log "Workers not started (default). Pass --start-workers after successful gates."
  fi

  cat >"${EVIDENCE_DIR}/last-production-restore.json" <<EOF
{
  "backupId": "${BACKUP_ID}",
  "restoreOperationId": "${RESTORE_OPERATION_ID}",
  "mode": "destructive-resume-after-authority",
  "result": "success",
  "completedAtUtc": "$(date -u +%Y-%m-%dT%H:%M:%SZ)",
  "restoreDrill": false
}
EOF

  "$NODE_BIN" "$CLI" transaction-release \
    --lock "$LEWO_LOCK_PATH" \
    --operation-id "$RESTORE_OPERATION_ID" \
    --token "$TX_TOKEN" \
    || die "failed to release restore transaction lease"
  rm -f "$TX_TOKEN_FILE" 2>/dev/null || true
  log "restore phase 2 completed backupId=$BACKUP_ID op=$RESTORE_OPERATION_ID"
  exit 0
fi

# --- Staging or Phase 1 data-only ---
[[ -n "${RESTIC_REPOSITORY_FILE:-}" && -f "${RESTIC_REPOSITORY_FILE}" ]] || die "RESTIC_REPOSITORY_FILE required"
[[ -n "${RESTIC_PASSWORD_FILE:-}" && -f "${RESTIC_PASSWORD_FILE}" ]] || die "RESTIC_PASSWORD_FILE required"

if [[ "$MODE" == "destructive" && "$DATA_ONLY" -eq 1 ]]; then
  # Operator transaction lease spans phase 1 → Ansible → phase 2.
  TX_OUT="$("$NODE_BIN" "$CLI" transaction-acquire \
    --lock "$LEWO_LOCK_PATH" \
    --operation-id "$RESTORE_OPERATION_ID")" \
    || die "failed to acquire restore transaction lease"
  TX_TOKEN="$("$NODE_BIN" -e 'const j=JSON.parse(require("fs").readFileSync(0,"utf8")); process.stdout.write(j.token||"")' <<<"$TX_OUT")"
  [[ -n "$TX_TOKEN" ]] || die "transaction acquire returned empty token"
  printf '%s\n' "$TX_TOKEN" >"$TX_TOKEN_FILE"
  chmod 600 "$TX_TOKEN_FILE"
  # Do NOT release on EXIT — lease must survive until phase 2 / Ansible finally.
else
  acquire_lock restore "restore.sh"
  trap 'release_lock' EXIT
fi

RESTORE_DIR="${STAGE_OUT}/${BACKUP_ID}"
rm -rf "$RESTORE_DIR"
mkdir -p "$RESTORE_DIR"

log "restic restore snapshot tagged backup-id:${BACKUP_ID}"
export RESTIC_REPOSITORY_FILE RESTIC_PASSWORD_FILE
SNAP_ID="$("$RESTIC_BIN" snapshots --tag "backup-id:${BACKUP_ID}" --json | \
  "$NODE_BIN" "$CLI" restic-latest-snapshot)" \
  || die "could not resolve snapshot for backup id"

bump_counter "${LEWO_RESTORE_RESTIC_COUNT_FILE}"
"$RESTIC_BIN" restore "$SNAP_ID" --target "$RESTORE_DIR" || die "restic restore failed"
"$RESTIC_BIN" check --read-data-subset=1% || die "restic check failed after restore"

MANIFEST="$(find "$RESTORE_DIR" -name MANIFEST.json | head -n1)"
[[ -f "$MANIFEST" ]] || die "MANIFEST.json missing in restored tree"
STAGE_ROOT="$(dirname "$MANIFEST")"

"$NODE_BIN" "$CLI" verify-manifest --manifest "$MANIFEST" --stage-root "$STAGE_ROOT" \
  || die "byte-level manifest verification failed"
"$NODE_BIN" "$CLI" verify-restore-staging --restore-root "$STAGE_ROOT" \
  || die "restore verification failed; refusing Worker start"

MANIFEST_DIGEST="$("$NODE_BIN" "$CLI" sha256-file --file "$MANIFEST")"
RECOVERY_SET_DIGEST="$("$NODE_BIN" -e 'const m=JSON.parse(require("fs").readFileSync(process.argv[1],"utf8")); process.stdout.write(m.membersDigest||"")' "$MANIFEST")"
[[ -n "$RECOVERY_SET_DIGEST" ]] || die "manifest membersDigest missing"
REPO_IDENTITY="$(tr -d '[:space:]' <"${RESTIC_REPOSITORY_FILE}")"

if [[ "$MODE" == "destructive" ]]; then
  log "destructive phase 1: stopping services"
  quiesce_workers
  quiesce_temporal
  systemctl_safe stop lewo-temporal-postgres.service || die "failed to stop postgres"

  DUMP_TEMPORAL="${STAGE_ROOT}/temporal/temporal.sql"
  DUMP_VISIBILITY="${STAGE_ROOT}/temporal/temporal_visibility.sql"
  [[ -f "$DUMP_TEMPORAL" ]] || die "temporal/temporal.sql missing"
  [[ -f "$DUMP_VISIBILITY" ]] || die "temporal/temporal_visibility.sql missing"

  systemctl_safe start lewo-temporal-postgres.service
  sleep 3
  bump_counter "${LEWO_RESTORE_PG_COUNT_FILE}"

  # Model B exact reconstruction: DROP+CREATE fresh databases, then restore.
  # Never overlay logical dumps onto a pre-existing possibly-corrupt DB.
  # Role/password authority is Ansible-provisioned — never from backup globals.
  # Database names are hardcoded in lewo_restore_temporal_databases_exact.
  log "destructive phase 1: exact Temporal PostgreSQL reconstruction (quiesced)"
  lewo_restore_temporal_databases_exact "$DUMP_TEMPORAL" "$DUMP_VISIBILITY"

  # Exact capability restore: fresh sibling → verify → atomic swap (no stale files).
  CAP_TREE="${STAGE_ROOT}/filesystem/cap"
  if [[ -d "$CAP_TREE" ]]; then
    bump_counter "${LEWO_RESTORE_CAP_COUNT_FILE}"
    CAP_CANON="${LEWO_BASE}/cap"
    CAP_PARENT="$(dirname "$CAP_CANON")"
    CAP_TMP="${CAP_PARENT}/.cap.restore.${RESTORE_OPERATION_ID}.$$"
    CAP_OLD="${CAP_PARENT}/.cap.replaced.${RESTORE_OPERATION_ID}.$$"
    rm -rf "$CAP_TMP" "$CAP_OLD"
    mkdir -p "$CAP_TMP"
    if command -v rsync >/dev/null 2>&1; then
      rsync -a --safe-links "${CAP_TREE}/" "${CAP_TMP}/" \
        || die "capability stage into temp root failed"
    else
      tar -C "$CAP_TREE" -cf - . | tar -C "$CAP_TMP" -xf - \
        || die "capability stage into temp root failed"
    fi
    "$NODE_BIN" "$CLI" verify-capability-layout --cap-root "$CAP_TMP" --stage-cap "$CAP_TREE" \
      || die "capability layout verification failed before swap"
    if [[ -e "$CAP_CANON" ]]; then
      mv -T "$CAP_CANON" "$CAP_OLD" || die "failed to move canonical cap aside"
    fi
    mv -T "$CAP_TMP" "$CAP_CANON" || die "failed to atomically swap capability root"
    rm -rf "$CAP_OLD"
  fi

  # Exact Git restore: fresh contained target → prove → replace canonical authority.
  GIT_META="${STAGE_ROOT}/git/repository-meta.json"
  GIT_TAR="${STAGE_ROOT}/git/repository.tar"
  [[ -f "$GIT_TAR" ]] || GIT_TAR="${STAGE_ROOT}/git/git-dir.tar"
  [[ -f "$GIT_TAR" ]] || die "git archive missing"
  REPO_ROOT="${LEWO_REPOSITORY_ROOT:-/srv/lewo-repository}"
  TARGET_REF="${LEWO_COMMIT_TARGET_REF:-refs/heads/main}"
  GIT_PARENT="$(dirname "$REPO_ROOT")"
  GIT_TMP="${GIT_PARENT}/.git-restore.${RESTORE_OPERATION_ID}.$$"
  GIT_OLD="${GIT_PARENT}/.git-replaced.${RESTORE_OPERATION_ID}.$$"
  rm -rf "$GIT_TMP" "$GIT_OLD"
  mkdir -p "$GIT_TMP"
  bump_counter "${LEWO_RESTORE_GIT_COUNT_FILE}"
  tar -C "$GIT_TMP" -xf "$GIT_TAR" || die "git tar extract into temp failed"
  git -C "$GIT_TMP" rev-parse --git-dir >/dev/null \
    || die "git rev-parse --git-dir failed after restore"
  git -C "$GIT_TMP" fsck || die "git fsck failed after restore"
  git -C "$GIT_TMP" rev-parse "${TARGET_REF}^{commit}" >/dev/null \
    || die "commit target ref unresolved after restore"
  if [[ -f "$GIT_META" ]]; then
    "$NODE_BIN" "$CLI" verify-git-restore-identity \
      --repo "$GIT_TMP" --meta "$GIT_META" --target-ref "$TARGET_REF" \
      || die "git restore identity verification failed"
  fi
  if [[ -e "$REPO_ROOT" ]]; then
    mv -T "$REPO_ROOT" "$GIT_OLD" || die "failed to move canonical git aside"
  fi
  mv -T "$GIT_TMP" "$REPO_ROOT" || die "failed to atomically swap git repository"
  rm -rf "$GIT_OLD"

  # Restore durable retention ledger from backup capability set.
  LEDGER_BAK="${STAGE_ROOT}/deployment/scope-retention-authority-ledger.json"
  if [[ -f "$LEDGER_BAK" ]]; then
    mkdir -p "${LEWO_STATE_DIR}/retention"
    "$NODE_BIN" "$CLI" verify-retention-ledger --ledger "$LEDGER_BAK" \
      || die "restored retention ledger failed integrity check"
    cp -a "$LEDGER_BAK" "${LEWO_STATE_DIR}/retention/scope-retention-authority-ledger.json"
    chmod 600 "${LEWO_STATE_DIR}/retention/scope-retention-authority-ledger.json"
  fi

  if [[ "$DATA_ONLY" -eq 1 ]]; then
    cat >"${PHASE1_EVIDENCE}.tmp" <<EOF
{
  "schemaVersion": "lewo-data-restore-evidence/v1",
  "restoreOperationId": "${RESTORE_OPERATION_ID}",
  "backupId": "${BACKUP_ID}",
  "resticSnapshotId": "${SNAP_ID}",
  "manifestDigest": "${MANIFEST_DIGEST}",
  "recoverySetDigest": "${RECOVERY_SET_DIGEST}",
  "repositoryIdentity": "${REPO_IDENTITY}",
  "capabilityRootIdentity": "${LEWO_BASE}/cap",
  "manifestPath": "${MANIFEST}",
  "completedAtUtc": "$(date -u +%Y-%m-%dT%H:%M:%SZ)",
  "result": "data_restored_awaiting_authority"
}
EOF
    mv -f "${PHASE1_EVIDENCE}.tmp" "$PHASE1_EVIDENCE"
    chmod 600 "$PHASE1_EVIDENCE"
    # Also publish stable pointer for operators.
    cp -a "$PHASE1_EVIDENCE" "${EVIDENCE_DIR}/last-production-data-restore.json"
    log "destructive data-only restore complete; Temporal NOT started (authority required)"
    exit 0
  fi
fi

# Staging path
cat >"${EVIDENCE_DIR}/last-staging-restore.json" <<EOF
{
  "backupId": "${BACKUP_ID}",
  "mode": "staging",
  "result": "success",
  "completedAtUtc": "$(date -u +%Y-%m-%dT%H:%M:%SZ)"
}
EOF

if [[ "$START_WORKERS" -eq 1 ]]; then
  services_enabled || die "refusing Worker start: LEWO_ENABLE_SERVICES!=true"
  die "staging restore cannot start production Workers via this path"
fi

log "restore completed mode=$MODE backupId=$BACKUP_ID"
