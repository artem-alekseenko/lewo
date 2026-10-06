#!/usr/bin/env bash
# Isolated encrypted PostgreSQL restore drill (T288, quickstart §11, ADR-0006).
#
# Restores a daily-style encrypted pg_dump into an isolated non-production
# database, verifies checksum + PostgreSQL major 18, runs integrity and
# owner-isolation checks, and emits RPO≤24h / RTO≤4h measurement hooks.
# RTO is the elapsed time through restore, required verification, and any
# cleanup needed before the isolated target is considered recovered.
#
# Secrets, tokens, dump contents, and key material are never printed.

set -euo pipefail

usage() {
  cat <<'EOF'
Usage:
  deploy/scripts/restore-test.sh
      Encrypted dump/restore into the isolated target, then integrity
      and owner-isolation checks. RTO includes those verification steps
      and required isolated-target cleanup.
  deploy/scripts/restore-test.sh --topology-only
      Repository topology checks only (compose recovery profile, pin, script).

Environment:
  LEWO_RESTORE_PGHOST / PGHOST          Isolated restore host (required unless --topology-only)
  LEWO_RESTORE_PGPORT / PGPORT          Default 5432
  LEWO_RESTORE_PGUSER / PGUSER          Default lewo_migrate
  LEWO_RESTORE_PGDATABASE / PGDATABASE  Default lewo
  PGPASSWORD / LEWO_POSTGRES_PASSWORD   Authentication secret (never printed)
  LEWO_RESTORE_BACKUP_PATH              Optional existing ciphertext (.enc)
  LEWO_RESTORE_BACKUP_CHECKSUM_PATH     Independent SHA-256 sidecar or manifest
                                        (required with a supplied backup)
  LEWO_RESTORE_BACKUP_TAKEN_AT          Optional RFC3339 UTC backup timestamp
  LEWO_RESTORE_KEY_FILE                 Optional AES key file (ephemeral if unset)
  LEWO_RESTORE_REPORT_PATH              Optional machine-readable report path
  LEWO_RESTORE_REPORT_DIR               Compose: writable host report directory
  LEWO_RESTORE_DOCKER_NETWORK           Docker network when matching PostgreSQL 18
                                        client tools are absent

A supplied backup fails closed unless an independently produced checksum sidecar
(.sha256) or LEWO_RESTORE_BACKUP_CHECKSUM_PATH is present and verifies before
decrypt. Compose remaps host backup/key/checksum/report paths onto
/restore/incoming/* and /restore/outgoing as documented in
deploy/compose.recovery.yaml.
EOF
}

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
if [[ "${SCRIPT_DIR}" == "/" ]]; then
  REPO_ROOT=""
else
  REPO_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"
fi
COMPOSE_FILE="${REPO_ROOT}/deploy/compose.yaml"
RECOVERY_FILE="${REPO_ROOT}/deploy/compose.recovery.yaml"
RESTORE_SCRIPT="${REPO_ROOT}/deploy/scripts/restore-test.sh"
PG_IMAGE_PIN="postgres:18.4@sha256:3a82e1f56c8f0f5616a11103ac3d47e632c3938698946a7ad26da0df1334744a"
PG_MAJOR_REQUIRED=18
RPO_MAX_SECONDS=$((24 * 60 * 60))
RTO_MAX_SECONDS=$((4 * 60 * 60))
OWNER_A_BINDING="11111111-1111-4111-8111-111111111111"
OWNER_B_BINDING="22222222-2222-4222-8222-222222222222"
OWNER_A_USER="aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa"
OWNER_B_USER="bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb"

mode="restore"
while [[ $# -gt 0 ]]; do
  case "$1" in
    --topology-only) mode="topology" ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      usage >&2
      exit 2
      ;;
  esac
  shift
done

fail() {
  printf 'restore-test FAIL: %s\n' "$1" >&2
  exit 1
}

pass() {
  printf 'restore-test OK: %s\n' "$1"
}

require_file() {
  local path="$1"
  local label="$2"
  [[ -f "${path}" ]] || fail "${label} missing: ${path}"
}

extract_service() {
  local file="$1"
  local service="$2"
  awk -v svc="${service}" '
    /^services:[[:space:]]*$/ { in_services = 1; next }
    in_services && /^[^[:space:]]/ { in_services = 0 }
    in_services && /^  [A-Za-z0-9_-]+:/ {
      name = $1
      sub(":", "", name)
      in_svc = (name == svc)
    }
    in_services && in_svc { print }
  ' "${file}"
}

require_service_block() {
  local file="$1"
  local service="$2"
  local block
  block="$(extract_service "${file}" "${service}")"
  [[ -n "${block}" ]] || fail "recovery compose service '${service}' not found in ${file}"
  printf '%s\n' "${block}"
}

assert_profile_recovery() {
  local file="$1"
  local service="$2"
  local block
  block="$(require_service_block "${file}" "${service}")"
  printf '%s\n' "${block}" | grep -Eq "profiles:[[:space:]]*\[\"recovery\"\]" \
    || fail "service '${service}' must set profiles: [\"recovery\"]"
}

check_topology() {
  require_file "${COMPOSE_FILE}" "compose topology"
  require_file "${RECOVERY_FILE}" "compose recovery profile"
  require_file "${RESTORE_SCRIPT}" "restore-test script"
  require_file "${REPO_ROOT}/deploy/restore/placeholders/absent" "restore bind-mount placeholder"
  [[ ! -s "${REPO_ROOT}/deploy/restore/placeholders/absent" ]] \
    || fail "restore bind-mount placeholder must be empty so it is not treated as integrity evidence"
  [[ -d "${REPO_ROOT}/deploy/restore/outgoing" ]] \
    || fail "restore report directory missing: ${REPO_ROOT}/deploy/restore/outgoing"
  [[ -x "${RESTORE_SCRIPT}" ]] || fail "restore-test script must be executable"

  grep -Eq '^[[:space:]]*-[[:space:]]*path:[[:space:]]*compose\.recovery\.yaml[[:space:]]*$' "${COMPOSE_FILE}" \
    || fail "compose.yaml must include compose.recovery.yaml so --profile recovery works"

  local primary_image recovery_pg_image restore_image
  primary_image="$(awk '
    /^  postgres:[[:space:]]*$/ { in_pg = 1; next }
    in_pg && /^  [A-Za-z0-9_-]+:/ { exit }
    in_pg && /^    image:[[:space:]]*/ { print $2; exit }
  ' "${COMPOSE_FILE}")"
  recovery_pg_image="$(awk '
    /^  postgres-recovery:[[:space:]]*$/ { in_pg = 1; next }
    in_pg && /^  [A-Za-z0-9_-]+:/ { exit }
    in_pg && /^    image:[[:space:]]*/ { print $2; exit }
  ' "${RECOVERY_FILE}")"
  restore_image="$(awk '
    /^  restore-test:[[:space:]]*$/ { in_svc = 1; next }
    in_svc && /^  [A-Za-z0-9_-]+:/ { exit }
    in_svc && /^    image:[[:space:]]*/ { print $2; exit }
  ' "${RECOVERY_FILE}")"

  [[ "${primary_image}" == "${PG_IMAGE_PIN}" ]] \
    || fail "primary postgres image pin mismatch"
  [[ "${recovery_pg_image}" == "${PG_IMAGE_PIN}" ]] \
    || fail "postgres-recovery must use the same PostgreSQL 18.4 digest as compose.yaml"
  [[ "${restore_image}" == "${PG_IMAGE_PIN}" ]] \
    || fail "restore-test must use the same PostgreSQL 18.4 digest as compose.yaml"
  pass "PostgreSQL 18.4 image pin is shared by primary and recovery services"

  assert_profile_recovery "${RECOVERY_FILE}" "postgres-recovery"
  assert_profile_recovery "${RECOVERY_FILE}" "restore-test"

  local restore_block pg_block
  restore_block="$(require_service_block "${RECOVERY_FILE}" "restore-test")"
  pg_block="$(require_service_block "${RECOVERY_FILE}" "postgres-recovery")"

  printf '%s\n' "${restore_block}" | grep -Fq "restore-test.sh" \
    || fail "restore-test service must invoke restore-test.sh"
  printf '%s\n' "${restore_block}" | grep -Eq "postgres-recovery:" \
    || fail "restore-test must depend on postgres-recovery"
  if printf '%s\n' "${restore_block}" | grep -Eq "^[[:space:]]+(app|migrate|catalogue-import):"; then
    fail "restore-test must not depend on the application stack"
  fi
  printf '%s\n' "${restore_block}" | grep -Fq "/restore/incoming/backup:ro" \
    || fail "restore-test must bind-mount the supplied backup read-only at /restore/incoming/backup"
  printf '%s\n' "${restore_block}" | grep -Fq "/restore/incoming/backup.sha256:ro" \
    || fail "restore-test must bind-mount an independent checksum read-only at /restore/incoming/backup.sha256"
  printf '%s\n' "${restore_block}" | grep -Fq "/restore/incoming/key:ro" \
    || fail "restore-test must bind-mount the restore key read-only at /restore/incoming/key"
  printf '%s\n' "${restore_block}" | grep -Fq "/restore/outgoing" \
    || fail "restore-test must mount a report destination at /restore/outgoing"
  if printf '%s\n' "${restore_block}" | grep -Eq "/restore/outgoing[^[:space:]]*:ro"; then
    fail "restore-test report destination must not be read-only"
  fi
  printf '%s\n' "${restore_block}" | grep -Fq 'LEWO_RESTORE_BACKUP_PATH: ${LEWO_RESTORE_BACKUP_PATH:+/restore/incoming/backup}' \
    || fail "restore-test must remap LEWO_RESTORE_BACKUP_PATH to /restore/incoming/backup"
  printf '%s\n' "${restore_block}" | grep -Fq 'LEWO_RESTORE_KEY_FILE: ${LEWO_RESTORE_KEY_FILE:+/restore/incoming/key}' \
    || fail "restore-test must remap LEWO_RESTORE_KEY_FILE to /restore/incoming/key"
  printf '%s\n' "${restore_block}" | grep -Fq 'LEWO_RESTORE_BACKUP_CHECKSUM_PATH: ${LEWO_RESTORE_BACKUP_CHECKSUM_PATH:+/restore/incoming/backup.sha256}' \
    || fail "restore-test must remap LEWO_RESTORE_BACKUP_CHECKSUM_PATH to /restore/incoming/backup.sha256"
  printf '%s\n' "${restore_block}" | grep -Fq 'LEWO_RESTORE_REPORT_PATH: ${LEWO_RESTORE_REPORT_DIR:+/restore/outgoing/restore-report.json}' \
    || fail "restore-test must remap LEWO_RESTORE_REPORT_DIR onto a container-visible report path"
  printf '%s\n' "${pg_block}" | grep -Fq "postgres-recovery-data" \
    || fail "postgres-recovery must use an isolated volume"
  if printf '%s\n' "${pg_block}" | grep -Eq "postgres-data[^:-]"; then
    fail "postgres-recovery must not reuse the application postgres-data volume"
  fi
  if awk '
    $1 == "POSTGRES_PASSWORD:" && $2 !~ /^\$\{/ { found = 1 }
    $1 == "PGPASSWORD:" && $2 !~ /^\$\{/ { found = 1 }
    END { exit found ? 0 : 1 }
  ' "${RECOVERY_FILE}"; then
    fail "recovery compose must not hard-code database passwords"
  fi
  pass "recovery profile is isolated and secret-free in source"

  check_supplied_backup_checksum_policy
  check_rto_includes_verification_policy
  check_dump_restore_client_major_policy
}

rfc3339_to_epoch() {
  local text="$1"
  if date -u -d "${text}" +%s >/dev/null 2>&1; then
    date -u -d "${text}" +%s
    return
  fi
  text="${text%Z}"
  date -u -d "${text} UTC" +%s
}

now_rfc3339() {
  date -u +"%Y-%m-%dT%H:%M:%SZ"
}

now_epoch() {
  date -u +%s
}

export_libpq() {
  export PGHOST="${LEWO_RESTORE_PGHOST:-${PGHOST:-}}"
  export PGPORT="${LEWO_RESTORE_PGPORT:-${PGPORT:-5432}}"
  export PGUSER="${LEWO_RESTORE_PGUSER:-${PGUSER:-lewo_migrate}}"
  export PGDATABASE="${LEWO_RESTORE_PGDATABASE:-${PGDATABASE:-lewo}}"
  if [[ -z "${PGPASSWORD:-}" && -n "${LEWO_POSTGRES_PASSWORD:-}" ]]; then
    export PGPASSWORD="${LEWO_POSTGRES_PASSWORD}"
  fi
  [[ -n "${PGHOST}" ]] || fail "isolated restore host is required (LEWO_RESTORE_PGHOST or PGHOST)"
  [[ -n "${PGPASSWORD:-}" ]] || fail "PGPASSWORD or LEWO_POSTGRES_PASSWORD is required"
}

docker_pg_network_args() {
  if [[ -n "${LEWO_RESTORE_DOCKER_NETWORK:-}" ]]; then
    printf '%s\n' --network "${LEWO_RESTORE_DOCKER_NETWORK}"
    return
  fi
  case "${PGHOST}" in
    127.0.0.1|localhost|::1) printf '%s\n' --network host ;;
    *)
      if [[ -n "${LEWO_RESTORE_DOCKER_NETWORK:-}" ]]; then
        printf '%s\n' --network "${LEWO_RESTORE_DOCKER_NETWORK}"
      else
        printf '%s\n' --network host --add-host=host.docker.internal:host-gateway
      fi
      ;;
  esac
}

pg_client_major() {
  local bin="$1"
  local text major
  text="$("${bin}" --version 2>/dev/null)" || return 1
  major="$(printf '%s\n' "${text}" | sed -n 's/^.*PostgreSQL) \([0-9][0-9]*\).*/\1/p')"
  [[ -n "${major}" ]] || return 1
  printf '%s\n' "${major}"
}

# pg_dump/pg_restore abort when the host client is older than the server
# (GitHub-hosted ubuntu-24.04 ships 16.x; the reviewed pin is PostgreSQL 18.4).
host_pg_bin_usable() {
  local bin="$1"
  command -v "${bin}" >/dev/null 2>&1 || return 1
  case "${bin}" in
    pg_dump|pg_restore|pg_dumpall)
      local major
      major="$(pg_client_major "${bin}")" || return 1
      [[ "${major}" -ge "${PG_MAJOR_REQUIRED}" ]]
      ;;
    *)
      return 0
      ;;
  esac
}

run_pg_bin() {
  local bin="$1"
  shift
  if host_pg_bin_usable "${bin}"; then
    "${bin}" "$@"
    return
  fi
  command -v docker >/dev/null 2>&1 \
    || fail "${bin} matching PostgreSQL ${PG_MAJOR_REQUIRED} is required (install matching client tools or docker)"
  local -a net_args=()
  local -a vol_args=()
  mapfile -t net_args < <(docker_pg_network_args)
  if [[ -n "${WORK_DIR:-}" ]]; then
    vol_args=(-v "${WORK_DIR}:${WORK_DIR}" -w "${WORK_DIR}")
  fi
  docker run --rm \
    "${net_args[@]}" \
    "${vol_args[@]}" \
    -e PGHOST -e PGPORT -e PGUSER -e PGPASSWORD -e PGDATABASE \
    "${PG_IMAGE_PIN}" \
    "${bin}" "$@"
}

psql_q() {
  run_pg_bin psql -v ON_ERROR_STOP=1 -X -q "$@"
}

psql_tAc() {
  run_pg_bin psql -v ON_ERROR_STOP=1 -X -tAc "$1" | tr -d '[:space:]'
}

table_exists() {
  local schema="$1"
  local table="$2"
  local found
  found="$(psql_tAc "SELECT COALESCE((SELECT 1 FROM information_schema.tables WHERE table_schema = '${schema}' AND table_name = '${table}'), 0)")"
  [[ "${found}" == "1" ]]
}

column_exists() {
  local schema="$1"
  local table="$2"
  local column="$3"
  local found
  found="$(psql_tAc "SELECT COALESCE((SELECT 1 FROM information_schema.columns WHERE table_schema = '${schema}' AND table_name = '${table}' AND column_name = '${column}'), 0)")"
  [[ "${found}" == "1" ]]
}

seed_restore_drill() {
  psql_q <<SQL
SET client_min_messages TO warning;
CREATE SCHEMA IF NOT EXISTS restore_drill;
DROP TABLE IF EXISTS restore_drill.owned_rows;
DROP TABLE IF EXISTS restore_drill.owners;
CREATE TABLE restore_drill.owners (
    account_binding_id uuid PRIMARY KEY,
    product_user_id uuid NOT NULL UNIQUE,
    label text NOT NULL
);
CREATE TABLE restore_drill.owned_rows (
    row_id uuid PRIMARY KEY,
    account_binding_id uuid NOT NULL REFERENCES restore_drill.owners (account_binding_id),
    payload text NOT NULL
);
INSERT INTO restore_drill.owners (account_binding_id, product_user_id, label)
VALUES
    ('${OWNER_A_BINDING}', '${OWNER_A_USER}', 'synthetic-owner-a'),
    ('${OWNER_B_BINDING}', '${OWNER_B_USER}', 'synthetic-owner-b');
INSERT INTO restore_drill.owned_rows (row_id, account_binding_id, payload)
VALUES
    ('11111111-aaaa-4aaa-8aaa-111111111111', '${OWNER_A_BINDING}', 'synthetic-owner-a'),
    ('22222222-bbbb-4bbb-8bbb-222222222222', '${OWNER_B_BINDING}', 'synthetic-owner-b');
SQL
}

encrypt_file() {
  local src="$1"
  local dest="$2"
  local key_file="$3"
  openssl enc -aes-256-cbc -pbkdf2 -iter 100000 -salt \
    -in "${src}" -out "${dest}" -pass "file:${key_file}" \
    || fail "failed to encrypt backup"
}

decrypt_file() {
  local src="$1"
  local dest="$2"
  local key_file="$3"
  openssl enc -d -aes-256-cbc -pbkdf2 -iter 100000 \
    -in "${src}" -out "${dest}" -pass "file:${key_file}" \
    || fail "failed to decrypt backup"
}

write_checksum() {
  local payload="$1"
  local sidecar="$2"
  sha256sum "${payload}" | awk '{ print $1 }' >"${sidecar}"
}

usable_integrity_artifact() {
  local path="${1:-}"
  [[ -n "${path}" ]] || return 1
  [[ -f "${path}" ]] || return 1
  [[ -s "${path}" ]] || return 1
  return 0
}

checksum_digest_from_artifact() {
  local sidecar="$1"
  local digest
  [[ -f "${sidecar}" ]] || fail "backup checksum sidecar missing"
  digest="$(awk '
    {
      if (match($0, /[0-9a-fA-F]{64}/)) {
        print substr($0, RSTART, RLENGTH)
        exit
      }
    }
  ' "${sidecar}")"
  [[ -n "${digest}" ]] || fail "integrity artifact does not contain a SHA-256 digest"
  printf '%s\n' "${digest}"
}

independent_checksum_path() {
  local backup_enc="$1"
  if usable_integrity_artifact "${LEWO_RESTORE_BACKUP_CHECKSUM_PATH:-}"; then
    printf '%s\n' "${LEWO_RESTORE_BACKUP_CHECKSUM_PATH}"
    return 0
  fi
  if usable_integrity_artifact "${backup_enc}.sha256"; then
    printf '%s\n' "${backup_enc}.sha256"
    return 0
  fi
  if usable_integrity_artifact "${backup_enc}.manifest"; then
    printf '%s\n' "${backup_enc}.manifest"
    return 0
  fi
  return 1
}

require_independent_checksum() {
  local backup_enc="$1"
  local sidecar
  sidecar="$(independent_checksum_path "${backup_enc}")" \
    || fail "supplied backup requires an independently produced checksum sidecar (.sha256) or LEWO_RESTORE_BACKUP_CHECKSUM_PATH; generating a digest from the same ciphertext is forbidden"
  printf '%s\n' "${sidecar}"
}

verify_checksum() {
  local payload="$1"
  local sidecar="$2"
  local expected actual
  expected="$(checksum_digest_from_artifact "${sidecar}")"
  actual="$(sha256sum "${payload}" | awk '{ print $1 }')"
  [[ "${expected}" == "${actual}" ]] || fail "backup checksum mismatch"
}

check_supplied_backup_checksum_policy() {
  command -v sha256sum >/dev/null 2>&1 || fail "sha256sum is required to verify backup checksums"
  local tmp backup sidecar
  tmp="$(mktemp -d /tmp/lewo-restore-checksum-policy.XXXXXX)"
  backup="${tmp}/backup.enc"
  sidecar="${tmp}/backup.enc.sha256"
  printf 'untrusted-ciphertext\n' >"${backup}"

  if ( unset LEWO_RESTORE_BACKUP_CHECKSUM_PATH
       independent_checksum_path "${backup}" >/dev/null ) 2>/dev/null; then
    rm -rf "${tmp}"
    fail "supplied backup without an independent checksum must fail closed"
  fi
  pass "supplied backup without checksum sidecar fails closed"

  write_checksum "${backup}" "${sidecar}"
  local resolved
  resolved="$( unset LEWO_RESTORE_BACKUP_CHECKSUM_PATH
               require_independent_checksum "${backup}" )"
  [[ "${resolved}" == "${sidecar}" ]] || fail "sidecar next to the backup must be selected"
  verify_checksum "${backup}" "${resolved}"
  pass "independently produced sidecar verifies before decrypt"

  printf '0000000000000000000000000000000000000000000000000000000000000000\n' >"${sidecar}"
  if ( verify_checksum "${backup}" "${sidecar}" ) 2>/dev/null; then
    rm -rf "${tmp}"
    fail "checksum mismatch must fail closed"
  fi
  pass "checksum mismatch fails closed"

  write_checksum "${backup}" "${sidecar}"
  local explicit="${tmp}/explicit.sha256"
  write_checksum "${backup}" "${explicit}"
  resolved="$( LEWO_RESTORE_BACKUP_CHECKSUM_PATH="${explicit}" \
               require_independent_checksum "${backup}" )"
  [[ "${resolved}" == "${explicit}" ]] || fail "LEWO_RESTORE_BACKUP_CHECKSUM_PATH must win when set"
  verify_checksum "${backup}" "${resolved}"
  pass "explicit independent checksum path is consumed"

  rm -rf "${tmp}"
}

rto_timer_covers_verification() {
  awk '
    /restore_started="\$\(now_epoch\)"/ { started = NR }
    /restore_finished="\$\(now_epoch\)"/ { finished = NR }
    /check_postgres_major/ { if (!major) major = NR }
    /check_integrity / { integrity = NR }
    /check_owner_isolation/ { isolation = NR }
    /DROP DATABASE IF EXISTS/ { cleanup = NR }
    /rto_seconds=\$\(\(restore_finished - restore_started\)\)/ { rto_assign = NR }
    END {
      if (!started) { print "restore_started timer missing"; exit 1 }
      if (!finished) { print "restore_finished timer missing"; exit 1 }
      if (!major) { print "check_postgres_major missing from restore path"; exit 1 }
      if (!integrity) { print "check_integrity missing from restore path"; exit 1 }
      if (!isolation) { print "check_owner_isolation missing from restore path"; exit 1 }
      if (!cleanup) { print "isolated restore cleanup missing from restore path"; exit 1 }
      if (!rto_assign) { print "rto_seconds assignment missing"; exit 1 }
      if (!(started < major && major < finished)) {
        print "RTO timer must include PostgreSQL-major verification"
        exit 1
      }
      if (!(started < integrity && integrity < finished)) {
        print "RTO timer must include integrity verification"
        exit 1
      }
      if (!(started < isolation && isolation < finished)) {
        print "RTO timer must include owner-isolation verification"
        exit 1
      }
      if (!(isolation < cleanup && cleanup < finished)) {
        print "RTO timer must include required isolated-target cleanup"
        exit 1
      }
      if (!(finished <= rto_assign)) {
        print "rto_seconds must use the end-to-end restore_finished timestamp"
        exit 1
      }
    }
  '
}

check_rto_includes_verification_policy() {
  local body
  body="$(awk '
    /^run_restore\(\) \{/ { in_fn = 1 }
    in_fn { print }
    in_fn && /^}$/ { exit }
  ' "${RESTORE_SCRIPT}")"
  [[ -n "${body}" ]] || fail "run_restore function missing for RTO policy check"

  local buggy_body
  buggy_body="$(cat <<'EOF'
  restore_started="$(now_epoch)"
  restore_finished="$(now_epoch)"
  rto_seconds=$((restore_finished - restore_started))
  major="$(check_postgres_major)"
  check_integrity "${major}"
  check_owner_isolation
  psql_q -d postgres -c "DROP DATABASE IF EXISTS ${restore_db}"
EOF
)"
  if printf '%s\n' "${buggy_body}" | rto_timer_covers_verification >/dev/null; then
    fail "RTO policy check must reject a timer that stops before verification"
  fi
  pass "RTO policy check rejects timer that stops before verification"

  if ! printf '%s\n' "${body}" | rto_timer_covers_verification; then
    fail "RTO measurement must include restore verification and required cleanup"
  fi
  pass "RTO measurement includes restore, integrity, owner-isolation, and required cleanup"
}

dump_restore_client_major_gated() {
  awk '
    /^host_pg_bin_usable\(\) \{/ { in_usable = 1 }
    in_usable { usable = usable $0 "\n" }
    in_usable && /^}$/ { in_usable = 0 }
    /^run_pg_bin\(\) \{/ { in_run = 1 }
    in_run { run = run $0 "\n" }
    in_run && /^}$/ { in_run = 0 }
    END {
      if (usable !~ /pg_dump\|pg_restore/) {
        print "host_pg_bin_usable must special-case pg_dump/pg_restore"
        exit 1
      }
      if (usable !~ /PG_MAJOR_REQUIRED/) {
        print "dump/restore clients must be compared against PG_MAJOR_REQUIRED"
        exit 1
      }
      if (run !~ /host_pg_bin_usable/) {
        print "run_pg_bin must not use a host client solely because it is on PATH"
        exit 1
      }
      if (run ~ /command -v "\$\{bin\}"/ && run !~ /host_pg_bin_usable/) {
        print "run_pg_bin still prefers any host client on PATH"
        exit 1
      }
    }
  '
}

check_dump_restore_client_major_policy() {
  local helpers
  helpers="$(awk '
    /^pg_client_major\(\) \{/ { in_fn = 1 }
    /^host_pg_bin_usable\(\) \{/ { in_fn = 1 }
    /^run_pg_bin\(\) \{/ { in_fn = 1 }
    in_fn { print }
    in_fn && /^}$/ { in_fn = 0 }
  ' "${RESTORE_SCRIPT}")"
  [[ -n "${helpers}" ]] || fail "dump/restore client helpers missing for major-version policy"

  local ungated
  ungated="$(cat <<'EOF'
run_pg_bin() {
  local bin="$1"
  shift
  if command -v "${bin}" >/dev/null 2>&1; then
    "${bin}" "$@"
    return
  fi
}
EOF
)"
  if printf '%s\n' "${ungated}" | dump_restore_client_major_gated >/dev/null 2>&1; then
    fail "dump/restore major policy must reject PATH-only host client selection"
  fi
  pass "dump/restore major policy rejects a host pg_dump older than the server"

  if ! printf '%s\n' "${helpers}" | dump_restore_client_major_gated; then
    fail "pg_dump/pg_restore must use a client at PostgreSQL ${PG_MAJOR_REQUIRED} or newer"
  fi
  pass "dump/restore uses a PostgreSQL ${PG_MAJOR_REQUIRED}+ client or the pinned image"
}

check_postgres_major() {
  local major
  major="$(psql_tAc "SELECT current_setting('server_version_num')::int / 10000")"
  [[ "${major}" == "${PG_MAJOR_REQUIRED}" ]] \
    || fail "restored PostgreSQL major must be ${PG_MAJOR_REQUIRED}, got '${major}'"
  printf '%s\n' "${major}"
}

check_integrity() {
  local major="$1"
  [[ "${major}" == "${PG_MAJOR_REQUIRED}" ]] || fail "integrity: PostgreSQL major ${PG_MAJOR_REQUIRED} required"

  if table_exists public _sqlx_migrations; then
    local versions
    versions="$(psql_tAc "SELECT COUNT(*) FROM public._sqlx_migrations")"
    [[ "${versions}" -gt 0 ]] || fail "integrity: _sqlx_migrations is empty after restore"
    local unordered
    unordered="$(psql_tAc "SELECT COALESCE((SELECT 1 FROM (SELECT version, lag(version) OVER (ORDER BY version) AS prev FROM public._sqlx_migrations) s WHERE prev IS NOT NULL AND version <= prev LIMIT 1), 0)")"
    [[ "${unordered}" == "0" ]] || fail "integrity: migration versions are not strictly increasing"
    pass "integrity: migration ledger restored"
  fi

  local schema
  local missing=0
  for schema in identity_access language_profile onboarding; do
    if ! psql_tAc "SELECT COALESCE((SELECT 1 FROM information_schema.schemata WHERE schema_name = '${schema}'), 0)" | grep -qx 1; then
      missing=$((missing + 1))
    fi
  done

  if [[ "${missing}" -eq 0 ]]; then
    pass "integrity: identity, profile, and onboarding schemas present"
    return 0
  fi

  table_exists restore_drill owners || fail "integrity: neither product schemas nor restore_drill fixture are present after restore"
  table_exists restore_drill owned_rows || fail "integrity: restore_drill.owned_rows missing after restore"
  pass "integrity: restore_drill fixture restored"
}

check_owner_isolation() {
  local leaks=0

  if table_exists restore_drill owned_rows; then
    leaks="$(psql_tAc "
      SELECT COUNT(*) FROM restore_drill.owned_rows r
      JOIN restore_drill.owners o ON o.account_binding_id = r.account_binding_id
      JOIN restore_drill.owners other ON other.account_binding_id <> o.account_binding_id
      WHERE r.payload = other.label
    ")"
    [[ "${leaks}" == "0" ]] || fail "owner-isolation: restore_drill rows mixed across owners"
    local a_count b_count
    a_count="$(psql_tAc "SELECT COUNT(*) FROM restore_drill.owned_rows WHERE account_binding_id = '${OWNER_A_BINDING}'")"
    b_count="$(psql_tAc "SELECT COUNT(*) FROM restore_drill.owned_rows WHERE account_binding_id = '${OWNER_B_BINDING}'")"
    [[ "${a_count}" == "1" && "${b_count}" == "1" ]] \
      || fail "owner-isolation: both synthetic owners must restore exactly one owned row"
    pass "owner-isolation: restore_drill two-owner fixture"
  fi

  if table_exists language_profile language_profiles \
    && column_exists language_profile language_profiles account_binding_id \
    && column_exists language_profile language_profiles product_user_id; then
    leaks="$(psql_tAc "
      SELECT COUNT(*) FROM (
        SELECT product_user_id
        FROM language_profile.language_profiles
        GROUP BY product_user_id
        HAVING COUNT(DISTINCT account_binding_id) > 1
      ) mixed
    ")"
    [[ "${leaks}" == "0" ]] || fail "owner-isolation: language_profiles mixed bindings"
    pass "owner-isolation: language_profiles binding uniqueness"
  fi

  if table_exists language_profile profile_operations \
    && column_exists language_profile profile_operations account_binding_id \
    && table_exists language_profile language_profiles \
    && column_exists language_profile language_profiles account_binding_id; then
    leaks="$(psql_tAc "
      SELECT COUNT(*) FROM language_profile.profile_operations o
      WHERE NOT EXISTS (
        SELECT 1 FROM language_profile.language_profiles p
        WHERE p.account_binding_id = o.account_binding_id
      )
    ")"
    [[ "${leaks}" == "0" ]] || fail "owner-isolation: profile_operations binding without matching profile"
    pass "owner-isolation: profile_operations bindings"
  fi

  if table_exists onboarding screen_document_resolutions \
    && column_exists onboarding screen_document_resolutions account_binding_id \
    && column_exists onboarding screen_document_resolutions product_user_id \
    && table_exists language_profile language_profiles; then
    leaks="$(psql_tAc "
      SELECT COUNT(*) FROM onboarding.screen_document_resolutions s
      JOIN language_profile.language_profiles p
        ON p.account_binding_id = s.account_binding_id
      WHERE s.account_binding_id IS NOT NULL
        AND s.product_user_id IS DISTINCT FROM p.product_user_id
    ")"
    [[ "${leaks}" == "0" ]] || fail "owner-isolation: screen_document_resolutions mixed owners"
    pass "owner-isolation: screen documents match profile bindings"
  fi

  if table_exists onboarding experiment_assignments \
    && column_exists onboarding experiment_assignments product_user_id; then
    leaks="$(psql_tAc "
      SELECT COUNT(*) FROM (
        SELECT assignment_id
        FROM onboarding.experiment_assignments
        GROUP BY assignment_id
        HAVING COUNT(DISTINCT product_user_id) > 1
      ) mixed
    ")"
    [[ "${leaks}" == "0" ]] || fail "owner-isolation: experiment_assignments mixed owners"
    pass "owner-isolation: assignments are owner-scoped"
  fi

  if table_exists onboarding counted_exposures \
    && column_exists onboarding counted_exposures product_user_id; then
    leaks="$(psql_tAc "
      SELECT COUNT(*) FROM (
        SELECT counted_exposure_id
        FROM onboarding.counted_exposures
        GROUP BY counted_exposure_id
        HAVING COUNT(DISTINCT product_user_id) > 1
      ) mixed
    ")"
    [[ "${leaks}" == "0" ]] || fail "owner-isolation: counted_exposures mixed owners"
    pass "owner-isolation: exposures are owner-scoped"
  fi
}

emit_hooks() {
  local result="$1"
  local rpo="$2"
  local rto="$3"
  local major="$4"
  local report
  report="$(cat <<EOF
{
  "schemaVersion": "lewo-language-profile-restore-test/v1",
  "result": "${result}",
  "postgresMajor": ${major},
  "postgresImage": "${PG_IMAGE_PIN}",
  "rpoSeconds": ${rpo},
  "rtoSeconds": ${rto},
  "rpoMaxSeconds": ${RPO_MAX_SECONDS},
  "rtoMaxSeconds": ${RTO_MAX_SECONDS},
  "integrity": "pass",
  "ownerIsolation": "pass",
  "checksumVerified": true,
  "isolatedTarget": true
}
EOF
)"
  printf '%s\n' "RESTORE_TEST_HOOK rpo_seconds=${rpo}"
  printf '%s\n' "RESTORE_TEST_HOOK rto_seconds=${rto}"
  printf '%s\n' "RESTORE_TEST_HOOK rpo_max_seconds=${RPO_MAX_SECONDS}"
  printf '%s\n' "RESTORE_TEST_HOOK rto_max_seconds=${RTO_MAX_SECONDS}"
  printf '%s\n' "RESTORE_TEST_HOOK postgres_major=${major}"
  printf '%s\n' "RESTORE_TEST_HOOK result=${result}"
  printf '%s\n' "${report}"
  if [[ -n "${LEWO_RESTORE_REPORT_PATH:-}" ]]; then
    local report_dir
    report_dir="$(dirname "${LEWO_RESTORE_REPORT_PATH}")"
    mkdir -p "${report_dir}"
    printf '%s\n' "${report}" >"${LEWO_RESTORE_REPORT_PATH}"
  fi
}

run_restore() {
  command -v openssl >/dev/null 2>&1 || fail "openssl is required to encrypt/decrypt backups"
  command -v sha256sum >/dev/null 2>&1 || fail "sha256sum is required to verify backup checksums"
  export_libpq

  WORK_DIR="$(mktemp -d /tmp/lewo-restore-test.XXXXXX)"
  chmod 700 "${WORK_DIR}"
  cleanup() {
    rm -rf "${WORK_DIR}"
  }
  trap cleanup EXIT

  local key_file="${LEWO_RESTORE_KEY_FILE:-}"
  local generated_key=0
  if [[ -z "${key_file}" ]]; then
    key_file="${WORK_DIR}/restore.key"
    openssl rand -out "${key_file}" 32
    chmod 600 "${key_file}"
    generated_key=1
  fi
  [[ -f "${key_file}" ]] || fail "restore key file is missing"
  chmod 600 "${key_file}" 2>/dev/null || true

  local backup_enc="${LEWO_RESTORE_BACKUP_PATH:-}"
  local backup_taken_at="${LEWO_RESTORE_BACKUP_TAKEN_AT:-}"
  local plain="${WORK_DIR}/backup.dump"
  local checksum="${WORK_DIR}/backup.dump.enc.sha256"

  if [[ -z "${backup_enc}" ]]; then
    if ! table_exists language_profile language_profiles && ! table_exists restore_drill owners; then
      seed_restore_drill
      pass "seeded two-owner restore_drill fixture"
    fi
    backup_taken_at="$(now_rfc3339)"
    run_pg_bin pg_dump --format=custom --no-owner --no-acl -f "${plain}" \
      || fail "pg_dump of isolated source failed"
    [[ -s "${plain}" ]] || fail "pg_dump produced an empty backup"
    backup_enc="${WORK_DIR}/backup.dump.enc"
    encrypt_file "${plain}" "${backup_enc}" "${key_file}"
    write_checksum "${backup_enc}" "${checksum}"
    rm -f "${plain}"
    pass "created encrypted pg_dump backup"
  else
    [[ -f "${backup_enc}" ]] || fail "backup path does not exist"
    [[ -s "${backup_enc}" ]] || fail "supplied backup is empty"
    checksum="$(require_independent_checksum "${backup_enc}")"
    if [[ -z "${backup_taken_at}" && -f "${backup_enc}.taken_at" ]]; then
      backup_taken_at="$(tr -d '[:space:]' <"${backup_enc}.taken_at")"
    fi
    [[ -n "${backup_taken_at}" ]] || fail "LEWO_RESTORE_BACKUP_TAKEN_AT is required for an existing backup"
    [[ "${generated_key}" -eq 0 ]] || fail "LEWO_RESTORE_KEY_FILE is required to decrypt an existing backup"
  fi

  verify_checksum "${backup_enc}" "${checksum}"
  pass "backup checksum verified"

  local rpo_seconds rto_seconds restore_started restore_finished
  rpo_seconds=$(( $(now_epoch) - $(rfc3339_to_epoch "${backup_taken_at}") ))
  if [[ "${rpo_seconds}" -lt 0 ]]; then
    fail "backup timestamp is in the future"
  fi

  restore_started="$(now_epoch)"
  decrypt_file "${backup_enc}" "${plain}" "${key_file}"
  [[ -s "${plain}" ]] || fail "decrypted backup is empty"

  local restore_db="lewo_restore_verify_$$"
  local created_restore_db=0
  local restore_ok=0
  if psql_q -d postgres -c "CREATE DATABASE ${restore_db}" >/dev/null 2>&1; then
    created_restore_db=1
    PGDATABASE="${restore_db}" run_pg_bin pg_restore --no-owner --no-acl --dbname="${restore_db}" "${plain}" \
      && restore_ok=1
  fi
  if [[ "${restore_ok}" -ne 1 ]]; then
    if [[ "${created_restore_db}" -eq 1 ]]; then
      psql_q -d postgres -c "DROP DATABASE IF EXISTS ${restore_db}" >/dev/null 2>&1 || true
    fi
    run_pg_bin pg_restore --clean --if-exists --no-owner --no-acl --dbname="${PGDATABASE}" "${plain}" \
      || fail "pg_restore into isolated target failed"
    restore_db="${PGDATABASE}"
  else
    export PGDATABASE="${restore_db}"
  fi
  rm -f "${plain}"
  pass "restored encrypted backup into isolated database"

  local major
  major="$(check_postgres_major)"
  check_integrity "${major}"
  check_owner_isolation
  if [[ "${created_restore_db}" -eq 1 ]]; then
    psql_q -d postgres -c "DROP DATABASE IF EXISTS ${restore_db}" >/dev/null 2>&1 || true
  fi
  restore_finished="$(now_epoch)"
  rto_seconds=$((restore_finished - restore_started))

  if [[ "${rpo_seconds}" -gt "${RPO_MAX_SECONDS}" ]]; then
    emit_hooks "fail" "${rpo_seconds}" "${rto_seconds}" "${major}"
    fail "RPO ${rpo_seconds}s exceeds ${RPO_MAX_SECONDS}s"
  fi
  if [[ "${rto_seconds}" -gt "${RTO_MAX_SECONDS}" ]]; then
    emit_hooks "fail" "${rpo_seconds}" "${rto_seconds}" "${major}"
    fail "RTO ${rto_seconds}s exceeds ${RTO_MAX_SECONDS}s"
  fi

  emit_hooks "pass" "${rpo_seconds}" "${rto_seconds}" "${major}"
  pass "RPO<=24h and RTO<=4h measurement hooks"
  pass "restore-test complete"
}

case "${mode}" in
  topology)
    check_topology
    pass "topology-only checks complete"
    ;;
  restore)
    if [[ -n "${REPO_ROOT}" && -f "${COMPOSE_FILE}" && -f "${RECOVERY_FILE}" ]]; then
      check_topology
    fi
    run_restore
    ;;
  *)
    fail "internal: unknown mode ${mode}"
    ;;
esac
