#!/usr/bin/env bash
# Disposable restore drill for CI / local privileged testing (TA013.3).
# Performs real disposable PostgreSQL dump/restore when Docker is available.
# Reports Postgres and Temporal drills separately — never a collapsed PASS.
#
# Model B: database-only dumps (no global roles). SQL restore uses ON_ERROR_STOP.
# Exact capability + Git replacement proofs included as negative regressions.

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=lib.sh
source "${SCRIPT_DIR}/lib.sh"

REPORT_UNEXECUTED() {
  echo "Postgres recovery drill: UNEXECUTED ($1)"
  echo "Temporal recovery drill: UNEXECUTED"
  exit 0
}

ROOT="$(cd "$(dirname "$0")/../../../.." && pwd)"
if [[ ! -d "${ROOT}/agent-orchestration" ]]; then
  ROOT="${LEWO_REPO_ROOT:-}"
fi
[[ -n "${ROOT:-}" && -d "${ROOT}/agent-orchestration" ]] || REPORT_UNEXECUTED "repo root unavailable"
[[ -f "${ROOT}/agent-orchestration/dist/lifecycle/backup-manifest.js" ]] \
  || REPORT_UNEXECUTED "lifecycle dist not built (run npm run build)"

command -v restic >/dev/null 2>&1 || REPORT_UNEXECUTED "restic unavailable"
command -v node >/dev/null 2>&1 || REPORT_UNEXECUTED "node unavailable"
command -v docker >/dev/null 2>&1 || REPORT_UNEXECUTED "docker unavailable"
command -v git >/dev/null 2>&1 || REPORT_UNEXECUTED "git unavailable"
docker info >/dev/null 2>&1 || REPORT_UNEXECUTED "docker daemon unavailable"

PG_IMAGE="postgres:19.0-alpine@sha256:cac45fb483caee3668946088a1c0532db89d5285c28dbfeac889b4068296e06f"
ADMIN_TOOLS="${LEWO_TEMPORAL_ADMIN_TOOLS_IMAGE:-}"
if [[ -z "$ADMIN_TOOLS" && -f "${LEWO_TEMPORAL_RUNTIME_IMAGES_ENV:-/var/lib/lewo-agent-orchestration/temporal/runtime-images.env}" ]]; then
  # shellcheck disable=SC1090
  set -a; source "${LEWO_TEMPORAL_RUNTIME_IMAGES_ENV:-/var/lib/lewo-agent-orchestration/temporal/runtime-images.env}"; set +a
  ADMIN_TOOLS="${LEWO_TEMPORAL_ADMIN_TOOLS_IMAGE:-}"
fi
if [[ -z "$ADMIN_TOOLS" ]]; then
  ADMIN_TOOLS="${LEWO_DRILL_ADMIN_TOOLS_IMAGE:-temporalio/admin-tools:1.32.2@sha256:4a95866efba29d7e17ab012df5232795e8b0ad0f7d5f9d1ec4df321f7792a754}"
fi
if [[ ! "$ADMIN_TOOLS" =~ @sha256:[0-9a-f]{64}$ ]] && [[ ! "$ADMIN_TOOLS" =~ ^sha256:[0-9a-f]{64}$ ]]; then
  REPORT_UNEXECUTED "digest-pinned admin-tools image required"
fi

WORK="$(mktemp -d /tmp/lewo-restore-drill.XXXXXX)"
NET="lewo-restore-drill-net"
SRC_VOL="lewo-restore-drill-src-vol"
DST_VOL="lewo-restore-drill-dst-vol"
SRC_CTR="lewo-restore-drill-pg-src"
DST_CTR="lewo-restore-drill-pg-dst"

cleanup() {
  docker rm -f "$SRC_CTR" "$DST_CTR" >/dev/null 2>&1 || true
  docker volume rm -f "$SRC_VOL" "$DST_VOL" >/dev/null 2>&1 || true
  docker network rm "$NET" >/dev/null 2>&1 || true
  rm -rf "$WORK"
}
trap cleanup EXIT

docker network create "$NET" >/dev/null 2>&1 || true
docker volume create "$SRC_VOL" >/dev/null
docker volume create "$DST_VOL" >/dev/null

wait_pg() {
  local ctr="$1"
  for _ in $(seq 1 30); do
    docker exec "$ctr" pg_isready -U temporal >/dev/null 2>&1 && return 0
    sleep 1
  done
  return 1
}

init_temporal_source() {
  docker run -d --name "$SRC_CTR" --network "$NET" \
    -e POSTGRES_PASSWORD=drill \
    -e POSTGRES_USER=temporal \
    -e POSTGRES_DB=postgres \
    -v "$SRC_VOL":/var/lib/postgresql \
    "$PG_IMAGE" >/dev/null
  wait_pg "$SRC_CTR" || { echo "FAIL: source postgres not ready"; exit 1; }

  for db in temporal temporal_visibility; do
    docker exec "$SRC_CTR" psql -U temporal -d postgres -v ON_ERROR_STOP=1 -c \
      "SELECT 1 FROM pg_database WHERE datname='${db}'" | grep -q 1 \
      || docker exec "$SRC_CTR" psql -U temporal -d postgres -v ON_ERROR_STOP=1 -c \
        "CREATE DATABASE ${db};" >/dev/null
  done

  for db in temporal temporal_visibility; do
    versioned="/etc/temporal/schema/postgresql/v12/temporal/versioned"
    [[ "$db" == "temporal_visibility" ]] \
      && versioned="/etc/temporal/schema/postgresql/v12/visibility/versioned"
    out="$(docker run --rm --network "$NET" \
      -e SQL_PLUGIN=postgres12 \
      -e SQL_HOST="$SRC_CTR" \
      -e SQL_PORT=5432 \
      -e SQL_USER=temporal \
      -e SQL_PASSWORD=drill \
      --entrypoint /bin/sh \
      "$ADMIN_TOOLS" \
      -ec "temporal-sql-tool --plugin postgres12 --endpoint ${SRC_CTR} -p 5432 -u temporal --password drill \
        --db ${db} setup-schema -v 0.0; \
        temporal-sql-tool --plugin postgres12 --endpoint ${SRC_CTR} -p 5432 -u temporal --password drill \
        --db ${db} update-schema -d ${versioned}" 2>&1)" \
      || {
        if ! echo "$out" | grep -Eiq 'already exists|schema already|duplicate|relation .* already'; then
          echo "$out" >&2
          echo "FAIL: schema init for $db"
          exit 1
        fi
      }
    docker exec "$SRC_CTR" psql -U temporal -d "$db" -v ON_ERROR_STOP=1 -c \
      "CREATE TABLE IF NOT EXISTS lewo_drill_evidence(id text PRIMARY KEY); \
       INSERT INTO lewo_drill_evidence(id) VALUES ('${db}') ON CONFLICT DO NOTHING;" \
      >/dev/null
  done
}

init_temporal_source

STAGE="${WORK}/stage"
mkdir -p "$STAGE"/{temporal,filesystem/cap,git,deployment}

# Model B: database-only dumps (no global roles / passwords in backup authority).
for db in temporal temporal_visibility; do
  docker exec "$SRC_CTR" pg_dump -U temporal -d "$db" --clean --if-exists --no-owner --no-acl \
    >"$STAGE/temporal/${db}.sql" \
    || { echo "FAIL: pg_dump from source for $db"; exit 1; }
  [[ -s "$STAGE/temporal/${db}.sql" ]] || { echo "FAIL: empty dump for $db"; exit 1; }
done

printf '%s\n' \
  '{"consistencyBoundary":"workers-and-temporal-quiesced","databases":["temporal","temporal_visibility"],"format":"pg_dump_databases","includesGlobalRoles":false,"roleAuthority":"ansible-provisioned"}' \
  >"$STAGE/temporal/cluster-meta.json"

docker rm -f "$SRC_CTR" >/dev/null
docker volume rm -f "$SRC_VOL" >/dev/null

export RESTIC_REPOSITORY="${WORK}/restic-repo"
export RESTIC_PASSWORD="drill-only-not-for-production"
mkdir -p "$RESTIC_REPOSITORY"
restic init >/dev/null

# Deterministic Git setup — never depend on init.defaultBranch.
mkdir -p "${WORK}/gitrepo"
git -C "${WORK}/gitrepo" init -b main -q
git -C "${WORK}/gitrepo" config user.email "drill@lewo.local"
git -C "${WORK}/gitrepo" config user.name "drill"
printf '%s\n' "content" >"${WORK}/gitrepo/README"
git -C "${WORK}/gitrepo" add README
git -C "${WORK}/gitrepo" commit -qm "init"
git -C "${WORK}/gitrepo" branch lewo-accepted
printf '%s\n' '{"repositoryType":"non-bare","gitDirRelative":".git"}' >"$STAGE/git/repository-meta.json"
tar -C "${WORK}/gitrepo" -cf "$STAGE/git/repository.tar" .git
cp -a "$STAGE/git/repository.tar" "$STAGE/git/git-dir.tar"

# Empty retention ledger (integrity-checked) for backup capability set.
ROOT="$ROOT" STAGE="$STAGE" node <<'NODE'
const fs = require("fs");
const path = require("path");
const { requiredCapabilityMemberPrefixes } = require(
  process.env.ROOT + "/agent-orchestration/dist/lifecycle/backup-manifest.js"
);
for (const prefix of requiredCapabilityMemberPrefixes()) {
  const directory = path.join(process.env.STAGE, prefix);
  fs.mkdirSync(directory, { recursive: true });
  fs.writeFileSync(path.join(directory, ".lewo-capability-present"), "cap-" + path.basename(directory) + "\n");
}
const {
  emptyScopeRetentionLedger,
} = require(process.env.ROOT + "/agent-orchestration/dist/lifecycle/scope-retention-authority.js");
const ledger = emptyScopeRetentionLedger({
  namespace: "lewo-agent-production",
  updatedAtUtc: "2026-08-07T00:00:00.000Z",
});
fs.writeFileSync(
  path.join(process.env.STAGE, "deployment/scope-retention-authority-ledger.json"),
  JSON.stringify(ledger, null, 2) + "\n",
);
NODE

cat >"$STAGE/deployment/meta.json" <<'EOF'
{
  "applicationReleaseSha": "abcdef1",
  "temporalServerVersion": "1.32.2",
  "temporalServerImageRef": "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
  "postgresImage": "postgres:19.0-alpine@sha256:cac45fb483caee3668946088a1c0532db89d5285c28dbfeac889b4068296e06f",
  "temporalNamespace": "lewo-agent-production",
  "repositoryKey": "default",
  "commitTargetRef": "refs/heads/main",
  "pinsChecksum": "deadbeef",
  "backupId": "drill",
  "createdAtUtc": "2026-08-07T00:00:00.000Z"
}
EOF

ROOT="$ROOT" STAGE="$STAGE" node <<'NODE'
const fs = require("fs");
const path = require("path");
const crypto = require("crypto");
const {
  buildBackupManifest,
  canonicalizeManifest,
  verifyManifestAgainstTree,
  annotateCapabilityMembers,
} = require(process.env.ROOT + "/agent-orchestration/dist/lifecycle/backup-manifest.js");
const stage = process.env.STAGE;
function walk(dir, base = dir) {
  const out = [];
  for (const ent of fs.readdirSync(dir, { withFileTypes: true })) {
    const abs = path.join(dir, ent.name);
    if (ent.isSymbolicLink()) continue;
    if (ent.isDirectory()) out.push(...walk(abs, base));
    else if (ent.isFile()) {
      const rel = path.relative(base, abs).split(path.sep).join("/");
      const buf = fs.readFileSync(abs);
      out.push({ relativePath: rel, sha256: crypto.createHash("sha256").update(buf).digest("hex"), bytes: buf.length });
    }
  }
  return out;
}
const members = annotateCapabilityMembers(walk(stage).filter((m) => m.relativePath !== "MANIFEST.json"));
const manifest = buildBackupManifest({
  createdAtUtc: "2026-08-07T00:00:00.000Z",
  backupId: "drill",
  applicationReleaseSha: "abcdef1",
  temporalServerVersion: "1.32.2",
  temporalServerImageRef: "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
  postgresImage: "postgres:19.0-alpine@sha256:cac45fb483caee3668946088a1c0532db89d5285c28dbfeac889b4068296e06f",
  temporalNamespace: "lewo-agent-production",
  repositoryKey: "default",
  commitTargetRef: "refs/heads/main",
  pinsChecksum: "deadbeef",
  members,
});
fs.writeFileSync(path.join(stage, "MANIFEST.json"), canonicalizeManifest(manifest));
const v = verifyManifestAgainstTree({ manifest, stageRoot: stage });
if (!v.ok) { console.error(v.reason); process.exit(2); }
NODE

restic backup --tag "lewo-agent-orchestration" --tag "backup-id:drill" "$STAGE" >/dev/null
restic check >/dev/null

RESTORE="${WORK}/restore"
mkdir -p "$RESTORE"
SNAP="$(restic snapshots --tag backup-id:drill --json | node -e 'let d="";process.stdin.on("data",c=>d+=c);process.stdin.on("end",()=>{const j=JSON.parse(d);if(!j.length)process.exit(2);console.log(j[j.length-1].id);})')"
restic restore "$SNAP" --target "$RESTORE" >/dev/null
STAGE_ROOT="$(dirname "$(find "$RESTORE" -name MANIFEST.json | head -n1)")"

ROOT="$ROOT" node -e '
const fs=require("fs");
const {verifyManifestAgainstTree}=require(process.env.ROOT+"/agent-orchestration/dist/lifecycle/backup-manifest.js");
const m=JSON.parse(fs.readFileSync(process.argv[1],"utf8"));
const r=verifyManifestAgainstTree({manifest:m, stageRoot:process.argv[2]});
if(!r.ok){console.error(r.reason); process.exit(2);}
' "$(find "$RESTORE" -name MANIFEST.json | head -n1)" "$STAGE_ROOT"

# Exact Git restore into fresh target (no overlay on corrupt repo).
GIT_RESTORE="${WORK}/restored-repo"
mkdir -p "$GIT_RESTORE"
tar -xf "${STAGE_ROOT}/git/repository.tar" -C "$GIT_RESTORE"
git -C "$GIT_RESTORE" rev-parse --git-dir >/dev/null
git -C "$GIT_RESTORE" fsck
git -C "$GIT_RESTORE" rev-parse "refs/heads/main^{commit}" >/dev/null
[[ -f "$GIT_RESTORE/.git/refs/heads/lewo-accepted" ]] \
  || { echo "FAIL: committed-but-unpushed ref missing"; exit 1; }

# Negative: destination Git with stale ref absent from backup must not survive swap.
GIT_STALE="${WORK}/stale-git-dest"
mkdir -p "$GIT_STALE"
git -C "$GIT_STALE" init -b main -q
git -C "$GIT_STALE" config user.email "stale@lewo.local"
git -C "$GIT_STALE" config user.name "stale"
printf '%s\n' "stale" >"${GIT_STALE}/STALE"
git -C "$GIT_STALE" add STALE
git -C "$GIT_STALE" commit -qm "stale"
git -C "$GIT_STALE" branch stale-only-ref
GIT_TMP="${WORK}/git-exact-tmp"
rm -rf "$GIT_TMP"
mkdir -p "$GIT_TMP"
tar -xf "${STAGE_ROOT}/git/repository.tar" -C "$GIT_TMP"
GIT_OLD="${WORK}/git-exact-old"
rm -rf "$GIT_OLD"
mv -T "$GIT_STALE" "$GIT_OLD"
mv -T "$GIT_TMP" "$GIT_STALE"
git -C "$GIT_STALE" show-ref --verify --quiet refs/heads/stale-only-ref \
  && { echo "FAIL: stale git ref survived exact restore"; exit 1; }
git -C "$GIT_STALE" show-ref --verify --quiet refs/heads/lewo-accepted \
  || { echo "FAIL: backup unpushed ref missing after exact restore"; exit 1; }

# Exact capability restore: stale destination file absent from backup must vanish.
CAP_DEST="${WORK}/cap-dest"
mkdir -p "$CAP_DEST/artifacts.workspace"
printf '%s\n' "stale-capability-file" >"$CAP_DEST/artifacts.workspace/STALE_ONLY"
CAP_TMP="${WORK}/cap-exact-tmp"
rm -rf "$CAP_TMP"
mkdir -p "$CAP_TMP"
if command -v rsync >/dev/null 2>&1; then
  rsync -a --safe-links "${STAGE_ROOT}/filesystem/cap/" "${CAP_TMP}/"
else
  tar -C "${STAGE_ROOT}/filesystem/cap" -cf - . | tar -C "$CAP_TMP" -xf -
fi
CAP_OLD="${WORK}/cap-exact-old"
rm -rf "$CAP_OLD"
mv -T "$CAP_DEST" "$CAP_OLD"
mv -T "$CAP_TMP" "$CAP_DEST"
[[ ! -e "$CAP_DEST/artifacts.workspace/STALE_ONLY" ]] \
  || { echo "FAIL: stale capability file survived exact restore"; exit 1; }
[[ -f "$CAP_DEST/artifacts.workspace/.lewo-capability-present" ]] \
  || { echo "FAIL: expected capability marker missing after exact restore"; exit 1; }

# Fresh empty postgres — then plant stale objects, then exact DROP+CREATE restore.
docker run -d --name "$DST_CTR" --network "$NET" \
  -e POSTGRES_PASSWORD=drill \
  -e POSTGRES_USER=temporal \
  -e POSTGRES_DB=postgres \
  -v "$DST_VOL":/var/lib/postgresql \
  "$PG_IMAGE" >/dev/null
wait_pg "$DST_CTR" || { echo "FAIL: destination postgres not ready"; exit 1; }

if docker exec "$DST_CTR" psql -U temporal -d postgres -tAc \
  "SELECT datname FROM pg_database WHERE datname IN ('temporal','temporal_visibility')" \
  | grep -Eq 'temporal'; then
  echo "FAIL: destination unexpectedly pre-created Temporal DBs"
  exit 1
fi

# Destination state containing objects ABSENT from the backup (negative proof).
for db in temporal temporal_visibility; do
  docker exec "$DST_CTR" psql -U temporal -d postgres -v ON_ERROR_STOP=1 -c \
    "CREATE DATABASE ${db};" >/dev/null
  docker exec "$DST_CTR" psql -U temporal -d "$db" -v ON_ERROR_STOP=1 -c \
    "CREATE SCHEMA stale_restore_test; CREATE TABLE stale_restore_test.stale_restore_test(id int);" \
    >/dev/null
done

# Same operational primitive as production restore.sh (lib.sh).
export LEWO_PG_PSQL_DOCKER_CTR="$DST_CTR"
lewo_restore_temporal_databases_exact \
  "${STAGE_ROOT}/temporal/temporal.sql" \
  "${STAGE_ROOT}/temporal/temporal_visibility.sql"

# Negative: SQL statement error => restore FAIL under ON_ERROR_STOP.
if docker exec -i "$DST_CTR" psql -U temporal -d temporal -v ON_ERROR_STOP=1 \
  <<<"SELECT 1; SELECT * FROM definitely_missing_relation_lewo_drill;" \
  >/dev/null 2>&1; then
  echo "FAIL: expected ON_ERROR_STOP to fail on SQL error"
  exit 1
fi

docker exec "$DST_CTR" psql -U temporal -d postgres -v ON_ERROR_STOP=1 -tAc \
  "SELECT datname FROM pg_database WHERE datname IN ('temporal','temporal_visibility') ORDER BY 1" \
  | tr -d ' ' | grep -qx 'temporal' \
  || { echo "FAIL: temporal db missing after restore-only dump"; exit 1; }
docker exec "$DST_CTR" psql -U temporal -d postgres -v ON_ERROR_STOP=1 -tAc \
  "SELECT 1 FROM pg_database WHERE datname='temporal_visibility'" | grep -q 1 \
  || { echo "FAIL: temporal_visibility missing after restore-only dump"; exit 1; }

for db in temporal temporal_visibility; do
  docker exec "$DST_CTR" psql -U temporal -d "$db" -v ON_ERROR_STOP=1 -tAc \
    "SELECT 1 FROM lewo_drill_evidence WHERE id='${db}'" | grep -q 1 \
    || { echo "FAIL: evidence table missing in $db"; exit 1; }
  # Stale objects planted before exact restore must be gone.
  if docker exec "$DST_CTR" psql -U temporal -d "$db" -v ON_ERROR_STOP=1 -tAc \
    "SELECT 1 FROM pg_namespace WHERE nspname='stale_restore_test'" | grep -q 1; then
    echo "FAIL: stale_restore_test schema survived exact restore in $db"
    exit 1
  fi
  if docker exec "$DST_CTR" psql -U temporal -d "$db" -v ON_ERROR_STOP=1 -tAc \
    "SELECT 1 FROM information_schema.tables WHERE table_name='stale_restore_test'" \
    | grep -q 1; then
    echo "FAIL: stale_restore_test table survived exact restore in $db"
    exit 1
  fi
done

POSTGRES_RESULT="PASS"
echo "Postgres recovery drill: ${POSTGRES_RESULT}"
echo "Temporal recovery drill: UNEXECUTED"
printf '%s\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)" >"${WORK}/drill-postgres.timestamp"
exit 0
