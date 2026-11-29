#!/usr/bin/env bash
# Transactional immutable application release switch (TA013.3).
# Single authoritative switch algorithm used by Ansible and operators.
# Success is published ONLY after Temporal ready + seven Worker pollers.
#
# Deployment operation model:
#   fresh enumeration → fresh histories → golden+live → replay →
#   operation-scoped attestation → validate → switch

set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=lib.sh
source "${SCRIPT_DIR}/lib.sh"

CANDIDATE_SHA=""
SOURCE=""

while [[ $# -gt 0 ]]; do
  case "$1" in
    --sha) CANDIDATE_SHA="$2"; shift 2 ;;
    --source) SOURCE="$2"; shift 2 ;;
    *) die "unknown arg: $1" ;;
  esac
done

[[ "$CANDIDATE_SHA" =~ ^[0-9a-f]{7,64}$ ]] || die "invalid sha"
[[ -n "$SOURCE" && -d "$SOURCE" ]] || die "source required"

NODE_BIN="${LEWO_NODE_BIN:-${LEWO_RELEASE_ROOT}/tools/node-v${LEWO_NODE_VERSION:-26.13.1}/bin/node}"
CLI="${LEWO_LIFECYCLE_CLI:-${LEWO_LIFECYCLE_LIB}/lifecycle-cli.cjs}"
NODE_PREFIX="${LEWO_RELEASE_ROOT}/tools/node-v${LEWO_NODE_VERSION:-26.13.1}"

acquire_lock deploy-switch "deploy-release.sh"
trap 'release_lock' EXIT

OPERATION_ID="deploy-$(date -u +%Y%m%dT%H%M%SZ)-$$-$RANDOM"
DEST="${LEWO_RELEASE_ROOT}/releases/${CANDIDATE_SHA}"
CURRENT_LINK="${LEWO_RELEASE_ROOT}/current"
PREVIOUS="$(readlink -f "$CURRENT_LINK" 2>/dev/null || true)"
STATE_DIR="${LEWO_STATE_DIR}/deploy-gate"
GATE_DIR="${STATE_DIR}/attempts/${OPERATION_ID}"
mkdir -p "$STATE_DIR" "${STATE_DIR}/attempts"

write_deploy_state() {
  local result="$1"
  local state="$2"
  cat >"${STATE_DIR}/last-deploy.json.tmp" <<EOF
{
  "releaseSha": "${CANDIDATE_SHA}",
  "operationId": "${OPERATION_ID}",
  "switchedAtUtc": "$(date -u +%Y-%m-%dT%H:%M:%SZ)",
  "result": "${result}",
  "operationalState": "${state}",
  "previous": "$(basename "${PREVIOUS:-}")"
}
EOF
  mv -f "${STATE_DIR}/last-deploy.json.tmp" "${STATE_DIR}/last-deploy.json"
}

write_deploy_state "in_progress" "gating"

PROVE_ARGS=(prove-source-identity --source "$SOURCE" --candidate-sha "$CANDIDATE_SHA")
if [[ -n "${LEWO_INDEPENDENT_SOURCE_SHA:-}" ]]; then
  PROVE_ARGS+=(--independent-expected-sha "$LEWO_INDEPENDENT_SOURCE_SHA")
fi
SOURCE_IDENTITY="$("$NODE_BIN" "$CLI" "${PROVE_ARGS[@]}" | \
  "$NODE_BIN" -e 'let d="";process.stdin.on("data",c=>d+=c);process.stdin.on("end",()=>{const j=JSON.parse(d);if(!j.ok)process.exit(2);process.stdout.write(j.sourceIdentity)})')" \
  || { write_deploy_state "failed" "failed_pre_switch"; die "source identity proof failed"; }

if [[ -d "$DEST" ]]; then
  log "immutable release already present: $DEST — verifying reuse (never mutate)"
  "$NODE_BIN" "$CLI" decide-release-reuse \
    --existing "$DEST" \
    --source "$SOURCE" \
    --candidate-sha "$CANDIDATE_SHA" \
    || { write_deploy_state "failed" "failed_pre_switch"; die "release reuse verification failed"; }
else
  STAGE_TMP="${LEWO_RELEASE_ROOT}/releases/.staging-${CANDIDATE_SHA}.$$"
  rm -rf "$STAGE_TMP"
  log "staging candidate into temporary directory"
  mkdir -p "${LEWO_RELEASE_ROOT}/releases"
  cp -a "$SOURCE" "$STAGE_TMP"
  chown -R root:root "$STAGE_TMP"

  if [[ -d "${STAGE_TMP}/agent-orchestration/node_modules" ]]; then
    rm -rf "${STAGE_TMP}/agent-orchestration/node_modules"
  fi
  # Option B: always reconstruct runtime deps from package-lock under pinned Node.
  # Never reuse an existing unverified node_modules tree.
  (cd "${STAGE_TMP}/agent-orchestration" && "${NODE_PREFIX}/bin/npm" ci --omit=dev)
  (cd "${STAGE_TMP}/agent-orchestration" && "${NODE_PREFIX}/bin/npm" run check) \
    || { write_deploy_state "failed" "failed_pre_switch"; die "candidate package checks failed; current unchanged"; }

  "$NODE_BIN" "$CLI" write-release-manifest \
    --release-root "$STAGE_TMP" \
    --release-sha "$CANDIDATE_SHA" \
    --source-identity "$SOURCE_IDENTITY" \
    || { write_deploy_state "failed" "failed_pre_switch"; die "release manifest write failed"; }

  mv -T "$STAGE_TMP" "$DEST"
fi

# Always rebuild runtime dependencies before check/replay — never trust existing tree.
rm -rf "${DEST}/agent-orchestration/node_modules"
(cd "${DEST}/agent-orchestration" && "${NODE_PREFIX}/bin/npm" ci --omit=dev)
(cd "${DEST}/agent-orchestration" && "${NODE_PREFIX}/bin/npm" run check) \
  || { write_deploy_state "failed" "failed_pre_switch"; die "candidate package checks failed"; }

"${SCRIPT_DIR}/replay-gate.sh" \
  --candidate-sha "$CANDIDATE_SHA" \
  --candidate-root "$DEST" \
  --gate-dir "$GATE_DIR" \
  --operation-id "$OPERATION_ID" \
  || { write_deploy_state "failed" "failed_pre_switch"; die "replay gate failed; current unchanged"; }

ATTEST="${GATE_DIR}/attestation.json"
[[ -f "$ATTEST" ]] || die "operation attestation missing"
EXPECTED_CORPUS="${GATE_DIR}/expected-corpus.json"
[[ -f "$EXPECTED_CORPUS" ]] || die "independent expected corpus authority missing"

BUNDLE_DIGEST="$("$NODE_BIN" "$CLI" digest-workflow-bundle --candidate-root "${DEST}/agent-orchestration")"
# Independently derived expected digest/count — never read from the attestation.
read -r CORPUS_DIGEST HISTORIES_REPLAYED < <("$NODE_BIN" -e '
const fs=require("fs");
const e=JSON.parse(fs.readFileSync(process.argv[1],"utf8"));
if(!e.corpusDigest||typeof e.historiesReplayed!=="number") process.exit(2);
process.stdout.write(`${e.corpusDigest} ${e.historiesReplayed}\n`);
' "$EXPECTED_CORPUS")

"$NODE_BIN" "$CLI" validate-attestation \
  --attestation "$ATTEST" \
  --candidate-sha "$CANDIDATE_SHA" \
  --bundle-digest "$BUNDLE_DIGEST" \
  --operation-id "$OPERATION_ID" \
  --corpus-digest "$CORPUS_DIGEST" \
  --histories-replayed "$HISTORIES_REPLAYED" \
  || { write_deploy_state "failed" "failed_pre_switch"; die "typed attestation validation failed"; }

# Histories already deleted by replay-gate; refuse switch if any remain.
if compgen -G "${GATE_DIR}/corpus/*.history.json" > /dev/null; then
  write_deploy_state "failed" "failed_pre_switch"
  die "temporary Event Histories remain after gate; refusing switch"
fi

write_deploy_state "in_progress" "switching"
ln -sfn "$DEST" "${CURRENT_LINK}.new"
mv -Tf "${CURRENT_LINK}.new" "$CURRENT_LINK"
printf '%s\n' "$CANDIDATE_SHA" >"${LEWO_STATE_DIR}/current-release.sha"
if [[ -n "$PREVIOUS" ]]; then
  basename "$PREVIOUS" >"${LEWO_STATE_DIR}/previous-release.sha"
fi
cp -a "$ATTEST" "${STATE_DIR}/last-success-attestation.json"

write_deploy_state "in_progress" "post_switch_verify"
if services_enabled; then
  log "restarting Workers in controlled order"
  systemctl_safe restart lewo-agent-orchestration.target
  systemctl_safe is-active --quiet lewo-temporal-ready.target \
    || { write_deploy_state "failed" "failed_post_switch"; die "Temporal not ready after switch"; }
  verify_worker_pollers \
    || { write_deploy_state "failed" "failed_post_switch"; die "Worker poller verification failed"; }
else
  log "services disabled; symlink switched but Workers not restarted"
fi

write_deploy_state "success" "success"
log "deploy success sha=$CANDIDATE_SHA operationId=$OPERATION_ID"
