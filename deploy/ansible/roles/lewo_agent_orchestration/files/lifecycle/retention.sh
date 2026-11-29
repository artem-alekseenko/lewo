#!/usr/bin/env bash
# Local durable-state retention + restic forget/prune (TA013.3).
# Protected scopes are generated from Temporal (not manual authority).
# Dry-run by default unless --execute is passed.
#
#   retention.sh              # explicit valid dry-run/default inspection
#   retention.sh --execute    # destructive local retention
#   retention.sh --execute --restic-forget  # + restic 7/5/12 after gates

set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=lib.sh
source "${SCRIPT_DIR}/lib.sh"

DRY_RUN=1
EXECUTE_RESTIC_FORGET=0
OPERATION_ID="${LEWO_RETENTION_OPERATION_ID:-ret-$(date -u +%Y%m%dT%H%M%SZ)-$$}"

while [[ $# -gt 0 ]]; do
  case "$1" in
    --execute) DRY_RUN=0; shift ;;
    --dry-run)
      # Accepted for clarity; dry-run is already the default.
      DRY_RUN=1
      shift
      ;;
    --restic-forget) EXECUTE_RESTIC_FORGET=1; shift ;;
    *) die "unknown arg: $1" ;;
  esac
done

acquire_lock retention "retention.sh"
trap 'release_lock' EXIT

NODE_BIN="${LEWO_NODE_BIN:-${LEWO_RELEASE_ROOT}/tools/node-v${LEWO_NODE_VERSION:-26.13.1}/bin/node}"
CLI="${LEWO_LIFECYCLE_CLI:-${LEWO_LIFECYCLE_LIB}/lifecycle-cli.cjs}"
REPORT_DIR="${LEWO_STATE_DIR}/retention"
mkdir -p "$REPORT_DIR"
chmod 700 "$REPORT_DIR"

NAMESPACE="${LEWO_TEMPORAL_NAMESPACE:-lewo-agent-production}"
COMPOSE_FILE="${LEWO_TEMPORAL_COMPOSE}"
PROTECTED_TMP="${REPORT_DIR}/protected-scopes.json.tmp"
PROTECTED_SCOPES_FILE="${REPORT_DIR}/protected-scopes.json"
EXECUTIONS_JSON="${REPORT_DIR}/executions.json"
LEDGER_FILE="${REPORT_DIR}/scope-retention-authority-ledger.json"
ATTEMPT_FILE="${REPORT_DIR}/last-attempt.json"
MODE_LABEL="dry_run"
[[ "$DRY_RUN" -eq 0 ]] && MODE_LABEL="execute"

publish_attempt() {
  local result="$1"
  local failure_code="${2:-}"
  local candidates="${3:-0}"
  local deletions="${4:-0}"
  local tmp="${ATTEMPT_FILE}.tmp"
  local fc_json="null"
  [[ -n "$failure_code" ]] && fc_json="\"${failure_code}\""
  cat >"$tmp" <<EOF
{
  "schemaVersion": "lewo-retention-attempt/v1",
  "result": "${result}",
  "operationId": "${OPERATION_ID}",
  "createdAtUtc": "$(date -u +%Y-%m-%dT%H:%M:%SZ)",
  "mode": "${MODE_LABEL}",
  "failureCode": ${fc_json},
  "candidates": ${candidates},
  "deletions": ${deletions}
}
EOF
  mv -f "$tmp" "$ATTEMPT_FILE"
  chmod 600 "$ATTEMPT_FILE"
}

generate_protected_scopes() {
  local live_dir
  live_dir="$(mktemp -d "${REPORT_DIR}/corpus-XXXXXX")"
  chmod 700 "$live_dir"
  local acquire_args=(acquire-live-corpus --dest "$live_dir" --namespace "$NAMESPACE")
  if [[ -n "${LEWO_TEMPORAL_FAKE_ADMIN:-}" ]]; then
    acquire_args+=(--fake-admin "$LEWO_TEMPORAL_FAKE_ADMIN")
  else
    acquire_args+=(--compose-file "$COMPOSE_FILE")
  fi
  if ! "$NODE_BIN" "$CLI" "${acquire_args[@]}" >"${REPORT_DIR}/acquire.json"; then
    rm -rf "$live_dir"
    cat >"$PROTECTED_TMP" <<EOF
{
  "schemaVersion": "lewo-protected-scopes/v1",
  "generatedAtUtc": "$(date -u +%Y-%m-%dT%H:%M:%SZ)",
  "namespace": "${NAMESPACE}",
  "authority": "temporal-enumeration",
  "openScopes": [],
  "closedScopes": [],
  "temporalLookupAmbiguous": true,
  "nowUtc": "$(date -u +%Y-%m-%dT%H:%M:%SZ)"
}
EOF
    mv -f "$PROTECTED_TMP" "$PROTECTED_SCOPES_FILE"
    chmod 600 "$PROTECTED_SCOPES_FILE"
    return 1
  fi

  # Incomplete enumeration must refuse retention mutations (fail-closed).
  if ! "$NODE_BIN" -e '
const j=JSON.parse(require("fs").readFileSync(process.argv[1],"utf8"));
const e=j.enumeration;
if (!e || !e.open || !e.closed || !e.open.complete || !e.closed.complete) process.exit(2);
' "${REPORT_DIR}/acquire.json"; then
    rm -rf "$live_dir"
    cat >"$PROTECTED_TMP" <<EOF
{
  "schemaVersion": "lewo-protected-scopes/v1",
  "generatedAtUtc": "$(date -u +%Y-%m-%dT%H:%M:%SZ)",
  "namespace": "${NAMESPACE}",
  "authority": "temporal-enumeration",
  "openScopes": [],
  "closedScopes": [],
  "temporalLookupAmbiguous": true,
  "nowUtc": "$(date -u +%Y-%m-%dT%H:%M:%SZ)",
  "reason": "enumeration_incomplete"
}
EOF
    mv -f "$PROTECTED_TMP" "$PROTECTED_SCOPES_FILE"
    chmod 600 "$PROTECTED_SCOPES_FILE"
    return 1
  fi

  local live_count
  live_count="$("$NODE_BIN" -e 'const j=JSON.parse(require("fs").readFileSync(process.argv[1],"utf8")); process.stdout.write(String(j.count||0))' "${REPORT_DIR}/acquire.json" 2>/dev/null || echo 0)"

  if [[ -n "${LEWO_TEMPORAL_FAKE_ADMIN:-}" ]]; then
    if [[ -f "${LEWO_PROTECTED_SCOPES_OVERRIDE:-}" ]]; then
      cp -a "$LEWO_PROTECTED_SCOPES_OVERRIDE" "$PROTECTED_TMP"
    else
      "$NODE_BIN" "$CLI" build-protected-scopes \
        --namespace "$NAMESPACE" \
        --fake-admin "$LEWO_TEMPORAL_FAKE_ADMIN" \
        --ledger "$LEDGER_FILE" \
        --out "$PROTECTED_TMP" \
        || {
          rm -rf "$live_dir"
          return 1
        }
    fi
  elif [[ "${live_count:-0}" -eq 0 ]]; then
    # Authoritative empty Temporal corpus — still merge durable ledger (30d→37d).
    printf '%s\n' '[]' >"$EXECUTIONS_JSON"
    if ! "$NODE_BIN" "$CLI" build-protected-scopes \
      --namespace "$NAMESPACE" \
      --corpus-dir "$live_dir" \
      --executions-json "$EXECUTIONS_JSON" \
      --ledger "$LEDGER_FILE" \
      --out "$PROTECTED_TMP"; then
      cat >"$PROTECTED_TMP" <<EOF
{
  "schemaVersion": "lewo-protected-scopes/v1",
  "generatedAtUtc": "$(date -u +%Y-%m-%dT%H:%M:%SZ)",
  "namespace": "${NAMESPACE}",
  "authority": "temporal-enumeration",
  "openScopes": [],
  "closedScopes": [],
  "temporalLookupAmbiguous": true,
  "nowUtc": "$(date -u +%Y-%m-%dT%H:%M:%SZ)",
  "reason": "empty corpus ledger merge failed"
}
EOF
    fi
  else
    "$NODE_BIN" -e '
const fs=require("fs");
const acquire=JSON.parse(fs.readFileSync(process.argv[1],"utf8"));
fs.writeFileSync(process.argv[2], JSON.stringify(acquire.executions||[], null, 2));
' "${REPORT_DIR}/acquire.json" "$EXECUTIONS_JSON"
    if ! "$NODE_BIN" "$CLI" build-protected-scopes \
      --namespace "$NAMESPACE" \
      --corpus-dir "$live_dir" \
      --executions-json "$EXECUTIONS_JSON" \
      --ledger "$LEDGER_FILE" \
      --out "$PROTECTED_TMP"; then
      cat >"$PROTECTED_TMP" <<EOF
{
  "schemaVersion": "lewo-protected-scopes/v1",
  "generatedAtUtc": "$(date -u +%Y-%m-%dT%H:%M:%SZ)",
  "namespace": "${NAMESPACE}",
  "authority": "temporal-enumeration",
  "openScopes": [],
  "closedScopes": [],
  "temporalLookupAmbiguous": true,
  "nowUtc": "$(date -u +%Y-%m-%dT%H:%M:%SZ)",
  "reason": "WorkflowId to ExecutionScopeKey mapping failed with live_count>0; retain-all"
}
EOF
    fi
  fi

  mv -f "$PROTECTED_TMP" "$PROTECTED_SCOPES_FILE"
  chmod 600 "$PROTECTED_SCOPES_FILE"
  rm -rf "$live_dir"
  if grep -q '"temporalLookupAmbiguous": true\|"temporalLookupAmbiguous":true' "$PROTECTED_SCOPES_FILE" 2>/dev/null; then
    return 1
  fi
  return 0
}

if ! generate_protected_scopes; then
  log "protected-scope Temporal authority ambiguous; retain-all fail-closed"
  printf '%s\n' '{"dryRun":true,"deletions":[],"authoritative":false,"failClosed":true,"reason":"ambiguous Temporal protected-scope enumeration","candidates":0,"deletionsCount":0}' \
    >"${REPORT_DIR}/last-report.json"
  printf '%s\n' "1" >"${REPORT_DIR}/last-fail-closed"
  rm -f "${REPORT_DIR}/last-success.timestamp" 2>/dev/null || true
  publish_attempt "fail_closed" "enumeration_incomplete" 0 0
  exit 0
fi

ARGS=(retention-execute --cap-base "${LEWO_BASE}/cap" --protected "$PROTECTED_SCOPES_FILE" --ledger "$LEDGER_FILE" --out "${REPORT_DIR}/last-report.json")
ARGS+=(--releases-root "${LEWO_RELEASE_ROOT}/releases")
if [[ -f "${LEWO_STATE_DIR}/current-release.sha" ]]; then
  ARGS+=(--current-sha "$(cat "${LEWO_STATE_DIR}/current-release.sha")")
fi
if [[ -f "${LEWO_STATE_DIR}/previous-release.sha" ]]; then
  ARGS+=(--previous-sha "$(cat "${LEWO_STATE_DIR}/previous-release.sha")")
fi
if [[ "$DRY_RUN" -eq 1 ]]; then
  ARGS+=(--dry-run)
fi

set +e
"$NODE_BIN" "$CLI" "${ARGS[@]}"
rc=$?
set -e
CANDIDATES=0
DELETIONS=0
if [[ -f "${REPORT_DIR}/last-report.json" ]]; then
  CANDIDATES="$("$NODE_BIN" -e 'const j=JSON.parse(require("fs").readFileSync(process.argv[1],"utf8")); process.stdout.write(String(j.candidates||j.deletionsCount||0))' "${REPORT_DIR}/last-report.json" 2>/dev/null || echo 0)"
  DELETIONS="$("$NODE_BIN" -e 'const j=JSON.parse(require("fs").readFileSync(process.argv[1],"utf8")); process.stdout.write(String((j.deletions||[]).length))' "${REPORT_DIR}/last-report.json" 2>/dev/null || echo 0)"
fi
if [[ "$rc" -eq 3 ]]; then
  log "retention fail-closed / non-authoritative"
  printf '%s\n' "1" >"${REPORT_DIR}/last-fail-closed"
  rm -f "${REPORT_DIR}/last-success.timestamp" 2>/dev/null || true
  publish_attempt "fail_closed" "retention_fail_closed" "$CANDIDATES" "$DELETIONS"
  exit 0
fi
if [[ "$rc" -ne 0 ]]; then
  publish_attempt "failure" "retention_execute_failed" "$CANDIDATES" "$DELETIONS"
  die "retention execute failed"
fi
rm -f "${REPORT_DIR}/last-fail-closed" 2>/dev/null || true

if [[ "$EXECUTE_RESTIC_FORGET" -eq 1 ]]; then
  [[ "${LEWO_BACKUP_ENABLED:-false}" == "true" ]] || die "restic forget requires backup enabled"
  [[ -n "${RESTIC_REPOSITORY_FILE:-}" && -f "${RESTIC_REPOSITORY_FILE}" ]] || die "repository missing"
  [[ -n "${RESTIC_PASSWORD_FILE:-}" && -f "${RESTIC_PASSWORD_FILE}" ]] || die "password missing"
  RESTIC_BIN="${LEWO_RESTIC_BIN:-${LEWO_RELEASE_ROOT}/tools/restic}"
  export RESTIC_REPOSITORY_FILE RESTIC_PASSWORD_FILE
  "$RESTIC_BIN" check --read-data-subset="${LEWO_RESTIC_CHECK_SUBSET:-5%}" \
    || die "repository integrity check failed; no forget/prune"
  [[ -f "${LEWO_STATE_DIR}/backup-success/last-success.timestamp" ]] \
    || die "no successful backup; no forget/prune"
  "$NODE_BIN" "$CLI" restic-prune-gate \
    --repository-ok --password-ok --lock-held --integrity-ok --backup-ok \
    || die "restic prune gate failed"
  if [[ "$DRY_RUN" -eq 1 ]]; then
    "$RESTIC_BIN" forget --keep-daily 7 --keep-weekly 5 --keep-monthly 12 --dry-run
  else
    "$RESTIC_BIN" forget --keep-daily 7 --keep-weekly 5 --keep-monthly 12 --prune
  fi
fi

printf '%s\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)" >"${REPORT_DIR}/last-success.timestamp"
publish_attempt "success" "" "$CANDIDATES" "$DELETIONS"
log "retention complete dry_run=$DRY_RUN"
