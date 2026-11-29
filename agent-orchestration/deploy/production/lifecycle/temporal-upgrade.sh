#!/usr/bin/env bash
# Controlled Temporal Server / schema upgrade automation (TA013.3).
# Canonical image authority: runtime-images.env consumed by Compose.
# Schema before binary. Single minor hop only. No auto schema downgrade.

set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=lib.sh
source "${SCRIPT_DIR}/lib.sh"

DECLARED_CURRENT=""
TARGET=""
TARGET_IMAGE_REF=""
TARGET_ADMIN_TOOLS_IMAGE=""
EXPLICIT_STEPS=""
OBSERVED_CURRENT=""

while [[ $# -gt 0 ]]; do
  case "$1" in
    --declared-current) DECLARED_CURRENT="$2"; shift 2 ;;
    --target) TARGET="$2"; shift 2 ;;
    --target-image-ref) TARGET_IMAGE_REF="$2"; shift 2 ;;
    --target-admin-tools-image) TARGET_ADMIN_TOOLS_IMAGE="$2"; shift 2 ;;
    --observed-current) OBSERVED_CURRENT="$2"; shift 2 ;;
    --steps)
      die "multi-hop --steps removed; one invocation = one patch/minor hop (re-invoke after readiness)"
      ;;
    *) die "unknown arg: $1" ;;
  esac
done

[[ -n "$DECLARED_CURRENT" && -n "$TARGET" && -n "$TARGET_IMAGE_REF" ]] \
  || die "declared-current, target, and target-image-ref required"
[[ "$TARGET_IMAGE_REF" =~ ^sha256:[0-9a-f]{64}$ ]] || die "target image must be sha256 digest Id"
[[ "$TARGET" != "latest" && "$DECLARED_CURRENT" != "latest" ]] || die "latest forbidden"
TARGET_ADMIN_TOOLS_IMAGE="${TARGET_ADMIN_TOOLS_IMAGE:-${LEWO_TEMPORAL_ADMIN_TOOLS_IMAGE_REF:-}}"
[[ -n "$TARGET_ADMIN_TOOLS_IMAGE" && "$TARGET_ADMIN_TOOLS_IMAGE" != "latest" ]] \
  || die "target admin-tools image required (immutable)"
if [[ ! "$TARGET_ADMIN_TOOLS_IMAGE" =~ @sha256:[0-9a-f]{64}$ ]] \
  && [[ ! "$TARGET_ADMIN_TOOLS_IMAGE" =~ ^sha256:[0-9a-f]{64}$ ]]; then
  die "target admin-tools image must be digest-pinned (@sha256:… or sha256:…)"
fi

RUNTIME_ENV="${LEWO_TEMPORAL_RUNTIME_IMAGES_ENV}"
TEMPORAL_CTR="${LEWO_TEMPORAL_CONTAINER_NAME:-${LEWO_TEMPORAL_COMPOSE_PROJECT}-temporal-1}"

acquire_lock temporal-upgrade "temporal-upgrade.sh"
trap 'release_lock' EXIT

NODE_BIN="${LEWO_NODE_BIN:-${LEWO_RELEASE_ROOT}/tools/node-v${LEWO_NODE_VERSION:-26.13.1}/bin/node}"
CLI="${LEWO_LIFECYCLE_CLI:-${LEWO_LIFECYCLE_LIB}/lifecycle-cli.cjs}"

if [[ -z "$OBSERVED_CURRENT" ]]; then
  if [[ -n "${LEWO_FAKE_DOCKER:-}" ]]; then
    OBSERVED_CURRENT="$("$LEWO_FAKE_DOCKER" inspect-version "$TEMPORAL_CTR")"
  else
    OBSERVED_CURRENT="$(docker inspect --format '{{index .Config.Labels "io.temporal.server.version"}}' "$TEMPORAL_CTR" 2>/dev/null || true)"
    if [[ -z "$OBSERVED_CURRENT" ]]; then
      OBSERVED_CURRENT="$(docker exec "$TEMPORAL_CTR" /bin/temporal-server --version 2>/dev/null | awk '{print $NF}' || true)"
    fi
  fi
fi
[[ -n "$OBSERVED_CURRENT" ]] || die "could not observe running Temporal version"

PLAN_ARGS=(
  temporal-upgrade-plan
  --observed "$OBSERVED_CURRENT"
  --declared "$DECLARED_CURRENT"
  --target "$TARGET"
  --server-image "$TARGET_IMAGE_REF"
  --admin-tools-image "$TARGET_ADMIN_TOOLS_IMAGE"
)
PLAN_JSON="$("$NODE_BIN" "$CLI" "${PLAN_ARGS[@]}")" || die "upgrade path rejected"
log "upgrade plan: $PLAN_JSON"

read -r HOP_SERVER HOP_ADMIN HOP_VERSION < <("$NODE_BIN" -e '
const plan = JSON.parse(process.argv[1]);
const targetServer = process.argv[2];
const targetAdmin = process.argv[3];
if (!plan.hops || plan.hops.length !== 1) {
  console.error("upgrade plan must contain exactly one hop");
  process.exit(2);
}
const hop = plan.hops[0];
process.stdout.write(`${hop.serverImageRef} ${hop.adminToolsImageRef} ${hop.version}\n`);
' "$PLAN_JSON" "$TARGET_IMAGE_REF" "$TARGET_ADMIN_TOOLS_IMAGE")

[[ -n "$HOP_SERVER" && -n "$HOP_ADMIN" && -n "$HOP_VERSION" ]] \
  || die "upgrade plan produced no executable hop images"

[[ -f "${LEWO_STATE_DIR}/backup-success/last-success.timestamp" ]] \
  || die "missing fresh backup marker blocks upgrade"
BACKUP_AGE_HOURS="$("$NODE_BIN" "$CLI" backup-age-hours --timestamp-file "${LEWO_STATE_DIR}/backup-success/last-success.timestamp")"
"$NODE_BIN" "$CLI" assert-backup-fresh --age-hours "$BACKUP_AGE_HOURS" --max-hours 24 \
  || die "backup not fresh enough for upgrade"

PG_MAJOR_OBS="${LEWO_POSTGRES_MAJOR:-16}"
PG_MAJOR_TGT="${LEWO_POSTGRES_TARGET_MAJOR:-$PG_MAJOR_OBS}"
"$NODE_BIN" "$CLI" assert-postgres-major --observed "$PG_MAJOR_OBS" --target "$PG_MAJOR_TGT" \
  || die "PostgreSQL major upgrade refused"

quiesce_workers

if [[ -f "$RUNTIME_ENV" ]]; then
  CURRENT_SERVER="$("$NODE_BIN" "$CLI" parse-runtime-images-env --file "$RUNTIME_ENV" | "$NODE_BIN" -e 'let d="";process.stdin.on("data",c=>d+=c);process.stdin.on("end",()=>{const j=JSON.parse(d);process.stdout.write(j.serverImageRef||"")})')"
  if [[ -n "${LEWO_REQUIRE_CURRENT_IMAGE_MATCH:-true}" && "${LEWO_REQUIRE_CURRENT_IMAGE_MATCH}" == "true" ]]; then
    OBSERVED_IMAGE=""
    if [[ -n "${LEWO_FAKE_DOCKER:-}" ]]; then
      OBSERVED_IMAGE="$("$LEWO_FAKE_DOCKER" inspect-image "$TEMPORAL_CTR")"
    else
      OBSERVED_IMAGE="$(docker inspect --format '{{.Image}}' "$TEMPORAL_CTR")"
    fi
    [[ "$OBSERVED_IMAGE" == "$CURRENT_SERVER" ]] \
      || die "current-image mismatch blocks upgrade (running=$OBSERVED_IMAGE env=$CURRENT_SERVER)"
  fi
fi

run_schema() {
  local db="$1"
  local versioned="$2"
  log "schema upgrade for $db using admin-tools image $HOP_ADMIN"
  if [[ -n "${LEWO_FAKE_DOCKER:-}" ]]; then
    "$LEWO_FAKE_DOCKER" schema-migrate --image "$HOP_ADMIN" --db "$db" --dir "$versioned" \
      || die "schema $db failed; binary NOT switched"
    return 0
  fi
  docker run --rm --network "${LEWO_TEMPORAL_COMPOSE_PROJECT}_temporal-internal" \
    -e SQL_PLUGIN=postgres12 \
    -e SQL_HOST=postgres \
    -e SQL_PORT=5432 \
    -e SQL_USER=temporal \
    -v "${LEWO_BASE}/temporal/secrets/postgres_password:/run/secrets/postgres_password:ro" \
    --entrypoint /bin/sh \
    "$HOP_ADMIN" \
    -ec "
      PGPASSWORD=\$(cat /run/secrets/postgres_password)
      temporal-sql-tool --plugin postgres12 --endpoint postgres -p 5432 -u temporal --password \"\$PGPASSWORD\" \
        --db ${db} update-schema -d ${versioned}
    " || die "schema $db failed; binary NOT switched"
}

log "upgrade hop → $HOP_VERSION (server=$HOP_SERVER admin=$HOP_ADMIN)"
run_schema temporal /etc/temporal/schema/postgresql/v12/temporal/versioned
run_schema temporal_visibility /etc/temporal/schema/postgresql/v12/visibility/versioned

"$NODE_BIN" "$CLI" write-runtime-images-env \
  --out "$RUNTIME_ENV" \
  --server "$HOP_SERVER" \
  --admin-tools "$HOP_ADMIN"

if [[ -n "${LEWO_FAKE_DOCKER:-}" ]]; then
  "$LEWO_FAKE_DOCKER" switch-image --container "$TEMPORAL_CTR" --image "$HOP_SERVER" \
    || die "binary switch failed"
  RUNNING_IMAGE="$("$LEWO_FAKE_DOCKER" inspect-image "$TEMPORAL_CTR")"
else
  systemctl_safe stop lewo-temporal-server.service || die "failed to stop Temporal for binary switch"
  systemctl_safe start lewo-temporal-server.service || die "failed to start target Temporal"
  systemctl_safe start lewo-temporal-ready.target
  RUNNING_IMAGE="$(docker inspect --format '{{.Image}}' "$TEMPORAL_CTR")"
fi

"$NODE_BIN" "$CLI" assert-running-image --observed "$RUNNING_IMAGE" --target "$HOP_SERVER" \
  || die "running image != hop target; refusing success (old binary still running)"

if [[ -x "${LEWO_BASE}/temporal/temporal-ready-probe.sh" ]]; then
  "${LEWO_BASE}/temporal/temporal-ready-probe.sh" \
    || die "readiness failed; Workers remain stopped"
elif [[ -n "${LEWO_FAKE_DOCKER:-}" ]]; then
  "$LEWO_FAKE_DOCKER" readiness --container "$TEMPORAL_CTR" || die "readiness failed; Workers remain stopped"
fi

if services_enabled; then
  systemctl_safe start lewo-agent-orchestration.target
fi

mkdir -p "${LEWO_STATE_DIR}/temporal-upgrade"
cat >"${LEWO_STATE_DIR}/temporal-upgrade/last-success.json" <<EOF
{
  "from": "${DECLARED_CURRENT}",
  "to": "${HOP_VERSION}",
  "imageRef": "${HOP_SERVER}",
  "adminToolsImage": "${HOP_ADMIN}",
  "steps": ${PLAN_JSON},
  "completedAtUtc": "$(date -u +%Y-%m-%dT%H:%M:%SZ)",
  "schemaDowngrade": false
}
EOF
log "temporal upgrade success $DECLARED_CURRENT -> $HOP_VERSION"
