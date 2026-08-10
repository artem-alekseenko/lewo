#!/usr/bin/env bash
# Textfile metrics collector for LEWO lifecycle (TA013.3).
# Writes Prometheus textfile format; no secrets/correlation IDs as labels.

set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=lib.sh
source "${SCRIPT_DIR}/lib.sh"

OUT="${LEWO_METRICS_TEXTFILE:-${LEWO_STATE_DIR}/metrics/lewo.prom}"
mkdir -p "$(dirname "$OUT")"

# Authoritative poller evidence producer (freshness enforced below).
if [[ -x "${SCRIPT_DIR}/poller-probe.sh" ]]; then
  "${SCRIPT_DIR}/poller-probe.sh" || log "poller-probe returned non-zero; treating missing/stale evidence as unavailable"
fi

BACKUP_TS_FILE="${LEWO_STATE_DIR}/backup-success/last-success.timestamp"
BACKUP_ATTEMPT="${LEWO_STATE_DIR}/backup-attempts/last-attempt.json"
DRILL_TS_FILE="${LEWO_STATE_DIR}/restore-drill/last-success.timestamp"
GATE_ATTEMPT_GLOB="${LEWO_STATE_DIR}/deploy-gate"
DEADMAN_TS_FILE="${LEWO_STATE_DIR}/observability/deadman-last-success.timestamp"
POLLER_FRESHNESS_SEC="${LEWO_POLLER_FRESHNESS_SEC:-120}"
NOW="$(date -u +%s)"

RET_OK=0
RET_FAIL=0
RET_FAIL_CLOSED=0
RET_CANDIDATES=0
RET_DELETIONS=0
ATTEMPT_FILE="${LEWO_STATE_DIR}/retention/last-attempt.json"
if [[ -f "$ATTEMPT_FILE" ]]; then
  ATTEMPT_RESULT="$(python3 -c 'import json,sys; j=json.load(open(sys.argv[1])); print(j.get("result") or "")' "$ATTEMPT_FILE" 2>/dev/null || true)"
  RET_CANDIDATES="$(python3 -c 'import json,sys; j=json.load(open(sys.argv[1])); print(int(j.get("candidates") or 0))' "$ATTEMPT_FILE" 2>/dev/null || echo 0)"
  RET_DELETIONS="$(python3 -c 'import json,sys; j=json.load(open(sys.argv[1])); print(int(j.get("deletions") or 0))' "$ATTEMPT_FILE" 2>/dev/null || echo 0)"
  case "$ATTEMPT_RESULT" in
    success) RET_OK=1; RET_FAIL=0; RET_FAIL_CLOSED=0 ;;
    failure) RET_OK=0; RET_FAIL=1; RET_FAIL_CLOSED=0 ;;
    fail_closed) RET_OK=0; RET_FAIL=0; RET_FAIL_CLOSED=1 ;;
  esac
elif [[ -f "${LEWO_STATE_DIR}/retention/last-fail-closed" ]]; then
  RET_FAIL_CLOSED=1
  RET_OK=0
elif [[ -f "${LEWO_STATE_DIR}/retention/last-report.json" ]]; then
  if grep -q '"failClosed": true\|"failClosed":true' "${LEWO_STATE_DIR}/retention/last-report.json" 2>/dev/null; then
    RET_FAIL_CLOSED=1
    RET_OK=0
  elif grep -q '"authoritative": false\|"authoritative":false' "${LEWO_STATE_DIR}/retention/last-report.json" 2>/dev/null; then
    RET_FAIL_CLOSED=1
    RET_OK=0
  else
    RET_OK=1
  fi
  RET_CANDIDATES="$(grep -o '"candidates":[0-9]*' "${LEWO_STATE_DIR}/retention/last-report.json" 2>/dev/null | head -1 | cut -d: -f2 || echo 0)"
  RET_DELETIONS="$(python3 -c 'import json,sys; d=json.load(open(sys.argv[1])); print(len(d.get("deletions",[])))' "${LEWO_STATE_DIR}/retention/last-report.json" 2>/dev/null || echo 0)"
fi

BACKUP_LAST=0
BACKUP_AGE=0
BACKUP_FAIL=0
if [[ -f "$BACKUP_TS_FILE" ]]; then
  BACKUP_LAST="$(date -u -d "$(cat "$BACKUP_TS_FILE")" +%s 2>/dev/null || echo 0)"
  BACKUP_AGE=$((NOW - BACKUP_LAST))
fi
if [[ -f "$BACKUP_ATTEMPT" ]]; then
  if grep -q '"result":"failure"\|"result": "failure"' "$BACKUP_ATTEMPT"; then
    BACKUP_FAIL=1
  fi
elif [[ ! -f "$BACKUP_TS_FILE" ]]; then
  BACKUP_FAIL=1
fi

DRILL_LAST=0
if [[ -f "$DRILL_TS_FILE" ]]; then
  DRILL_LAST="$(date -u -d "$(cat "$DRILL_TS_FILE")" +%s 2>/dev/null || echo 0)"
fi

DEADMAN_LAST=0
DEADMAN_AGE=0
DEADMAN_OK=0
if [[ -f "$DEADMAN_TS_FILE" ]]; then
  DEADMAN_LAST="$(date -u -d "$(tr -d '[:space:]' <"$DEADMAN_TS_FILE")" +%s 2>/dev/null || echo 0)"
  if [[ "$DEADMAN_LAST" -gt 0 ]]; then
    DEADMAN_AGE=$((NOW - DEADMAN_LAST))
    DEADMAN_OK=1
  fi
fi

DISK_FREE=0
DISK_TOTAL=1
DISK_RATIO=1
if command -v df >/dev/null 2>&1; then
  read -r DISK_TOTAL DISK_FREE < <(df -B1 --output=size,avail "${LEWO_BASE}" | tail -n1)
  if [[ "$DISK_TOTAL" -gt 0 ]]; then
    DISK_RATIO="$(awk -v f="$DISK_FREE" -v t="$DISK_TOTAL" 'BEGIN{printf "%.6f", f/t}')"
  fi
fi

TEMPORAL_READY=0
if systemctl_safe is-active --quiet lewo-temporal-ready.target 2>/dev/null; then
  TEMPORAL_READY=1
fi

poller_present() {
  local role="$1"
  local json="${LEWO_STATE_DIR}/metrics/poller-${role}.json"
  if [[ ! -f "$json" ]]; then
    echo 0
    return
  fi
  local current_boot
  current_boot="$(boot_id 2>/dev/null || true)"
  local current_generation=""
  if command -v systemctl >/dev/null 2>&1; then
    current_generation="$(systemctl show -p ActiveEnterTimestampMonotonic --value "lewo-agent-${role}.service" 2>/dev/null || true)"
  fi
  python3 -c '
import json, sys
j=json.load(open(sys.argv[1]))
fresh=int(sys.argv[2])
now=int(sys.argv[3])
current_boot=sys.argv[4]
current_gen=sys.argv[5]
obs=int(j.get("observedAtUnix", 0))
if obs <= 0 or (now - obs) > fresh:
    print(0)
elif current_boot and j.get("bootId") and j.get("bootId") != current_boot:
    print(0)
elif current_gen and j.get("workerGeneration") is not None and str(j.get("workerGeneration")) != str(current_gen):
    # Worker restart after a prior positive observation invalidates immediately.
    print(0)
else:
    print(int(j.get("present", 0)))
' "$json" "$POLLER_FRESHNESS_SEC" "$NOW" "$current_boot" "$current_generation" 2>/dev/null || echo 0
}

{
  echo "# HELP lewo_backup_last_success_timestamp_seconds Last successful backup (unix)."
  echo "# TYPE lewo_backup_last_success_timestamp_seconds gauge"
  echo "lewo_backup_last_success_timestamp_seconds ${BACKUP_LAST}"
  echo "# TYPE lewo_backup_age_seconds gauge"
  echo "lewo_backup_age_seconds ${BACKUP_AGE}"
  echo "# TYPE lewo_backup_failure gauge"
  echo "lewo_backup_failure ${BACKUP_FAIL}"
  echo "# TYPE lewo_restore_drill_last_success_timestamp_seconds gauge"
  echo "lewo_restore_drill_last_success_timestamp_seconds ${DRILL_LAST}"
  echo "# TYPE lewo_retention_success gauge"
  echo "lewo_retention_success ${RET_OK}"
  echo "# TYPE lewo_retention_failure gauge"
  echo "lewo_retention_failure ${RET_FAIL}"
  echo "# TYPE lewo_retention_fail_closed gauge"
  echo "lewo_retention_fail_closed ${RET_FAIL_CLOSED}"
  echo "# TYPE lewo_retention_candidates gauge"
  echo "lewo_retention_candidates ${RET_CANDIDATES:-0}"
  echo "# TYPE lewo_retention_deletions gauge"
  echo "lewo_retention_deletions ${RET_DELETIONS:-0}"
  echo "# TYPE lewo_disk_free_bytes gauge"
  echo "lewo_disk_free_bytes{mount=\"lewo_base\"} ${DISK_FREE}"
  echo "# TYPE lewo_disk_free_ratio gauge"
  echo "lewo_disk_free_ratio{mount=\"lewo_base\"} ${DISK_RATIO}"
  echo "# TYPE lewo_temporal_ready gauge"
  echo "lewo_temporal_ready ${TEMPORAL_READY}"
  echo "# HELP lewo_deadman_last_success_timestamp_seconds Last off-host dead-man heartbeat (unix)."
  echo "# TYPE lewo_deadman_last_success_timestamp_seconds gauge"
  echo "lewo_deadman_last_success_timestamp_seconds ${DEADMAN_LAST}"
  echo "# HELP lewo_deadman_heartbeat_age_seconds Age of last dead-man heartbeat (seconds)."
  echo "# TYPE lewo_deadman_heartbeat_age_seconds gauge"
  echo "lewo_deadman_heartbeat_age_seconds ${DEADMAN_AGE}"
  echo "# TYPE lewo_deadman_heartbeat_success gauge"
  echo "lewo_deadman_heartbeat_success ${DEADMAN_OK}"
} >"${OUT}.tmp"

for role in orchestration workspace executor validation report-validator reviewer commit; do
  systemd_active=0
  failed=0
  poller="$(poller_present "$role")"
  if systemctl_safe is-active --quiet "lewo-agent-${role}.service" 2>/dev/null; then
    systemd_active=1
  fi
  if systemctl_safe is-failed --quiet "lewo-agent-${role}.service" 2>/dev/null; then
    failed=1
  fi
  avail=0
  if [[ "$systemd_active" -eq 1 && "$poller" -eq 1 ]]; then
    avail=1
  fi
  echo "lewo_worker_available{role=\"${role}\"} ${avail}" >>"${OUT}.tmp"
  echo "lewo_systemd_unit_failed{unit=\"lewo-agent-${role}.service\"} ${failed}" >>"${OUT}.tmp"
done

REPLAY_OK=0
REPLAY_FAIL=0
DEPLOY_RESULT=0
if [[ -f "${GATE_ATTEMPT_GLOB}/last-attempt.json" ]]; then
  if grep -q '"result":"pass"\|"result": "pass"' "${GATE_ATTEMPT_GLOB}/last-attempt.json"; then
    REPLAY_OK=1
  else
    REPLAY_FAIL=1
  fi
fi
if [[ -f "${GATE_ATTEMPT_GLOB}/last-deploy.json" ]]; then
  if grep -q '"result": "success"\|"result":"success"' "${GATE_ATTEMPT_GLOB}/last-deploy.json"; then
    DEPLOY_RESULT=1
  fi
fi
echo "lewo_replay_gate_success ${REPLAY_OK}" >>"${OUT}.tmp"
echo "lewo_replay_gate_failure ${REPLAY_FAIL}" >>"${OUT}.tmp"
echo "lewo_deploy_gate_result ${DEPLOY_RESULT}" >>"${OUT}.tmp"

if [[ -f "${LEWO_STATE_DIR}/cleanup/last-failure" ]]; then
  echo "lewo_cleanup_failure 1" >>"${OUT}.tmp"
elif [[ -f "${LEWO_STATE_DIR}/cleanup/last-success" ]]; then
  echo "lewo_cleanup_failure 0" >>"${OUT}.tmp"
fi

mv -f "${OUT}.tmp" "$OUT"
