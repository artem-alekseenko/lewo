#!/usr/bin/env bash
# Off-host dead-man / heartbeat (TA013.3).
# Host-loss alerting REQUIRES an external observer — local monitors cannot
# detect total VPS loss. Credentials come from a file path, never argv/env value.

set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=lib.sh
source "${SCRIPT_DIR}/lib.sh"

if [[ "${LEWO_LIVE_ALERTING_ENABLED:-false}" != "true" ]]; then
  log "live alerting disabled; dead-man heartbeat skipped"
  exit 0
fi

ENDPOINT_FILE="${LEWO_DEADMAN_ENDPOINT_FILE:-/etc/lewo-agent-orchestration/observability/deadman-endpoint}"
CREDS_FILE="${LEWO_DEADMAN_CREDENTIALS_FILE:-/etc/lewo-agent-orchestration/observability/deadman-credentials}"

[[ -f "$ENDPOINT_FILE" ]] || die "dead-man endpoint file missing (fail closed)"
[[ -f "$CREDS_FILE" ]] || die "dead-man credentials file missing (fail closed)"

ENDPOINT="$(tr -d '\n' <"$ENDPOINT_FILE")"
[[ "$ENDPOINT" =~ ^https:// ]] || die "dead-man endpoint must be HTTPS"

# curl reads credentials from file via header file or netrc — never echo secret.
HEADER_FILE="$(mktemp)"
cleanup() { rm -f "$HEADER_FILE"; }
trap cleanup EXIT
# Credentials file format: Authorization: Bearer <token>  (or raw token → bearer)
if grep -qiq '^Authorization:' "$CREDS_FILE"; then
  cp "$CREDS_FILE" "$HEADER_FILE"
else
  printf 'Authorization: Bearer %s\n' "$(tr -d '\n' <"$CREDS_FILE")" >"$HEADER_FILE"
fi
chmod 600 "$HEADER_FILE"

curl -fsS --max-time 30 \
  -H @"$HEADER_FILE" \
  -H "Content-Type: application/json" \
  -d "{\"source\":\"lewo-agent-orchestration\",\"ts\":\"$(date -u +%Y-%m-%dT%H:%M:%SZ)\"}" \
  "$ENDPOINT" >/dev/null \
  || die "dead-man heartbeat failed"

mkdir -p "${LEWO_STATE_DIR}/observability"
printf '%s\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)" \
  >"${LEWO_STATE_DIR}/observability/deadman-last-success.timestamp"
log "dead-man heartbeat ok"
