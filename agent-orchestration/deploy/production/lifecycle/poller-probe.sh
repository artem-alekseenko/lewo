#!/usr/bin/env bash
# Worker poller evidence probe (TA013.3).
# Queries Temporal synchronously every metrics collection — does not authorize
# from durable positive evidence across Worker restarts / host reboots.
# Uses the same structured poller parser as deploy/rollback verification.

set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=lib.sh
source "${SCRIPT_DIR}/lib.sh"

METRICS_DIR="${LEWO_STATE_DIR}/metrics"
mkdir -p "$METRICS_DIR"
chmod 750 "$METRICS_DIR"

NAMESPACE="${LEWO_TEMPORAL_NAMESPACE:-lewo-agent-production}"
NOW="$(date -u +%s)"
BID="$(boot_id)"
NODE_BIN="${LEWO_NODE_BIN:-${LEWO_RELEASE_ROOT}/tools/node-v${LEWO_NODE_VERSION:-26.13.1}/bin/node}"
CLI="${LEWO_LIFECYCLE_CLI:-${LEWO_LIFECYCLE_LIB}/lifecycle-cli.cjs}"

# Optional Worker unit generation (ActiveEnterTimestamp) — when available,
# collector freshness rejects evidence from a prior unit invocation.
worker_generation() {
  local role="$1"
  local unit="lewo-agent-${role}.service"
  if command -v systemctl >/dev/null 2>&1; then
    systemctl show -p ActiveEnterTimestampMonotonic --value "$unit" 2>/dev/null || true
  fi
}

write_poller_evidence() {
  local role="$1"
  local present="$2"
  local generation="$3"
  local json_tmp="${METRICS_DIR}/poller-${role}.json.tmp"
  local json_out="${METRICS_DIR}/poller-${role}.json"
  local legacy="${METRICS_DIR}/poller-${role}"
  cat >"$json_tmp" <<EOF
{"role":"${role}","present":${present},"observedAtUnix":${NOW},"bootId":"${BID}","workerGeneration":"${generation}"}
EOF
  mv -f "$json_tmp" "$json_out"
  chmod 600 "$json_out"
  printf '%s\n' "$present" >"${legacy}.tmp"
  mv -f "${legacy}.tmp" "$legacy"
  chmod 600 "$legacy"
}

roles=(orchestration workspace executor validation report-validator reviewer commit)
for role in "${roles[@]}"; do
  present=0
  queue="lewo-${role}"
  generation="$(worker_generation "$role")"
  if [[ -n "${LEWO_POLLER_PROBE_CMD:-}" ]]; then
    if $LEWO_POLLER_PROBE_CMD "$role"; then
      present=1
    fi
  else
    out=""
    if out="$(lewo_compose --profile admin run --rm --entrypoint temporal \
      -v "${LEWO_BASE}/tls:/run/lewo-tls:ro" \
      admin-tools \
      task-queue describe \
      --task-queue "$queue" \
      --namespace "$NAMESPACE" \
      --address temporal:7233 \
      --tls-ca-path /run/lewo-tls/ca.pem \
      --tls-cert-path /run/lewo-tls/clients/admin/cert.pem \
      --tls-key-path /run/lewo-tls/clients/admin/key.pem \
      --tls-server-name temporal-frontend \
      --output json 2>&1)"; then
      if printf '%s' "$out" | "$NODE_BIN" "$CLI" parse-poller-presence >/dev/null 2>&1; then
        present=1
      fi
    fi
  fi
  write_poller_evidence "$role" "$present" "$generation"
done
