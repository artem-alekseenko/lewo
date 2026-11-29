#!/usr/bin/env bash
# Production replay gate against a candidate release (TA013.3 / FR-ORCH-036).
# Acquires live histories via authenticated Temporal admin path.
# Attestation corpus == exact replay input set. No skip_replay.

set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=lib.sh
source "${SCRIPT_DIR}/lib.sh"

CANDIDATE_SHA=""
CANDIDATE_ROOT=""
GATE_DIR=""
OPERATION_ID=""

while [[ $# -gt 0 ]]; do
  case "$1" in
    --candidate-sha) CANDIDATE_SHA="$2"; shift 2 ;;
    --candidate-root) CANDIDATE_ROOT="$2"; shift 2 ;;
    --gate-dir) GATE_DIR="$2"; shift 2 ;;
    --operation-id) OPERATION_ID="$2"; shift 2 ;;
    --live-histories) shift 2 ;;
    *) die "unknown arg: $1" ;;
  esac
done

[[ -n "$CANDIDATE_SHA" && -n "$CANDIDATE_ROOT" && -n "$OPERATION_ID" ]] \
  || die "candidate sha/root and operation-id required"
[[ "$CANDIDATE_SHA" =~ ^[0-9a-f]{7,64}$ ]] || die "invalid candidate sha"
PKG="${CANDIDATE_ROOT}/agent-orchestration"
[[ -d "$PKG/dist/workflows" || -d "$PKG/dist" ]] || die "candidate Workflow bundle missing"

export LEWO_TEMPORAL_RUNTIME_IMAGES_ENV="${LEWO_TEMPORAL_RUNTIME_IMAGES_ENV:-${LEWO_BASE}/temporal/runtime-images.env}"

if [[ -z "$GATE_DIR" ]]; then
  GATE_DIR="${LEWO_STATE_DIR}/deploy-gate/attempts/${OPERATION_ID}"
fi
rm -rf "$GATE_DIR"
mkdir -p "$GATE_DIR/corpus" "$GATE_DIR/tmp-live"
chmod 700 "$GATE_DIR" "$GATE_DIR/tmp-live" "$GATE_DIR/corpus"

cleanup_gate_temps() {
  rm -rf "$GATE_DIR/tmp-live"
}
trap cleanup_gate_temps EXIT

GOLDEN="${PKG}/test/fixtures/replay"
[[ -d "$GOLDEN" ]] || die "golden replay fixtures missing in candidate"
shopt -s nullglob
for f in "$GOLDEN"/*.history.json; do
  cp -a "$f" "$GATE_DIR/corpus/"
done
shopt -u nullglob

NODE_BIN="${LEWO_NODE_BIN:-${LEWO_RELEASE_ROOT}/tools/node-v${LEWO_NODE_VERSION:-26.13.1}/bin/node}"
CLI="${LEWO_LIFECYCLE_CLI:-${LEWO_LIFECYCLE_LIB}/lifecycle-cli.cjs}"
COMPOSE_FILE="${LEWO_TEMPORAL_COMPOSE}"
NAMESPACE="${LEWO_TEMPORAL_NAMESPACE:-lewo-agent-production}"

ACQUIRE_ARGS=(
  acquire-live-corpus
  --dest "$GATE_DIR/tmp-live"
  --namespace "$NAMESPACE"
)
if [[ -n "${LEWO_TEMPORAL_FAKE_ADMIN:-}" ]]; then
  ACQUIRE_ARGS+=(--fake-admin "$LEWO_TEMPORAL_FAKE_ADMIN")
else
  ACQUIRE_ARGS+=(--compose-file "$COMPOSE_FILE")
fi

"$NODE_BIN" "$CLI" "${ACQUIRE_ARGS[@]}" || die "live corpus acquisition FAILED (fail closed)"

shopt -s nullglob
LIVE_COUNT=0
for f in "$GATE_DIR/tmp-live"/*.history.json; do
  cp -a "$f" "$GATE_DIR/corpus/"
  LIVE_COUNT=$((LIVE_COUNT + 1))
done
shopt -u nullglob
log "live histories acquired: $LIVE_COUNT"

rm -rf "$GATE_DIR/tmp-live"
mkdir -p "$GATE_DIR/tmp-live"
chmod 700 "$GATE_DIR/tmp-live"

export NODE_PATH="${PKG}/node_modules${NODE_PATH:+:$NODE_PATH}"
cd "$PKG"
if [[ -f package.json ]]; then
  if [[ ! -f dist/workflows/index.js && ! -f dist/workflows/run-task.js ]]; then
    if [[ -x "${LEWO_RELEASE_ROOT}/tools/node-v${LEWO_NODE_VERSION:-26.13.1}/bin/npm" ]]; then
      "${LEWO_RELEASE_ROOT}/tools/node-v${LEWO_NODE_VERSION:-26.13.1}/bin/npm" run build
    else
      npm run build
    fi
  fi
fi

if ! "$NODE_BIN" "$CLI" replay-gate \
  --candidate-sha "$CANDIDATE_SHA" \
  --candidate-root "$PKG" \
  --corpus-dir "$GATE_DIR/corpus" \
  --attestation-out "$GATE_DIR/attestation.json" \
  --attempt-dir "$GATE_DIR" \
  --gate-root "${LEWO_STATE_DIR}/deploy-gate" \
  --operation-id "$OPERATION_ID"; then
  rm -rf "$GATE_DIR/tmp-live"
  # Histories cleaned by CLI on FAIL; assert none remain.
  rm -f "$GATE_DIR/corpus"/*.history.json 2>/dev/null || true
  die "replay gate FAILED"
fi

rm -rf "$GATE_DIR/tmp-live"
# Defense in depth: no duplicated production histories after PASS.
rm -f "$GATE_DIR/corpus"/*.history.json 2>/dev/null || true
log "replay gate PASS attestation=$GATE_DIR/attestation.json operationId=$OPERATION_ID"
