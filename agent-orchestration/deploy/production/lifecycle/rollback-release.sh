#!/usr/bin/env bash
# Explicit application rollback to an existing immutable release (TA013.3).
# Fresh live corpus acquisition + replay + typed attestation + health gates.

set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=lib.sh
source "${SCRIPT_DIR}/lib.sh"

TARGET_SHA=""

while [[ $# -gt 0 ]]; do
  case "$1" in
    --sha) TARGET_SHA="$2"; shift 2 ;;
    *) die "unknown arg: $1" ;;
  esac
done

[[ "$TARGET_SHA" =~ ^[0-9a-f]{7,64}$ ]] || die "invalid sha"
TARGET="${LEWO_RELEASE_ROOT}/releases/${TARGET_SHA}"
[[ -d "$TARGET" ]] || die "rollback target release missing: $TARGET"

acquire_lock rollback "rollback-release.sh"
trap 'release_lock' EXIT

CURRENT="$(readlink -f "${LEWO_RELEASE_ROOT}/current" || true)"
CURRENT_SHA="$(basename "${CURRENT:-}")"
STATE_DIR="${LEWO_STATE_DIR}/deploy-gate"
OPERATION_ID="rollback-$(date -u +%Y%m%dT%H%M%SZ)-$$-$RANDOM"
GATE_DIR="${STATE_DIR}/attempts/${OPERATION_ID}"
mkdir -p "$STATE_DIR" "${STATE_DIR}/attempts"

NODE_BIN="${LEWO_NODE_BIN:-${LEWO_RELEASE_ROOT}/tools/node-v${LEWO_NODE_VERSION:-26.13.1}/bin/node}"
CLI="${LEWO_LIFECYCLE_CLI:-${LEWO_LIFECYCLE_LIB}/lifecycle-cli.cjs}"

write_rollback() {
  local result="$1"
  local state="$2"
  cat >"${STATE_DIR}/last-rollback.json.tmp" <<EOF
{
  "from": "${CURRENT_SHA}",
  "to": "${TARGET_SHA}",
  "operationId": "${OPERATION_ID}",
  "rolledBackAtUtc": "$(date -u +%Y-%m-%dT%H:%M:%SZ)",
  "result": "${result}",
  "operationalState": "${state}"
}
EOF
  mv -f "${STATE_DIR}/last-rollback.json.tmp" "${STATE_DIR}/last-rollback.json"
}

"$NODE_BIN" "$CLI" verify-release --release-root "$TARGET" --expected-sha "$TARGET_SHA" \
  || { write_rollback "failed" "failed_pre_switch"; die "rollback target release verification failed"; }

"${SCRIPT_DIR}/replay-gate.sh" \
  --candidate-sha "$TARGET_SHA" \
  --candidate-root "$TARGET" \
  --gate-dir "$GATE_DIR" \
  --operation-id "$OPERATION_ID" \
  || { write_rollback "failed" "failed_pre_switch"; die "rollback replay gate FAILED; current left at $CURRENT_SHA"; }

ATTEST="${GATE_DIR}/attestation.json"
EXPECTED_CORPUS="${GATE_DIR}/expected-corpus.json"
BUNDLE_DIGEST="$("$NODE_BIN" "$CLI" digest-workflow-bundle --candidate-root "${TARGET}/agent-orchestration")"
[[ -f "$EXPECTED_CORPUS" ]] || { write_rollback "failed" "failed_pre_switch"; die "independent expected corpus authority missing"; }
read -r CORPUS_DIGEST HISTORIES_REPLAYED < <("$NODE_BIN" -e '
const fs=require("fs");
const e=JSON.parse(fs.readFileSync(process.argv[1],"utf8"));
if(!e.corpusDigest||typeof e.historiesReplayed!=="number") process.exit(2);
process.stdout.write(`${e.corpusDigest} ${e.historiesReplayed}\n`);
' "$EXPECTED_CORPUS")

"$NODE_BIN" "$CLI" validate-attestation \
  --attestation "$ATTEST" \
  --candidate-sha "$TARGET_SHA" \
  --bundle-digest "$BUNDLE_DIGEST" \
  --operation-id "$OPERATION_ID" \
  --corpus-digest "$CORPUS_DIGEST" \
  --histories-replayed "$HISTORIES_REPLAYED" \
  || { write_rollback "failed" "failed_pre_switch"; die "rollback attestation validation failed"; }

if compgen -G "${GATE_DIR}/corpus/*.history.json" > /dev/null; then
  write_rollback "failed" "failed_pre_switch"
  die "temporary Event Histories remain after gate; refusing rollback switch"
fi

ln -sfn "$TARGET" "${LEWO_RELEASE_ROOT}/current.new"
mv -Tf "${LEWO_RELEASE_ROOT}/current.new" "${LEWO_RELEASE_ROOT}/current"
printf '%s\n' "$TARGET_SHA" >"${LEWO_STATE_DIR}/current-release.sha"
printf '%s\n' "$CURRENT_SHA" >"${LEWO_STATE_DIR}/previous-release.sha"
cp -a "$ATTEST" "${STATE_DIR}/last-success-attestation.json"

if services_enabled; then
  systemctl_safe restart lewo-agent-orchestration.target
  systemctl_safe is-active --quiet lewo-temporal-ready.target \
    || { write_rollback "failed" "failed_post_switch"; die "Temporal not ready after rollback"; }
  verify_worker_pollers \
    || { write_rollback "failed" "failed_post_switch"; die "Worker poller verification failed after rollback"; }
else
  log "services disabled; rollback symlink only"
fi

write_rollback "success" "success"
log "rollback success to $TARGET_SHA operationId=$OPERATION_ID"
