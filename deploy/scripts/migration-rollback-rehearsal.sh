#!/usr/bin/env bash
# Migration rollback rehearsal (T290, FR-SCR-010, Migration Requirements).
#
# Proves reviewed migrations are compatible with an empty database and with a
# database that already holds accepted LanguageSet versions, idempotent
# operation outcomes, assignments, exposures, and pending outbox rows.
# If a prior runtime cannot read accepted contract/data state, the incompatibility
# probe attaches a write-pause trigger to language_profile.language_sets (the
# profile mutation insert path) and pauses writes before rollback rather than
# rewriting accepted rows. Writes resume through that same control only after
# compatibility and accepted-state preservation succeed.
#
# Secrets, tokens, and connection URLs are never printed.
# Archived rollback evidence remains a later acceptance-evidence task.

set -euo pipefail

usage() {
  cat <<'EOF'
Usage:
  deploy/scripts/migration-rollback-rehearsal.sh
      Empty-database compatibility, seed accepted state, pause writes when a
      prior runtime cannot read that state, roll back the unreadable marker,
      and prove accepted versions/operations/assignments/exposures are unchanged.
  deploy/scripts/migration-rollback-rehearsal.sh --topology-only
      Repository topology and rehearsal-order policy checks only.

Environment:
  LEWO_ROLLBACK_PGHOST / PGHOST          Isolated rehearsal host (required unless --topology-only)
  LEWO_ROLLBACK_PGPORT / PGPORT          Default 5432
  LEWO_ROLLBACK_PGUSER / PGUSER          Default lewo_migrate
  LEWO_ROLLBACK_PGDATABASE / PGDATABASE  Default lewo
  PGPASSWORD / LEWO_POSTGRES_PASSWORD    Authentication secret (never printed)
  LEWO_ROLLBACK_REPORT_PATH              Optional machine-readable report path
  LEWO_ROLLBACK_DOCKER_NETWORK           Docker network when client tools are absent
EOF
}

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
if [[ "${SCRIPT_DIR}" == "/" ]]; then
  REPO_ROOT=""
else
  REPO_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"
fi
COMPOSE_FILE="${REPO_ROOT}/deploy/compose.yaml"
REHEARSAL_SCRIPT="${REPO_ROOT}/deploy/scripts/migration-rollback-rehearsal.sh"
CONTRACT_SERVICE="${REPO_ROOT}/specs/001-language-profile-onboarding/contracts/v1/service.tsp"
CONTRACT_MAIN="${REPO_ROOT}/specs/001-language-profile-onboarding/contracts/main.tsp"
CONTRACT_V2_DIR="${REPO_ROOT}/specs/001-language-profile-onboarding/contracts/v2"
PG_IMAGE_PIN="postgres:19.0@sha256:4ea94de574c17f0372722806c949757050fbb1cd7648410fe45d6bba275cc00e"
PG_MAJOR_REQUIRED=19
CONTRACT_MAJOR_REQUIRED=1

OWNER="11111111-1111-4111-8111-111111111111"
BINDING="a1111111-1111-4111-8111-111111111111"
LANGUAGE_SET="55555555-5555-4555-8555-555555555555"
ACCEPTED_OPERATION="66666666-6666-4666-8666-666666666666"
SESSION="77777777-7777-4777-8777-777777777777"
CORRELATION="88888888-8888-4888-8888-888888888888"
DOCUMENT="99999999-9999-4999-8999-999999999999"
DOCUMENT_OPERATION="aaaaaaa1-aaaa-4aaa-8aaa-aaaaaaaaaaa1"
DOCUMENT_BINDING="b9999999-9999-4999-8999-999999999999"
ASSIGNMENT="bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb"
EVENT="cccccccc-cccc-4ccc-8ccc-cccccccccccc"
EXPOSURE="dddddddd-dddd-4ddd-8ddd-dddddddddddd"
OUTBOX="eeeeeeee-eeee-4eee-8eee-eeeeeeeeeeee"
TIMING_ANCHOR="12121212-1212-4121-8121-121212121212"
NATIVE_OPTION="aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa"
LEARNING_OPTION="bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb"
TARGET_OPTION="cccccccc-cccc-cccc-cccc-cccccccccccc"
EXPERIMENT_ID="language-profile-onboarding-layout"

mode="rehearse"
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
  printf 'migration-rollback-rehearsal FAIL: %s\n' "$1" >&2
  exit 1
}

pass() {
  printf 'migration-rollback-rehearsal OK: %s\n' "$1"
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
  [[ -n "${block}" ]] || fail "compose service '${service}' not found in ${file}"
  printf '%s\n' "${block}"
}

rehearsal_order_policy() {
  awk '
    /check_empty_database_compatibility/ { empty = NR }
    /seed_accepted_state/ { seed = NR }
    /snapshot_accepted_state/ {
      if (!snapshot) snapshot = NR
    }
    /simulate_prior_runtime_cannot_read/ { simulate = NR }
    /pause_profile_writes/ { pause = NR }
    /prove_profile_write_denied/ { denied = NR }
    /rollback_unreadable_marker/ { rollback = NR }
    /assert_accepted_state_preserved/ { preserved = NR } # last call must follow rollback
    /resume_profile_writes/ { resume = NR }
    /prove_profile_writes_resumed/ { resumed = NR }
    END {
      if (!empty) { print "check_empty_database_compatibility missing"; exit 1 }
      if (!seed) { print "seed_accepted_state missing"; exit 1 }
      if (!snapshot) { print "snapshot_accepted_state missing"; exit 1 }
      if (!simulate) { print "simulate_prior_runtime_cannot_read missing"; exit 1 }
      if (!pause) { print "pause_profile_writes missing"; exit 1 }
      if (!denied) { print "prove_profile_write_denied missing"; exit 1 }
      if (!rollback) { print "rollback_unreadable_marker missing"; exit 1 }
      if (!preserved) { print "assert_accepted_state_preserved missing"; exit 1 }
      if (!resume) { print "resume_profile_writes missing"; exit 1 }
      if (!resumed) { print "prove_profile_writes_resumed missing"; exit 1 }
      if (!(empty < seed && seed < snapshot)) {
        print "empty compatibility must run before seeding accepted state"
        exit 1
      }
      if (!(snapshot < simulate && simulate < pause && pause < denied)) {
        print "writes must pause after prior-runtime incompatibility and before a write probe"
        exit 1
      }
      if (!(denied < rollback && rollback < preserved && preserved < resume && resume < resumed)) {
        print "accepted-state preservation must be proven after rollback and before resuming writes"
        exit 1
      }
    }
  '
}

check_rehearsal_order_policy() {
  local body
  body="$(awk '
    /^run_rehearsal\(\) \{/ { in_fn = 1 }
    in_fn { print }
    in_fn && /^}$/ { exit }
  ' "${REHEARSAL_SCRIPT}")"
  [[ -n "${body}" ]] || fail "run_rehearsal function missing for order policy check"

  local buggy_body
  buggy_body="$(cat <<'EOF'
  seed_accepted_state
  snapshot_accepted_state
  rollback_unreadable_marker
  pause_profile_writes
  check_empty_database_compatibility
EOF
)"
  if printf '%s\n' "${buggy_body}" | rehearsal_order_policy >/dev/null; then
    fail "rehearsal order policy must reject seed-before-empty and rollback-before-pause"
  fi
  pass "rehearsal order policy rejects seed-before-empty and rollback-before-pause"

  if ! printf '%s\n' "${body}" | rehearsal_order_policy; then
    fail "rehearsal must pause writes before rollback and preserve accepted state afterward"
  fi
  pass "rehearsal pauses writes before rollback and verifies accepted-state preservation"
}

check_topology() {
  require_file "${COMPOSE_FILE}" "compose topology"
  require_file "${REHEARSAL_SCRIPT}" "rollback rehearsal script"
  require_file "${CONTRACT_SERVICE}" "v1 service contract"
  require_file "${CONTRACT_MAIN}" "TypeSpec main"
  [[ -x "${REHEARSAL_SCRIPT}" ]] || fail "rollback rehearsal script must be executable"
  [[ ! -d "${CONTRACT_V2_DIR}" ]] \
    || fail "FR-SCR-010: a breaking major v2 contract directory must not exist without migration guidance"

  grep -Fq '@route("/api/v1")' "${CONTRACT_SERVICE}" \
    || fail "FR-SCR-010: current API contract major must remain v1"
  grep -Fq 'import "./v1/service.tsp"' "${CONTRACT_MAIN}" \
    || fail "FR-SCR-010: TypeSpec main must import the v1 service surface"
  if grep -Eq 'contracts/v2|/api/v2' "${CONTRACT_MAIN}" "${CONTRACT_SERVICE}"; then
    fail "FR-SCR-010: unguided v2 contract references are forbidden"
  fi
  pass "FR-SCR-010 current contract major is v1 with no unguided v2 surface"

  local pg_image migrate_block
  pg_image="$(awk '
    /^  postgres:[[:space:]]*$/ { in_pg = 1; next }
    in_pg && /^  [A-Za-z0-9_-]+:/ { exit }
    in_pg && /^    image:[[:space:]]*/ { print $2; exit }
  ' "${COMPOSE_FILE}")"
  [[ "${pg_image}" == "${PG_IMAGE_PIN}" ]] \
    || fail "compose postgres image pin mismatch"

  migrate_block="$(require_service_block "${COMPOSE_FILE}" "migrate")"
  printf '%s\n' "${migrate_block}" | grep -Fq "/app/migrate" \
    || fail "compose migrate one-shot must invoke /app/migrate"
  printf '%s\n' "${migrate_block}" | grep -Eq "postgres:" \
    || fail "compose migrate one-shot must depend on postgres"
  pass "compose migrate one-shot and PostgreSQL 19.0 pin are present"

  grep -Fq 'dirname "${LEWO_ROLLBACK_REPORT_PATH}"' "${REHEARSAL_SCRIPT}" \
    || fail "optional report emission must require LEWO_ROLLBACK_REPORT_PATH"
  pass "optional report emission requires LEWO_ROLLBACK_REPORT_PATH"

  check_write_pause_control_policy
  check_rehearsal_order_policy
}

check_write_pause_control_policy() {
  local probe_set="SET default_transaction_read_only"
  probe_set+=" = on"
  if grep -Fq "${probe_set}" "${REHEARSAL_SCRIPT}"; then
    fail "write-denial probe must not independently enable default_transaction_read_only"
  fi
  grep -Fq 'BEFORE INSERT ON language_profile.language_sets' "${REHEARSAL_SCRIPT}" \
    || fail "write-pause control must attach to language_profile.language_sets inserts"
  grep -Fq 'profile writes are paused because prior runtime cannot read accepted state' \
    "${REHEARSAL_SCRIPT}" \
    || fail "write-pause control must reject writes with a distinctive pause error"
  pass "write-pause control is attached to the profile language_sets write path"
}

export_libpq() {
  export PGHOST="${LEWO_ROLLBACK_PGHOST:-${PGHOST:-}}"
  export PGPORT="${LEWO_ROLLBACK_PGPORT:-${PGPORT:-5432}}"
  export PGUSER="${LEWO_ROLLBACK_PGUSER:-${PGUSER:-lewo_migrate}}"
  export PGDATABASE="${LEWO_ROLLBACK_PGDATABASE:-${PGDATABASE:-lewo}}"
  if [[ -z "${PGPASSWORD:-}" && -n "${LEWO_POSTGRES_PASSWORD:-}" ]]; then
    export PGPASSWORD="${LEWO_POSTGRES_PASSWORD}"
  fi
  [[ -n "${PGHOST}" ]] || fail "isolated rehearsal host is required (LEWO_ROLLBACK_PGHOST or PGHOST)"
  [[ -n "${PGPASSWORD:-}" ]] || fail "PGPASSWORD or LEWO_POSTGRES_PASSWORD is required"
}

docker_pg_network_args() {
  if [[ -n "${LEWO_ROLLBACK_DOCKER_NETWORK:-}" ]]; then
    printf '%s\n' --network "${LEWO_ROLLBACK_DOCKER_NETWORK}"
    return
  fi
  case "${PGHOST}" in
    127.0.0.1|localhost|::1) printf '%s\n' --network host ;;
    *)
      printf '%s\n' --network host --add-host=host.docker.internal:host-gateway
      ;;
  esac
}

run_pg_bin() {
  local bin="$1"
  shift
  if command -v "${bin}" >/dev/null 2>&1; then
    "${bin}" "$@"
    return
  fi
  command -v docker >/dev/null 2>&1 || fail "${bin} is required (install PostgreSQL client tools or docker)"
  local -a net_args=()
  mapfile -t net_args < <(docker_pg_network_args)
  docker run --rm -i \
    "${net_args[@]}" \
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

table_count() {
  local schema="$1"
  local table="$2"
  psql_tAc "SELECT COUNT(*)::text FROM ${schema}.${table}"
}

check_postgres_major() {
  local major
  major="$(psql_tAc "SELECT current_setting('server_version_num')::int / 10000")"
  [[ "${major}" == "${PG_MAJOR_REQUIRED}" ]] \
    || fail "rehearsal PostgreSQL major must be ${PG_MAJOR_REQUIRED}, got '${major}'"
  printf '%s\n' "${major}"
}

check_empty_database_compatibility() {
  local schema
  for schema in identity_access language_profile onboarding; do
    local present
    present="$(psql_tAc "SELECT COALESCE((SELECT 1 FROM information_schema.schemata WHERE schema_name = '${schema}'), 0)")"
    [[ "${present}" == "1" ]] || fail "empty-database compatibility: schema ${schema} missing"
  done

  local versions
  versions="$(psql_tAc "SELECT COUNT(*) FROM public._sqlx_migrations")"
  [[ "${versions}" -gt 0 ]] || fail "empty-database compatibility: _sqlx_migrations is empty"

  local sets ops assigns exposures outbox
  sets="$(table_count language_profile language_sets)"
  ops="$(table_count language_profile profile_operations)"
  assigns="$(table_count onboarding experiment_assignments)"
  exposures="$(table_count onboarding counted_exposures)"
  outbox="$(psql_tAc "SELECT COUNT(*) FROM language_profile.profile_outbox WHERE processed_at IS NULL")"
  [[ "${sets}" == "0" && "${ops}" == "0" && "${assigns}" == "0" && "${exposures}" == "0" && "${outbox}" == "0" ]] \
    || fail "empty-database compatibility requires zero accepted versions/operations/assignments/exposures/pending outbox"
  pass "empty-database migration compatibility"
}

seed_accepted_state() {
  local existing
  existing="$(table_count language_profile language_sets)"
  if [[ "${existing}" != "0" ]]; then
    [[ "${existing}" == "1" ]] || fail "unexpected pre-existing language_sets count ${existing}"
    pass "accepted-state fixture already present"
    return
  fi

  psql_q <<SQL
SET client_min_messages TO warning;
CREATE SCHEMA IF NOT EXISTS rollback_rehearsal;

INSERT INTO language_profile.language_catalogue_versions(
    catalogue_version, status, published_at, content_digest)
VALUES (1, 'draft', NULL, decode(repeat('ab', 32), 'hex'));
INSERT INTO language_profile.language_option_revisions(
    catalogue_version, language_option_id, language_subtag, script_subtag,
    region_subtag, bcp47_tag, direction, native_supported, learning_supported,
    target_supported, requires_script_selection, localized_name_key, autonym_nfc)
VALUES
    (1, '${NATIVE_OPTION}', 'en', NULL, NULL, 'en', 'ltr', true, true, true, false, 'name.en', 'en'),
    (1, '${LEARNING_OPTION}', 'fr', NULL, NULL, 'fr', 'ltr', true, true, true, false, 'name.fr', 'fr'),
    (1, '${TARGET_OPTION}', 'de', NULL, NULL, 'de', 'ltr', true, true, true, false, 'name.de', 'de');
UPDATE language_profile.language_catalogue_versions
   SET status = 'active', published_at = now()
 WHERE catalogue_version = 1;

INSERT INTO language_profile.language_profiles(
    product_user_id, account_binding_id, active_language_set_id, active_version, updated_at)
VALUES ('${OWNER}', '${BINDING}', NULL, 0, now());

BEGIN;
INSERT INTO language_profile.language_sets(
    language_set_id, product_user_id, version, native_option_id, learning_option_id,
    catalogue_version, normalization_rule_version, accepted_operation_id, created_at)
VALUES (
    '${LANGUAGE_SET}', '${OWNER}', 1, '${NATIVE_OPTION}', '${LEARNING_OPTION}',
    1, 'normalization-v1', '${ACCEPTED_OPERATION}', now());
INSERT INTO language_profile.language_set_targets(language_set_id, target_option_id)
VALUES ('${LANGUAGE_SET}', '${TARGET_OPTION}');
COMMIT;

UPDATE language_profile.language_profiles
   SET active_language_set_id = '${LANGUAGE_SET}', active_version = 1, updated_at = now()
 WHERE product_user_id = '${OWNER}';

INSERT INTO language_profile.profile_operations(
    operation_id, product_user_id, account_binding_id,
    onboarding_session_id, document_id, correlation_id,
    authorized_at, expires_at, state, result_kind,
    resulting_language_set_id, resulting_version, current_version,
    result_contract_major, completed_at)
VALUES (
    '${ACCEPTED_OPERATION}', '${OWNER}', '${BINDING}',
    '${SESSION}', '${DOCUMENT}', '${CORRELATION}',
    now() - interval '1 hour', now() + interval '6 days', 'terminal', 'accepted',
    '${LANGUAGE_SET}', 1, 1, ${CONTRACT_MAJOR_REQUIRED}, now());

INSERT INTO language_profile.profile_outbox(
    event_id, event_type, event_version, aggregate_id, product_user_id,
    occurred_at, payload, available_at, attempt_count, processed_at, last_error_code)
VALUES (
    '${OUTBOX}', 'FirstLanguageSetAcceptedV1', 1, '${LANGUAGE_SET}', '${OWNER}',
    now(),
    '{"language_set_version":1}'::jsonb,
    now(), 0, NULL, NULL);

UPDATE onboarding.experiment_configurations
   SET status = 'active', started_at = now(), updated_at = now()
 WHERE experiment_id = '${EXPERIMENT_ID}'
   AND experiment_version = 1
   AND status = 'draft';

INSERT INTO onboarding.onboarding_sessions(
    onboarding_session_id, product_user_id, correlation_id, status, created_at, expires_at)
VALUES ('${SESSION}', '${OWNER}', '${CORRELATION}', 'open', now(), now() + interval '1 day');

INSERT INTO onboarding.experiment_assignments(
    assignment_id, product_user_id, experiment_id, experiment_version, variant,
    bucket, assignment_rule_version, eligibility_policy_version, assigned_at)
VALUES (
    '${ASSIGNMENT}', '${OWNER}', '${EXPERIMENT_ID}', 1, 'guided',
    1, 'layout-v1', 'adult-confirmed-v1', now());

INSERT INTO onboarding.screen_document_resolutions(
    document_id, onboarding_session_id, product_user_id, operation_id, correlation_id,
    account_binding_id, capabilities_digest, capability_rule_version, resolution_state,
    schema_version, document_version, catalogue_version, presentation_locale, direction,
    required_component_manifest, document_digest, assignment_id, experiment_version,
    variant, created_at, issued_at, expires_at,
    timing_anchor_id, timing_anchor_key_id, timing_anchor_at)
VALUES (
    '${DOCUMENT}', '${SESSION}', '${OWNER}', '${DOCUMENT_OPERATION}', '${CORRELATION}',
    '${DOCUMENT_BINDING}', decode(repeat('11', 32), 'hex'), 'capability-rule-v1', 'issued',
    '1', 1, 1, 'en', 'ltr', '{}'::jsonb, decode(repeat('22', 32), 'hex'),
    '${ASSIGNMENT}', 1, 'guided', now(), now(), now() + interval '1 hour',
    '${TIMING_ANCHOR}', 'k1', now());

BEGIN;
INSERT INTO onboarding.onboarding_event_ingestions(
    event_id, product_user_id, onboarding_session_id, document_id, event_type,
    schema_version, correlation_id, platform, application_version,
    canonical_payload_hmac, payload_hmac_key_id, hash_rule_version,
    occurred_at, received_at, assignment_id, experiment_id, experiment_version,
    ingestion_result, canonical_exposure_at, created_at)
VALUES (
    '${EVENT}', '${OWNER}', '${SESSION}', '${DOCUMENT}', 'experiment_variant_rendered',
    1, '${CORRELATION}', 'web', '1.0.0', decode(repeat('33', 32), 'hex'), 'k-event', 'hash-v1',
    now(), now(), '${ASSIGNMENT}', '${EXPERIMENT_ID}', 1, 'counted', now(), now());
INSERT INTO onboarding.counted_exposures(
    counted_exposure_id, product_user_id, experiment_id, experiment_version,
    assignment_id, event_id, onboarding_session_id, document_id, variant,
    canonical_exposure_at, received_at, timing_mode, timing_rule_version)
SELECT
    '${EXPOSURE}', '${OWNER}', '${EXPERIMENT_ID}', 1,
    '${ASSIGNMENT}', '${EVENT}', '${SESSION}', '${DOCUMENT}', 'guided',
    canonical_exposure_at, received_at, 'online_received', 'timing-v1'
  FROM onboarding.onboarding_event_ingestions
 WHERE event_id = '${EVENT}';
COMMIT;
SQL

  local sets ops assigns exposures outbox contract_major
  sets="$(table_count language_profile language_sets)"
  ops="$(table_count language_profile profile_operations)"
  assigns="$(table_count onboarding experiment_assignments)"
  exposures="$(table_count onboarding counted_exposures)"
  outbox="$(psql_tAc "SELECT COUNT(*) FROM language_profile.profile_outbox WHERE processed_at IS NULL")"
  contract_major="$(psql_tAc "SELECT result_contract_major::text FROM language_profile.profile_operations WHERE operation_id = '${ACCEPTED_OPERATION}'")"
  [[ "${sets}" == "1" ]] || fail "seed must persist exactly one accepted LanguageSet version"
  [[ "${ops}" == "1" ]] || fail "seed must persist the accepted operation outcome"
  [[ "${assigns}" == "1" ]] || fail "seed must persist one assignment (Active experiment required)"
  [[ "${exposures}" == "1" ]] || fail "seed must persist one counted exposure"
  [[ "${outbox}" == "1" ]] || fail "seed must persist one pending outbox row"
  [[ "${contract_major}" == "${CONTRACT_MAJOR_REQUIRED}" ]] \
    || fail "accepted operation contract major must be ${CONTRACT_MAJOR_REQUIRED}"
  pass "seeded accepted versions, operations, assignments, exposures, and pending outbox"
}

fingerprint_family() {
  local sql="$1"
  local digest
  digest="$(psql_tAc "${sql}")"
  [[ -n "${digest}" && "${digest}" != "null" ]] || fail "accepted-state fingerprint missing"
  printf '%s\n' "${digest}"
}

snapshot_accepted_state() {
  VERSIONS_DIGEST="$(fingerprint_family "
    SELECT md5(string_agg(s::text, '|' ORDER BY language_set_id::text))
      FROM language_profile.language_sets s")"
  OPERATIONS_DIGEST="$(fingerprint_family "
    SELECT md5(string_agg(o::text, '|' ORDER BY operation_id::text))
      FROM language_profile.profile_operations o")"
  ASSIGNMENTS_DIGEST="$(fingerprint_family "
    SELECT md5(string_agg(a::text, '|' ORDER BY assignment_id::text))
      FROM onboarding.experiment_assignments a")"
  EXPOSURES_DIGEST="$(fingerprint_family "
    SELECT md5(string_agg(e::text, '|' ORDER BY counted_exposure_id::text))
      FROM onboarding.counted_exposures e")"
  OUTBOX_DIGEST="$(fingerprint_family "
    SELECT md5(string_agg(x::text, '|' ORDER BY event_id::text))
      FROM language_profile.profile_outbox x
     WHERE processed_at IS NULL")"
  pass "captured accepted-state fingerprints"
}

current_fingerprint() {
  local family="$1"
  case "${family}" in
    versions) fingerprint_family "
      SELECT md5(string_agg(s::text, '|' ORDER BY language_set_id::text))
        FROM language_profile.language_sets s" ;;
    operations) fingerprint_family "
      SELECT md5(string_agg(o::text, '|' ORDER BY operation_id::text))
        FROM language_profile.profile_operations o" ;;
    assignments) fingerprint_family "
      SELECT md5(string_agg(a::text, '|' ORDER BY assignment_id::text))
        FROM onboarding.experiment_assignments a" ;;
    exposures) fingerprint_family "
      SELECT md5(string_agg(e::text, '|' ORDER BY counted_exposure_id::text))
        FROM onboarding.counted_exposures e" ;;
    outbox) fingerprint_family "
      SELECT md5(string_agg(x::text, '|' ORDER BY event_id::text))
        FROM language_profile.profile_outbox x
       WHERE processed_at IS NULL" ;;
    *) fail "unknown fingerprint family ${family}" ;;
  esac
}

assert_accepted_state_preserved() {
  [[ "$(current_fingerprint versions)" == "${VERSIONS_DIGEST}" ]] \
    || fail "accepted LanguageSet versions were rewritten"
  [[ "$(current_fingerprint operations)" == "${OPERATIONS_DIGEST}" ]] \
    || fail "accepted operation outcomes were rewritten"
  [[ "$(current_fingerprint assignments)" == "${ASSIGNMENTS_DIGEST}" ]] \
    || fail "accepted assignments were rewritten"
  [[ "$(current_fingerprint exposures)" == "${EXPOSURES_DIGEST}" ]] \
    || fail "accepted exposures were rewritten"
  [[ "$(current_fingerprint outbox)" == "${OUTBOX_DIGEST}" ]] \
    || fail "pending outbox rows were rewritten"
  local retry_kind retry_version
  retry_kind="$(psql_tAc "SELECT result_kind FROM language_profile.profile_operations WHERE operation_id = '${ACCEPTED_OPERATION}'")"
  retry_version="$(psql_tAc "SELECT resulting_version::text FROM language_profile.profile_operations WHERE operation_id = '${ACCEPTED_OPERATION}'")"
  [[ "${retry_kind}" == "accepted" && "${retry_version}" == "1" ]] \
    || fail "idempotent retry must still observe the accepted version-1 outcome"
  pass "accepted LanguageSet versions, operations, assignments, and exposures preserved"
}

prove_language_set_not_rewritten() {
  if psql_q -c "UPDATE language_profile.language_sets SET normalization_rule_version = 'tampered' WHERE language_set_id = '${LANGUAGE_SET}'" \
      >/dev/null 2>&1; then
    fail "accepted LanguageSet rows must remain immutable during rollback rehearsal"
  fi
  pass "accepted LanguageSet rows reject rewrite"
}

WRITE_PAUSE_ERROR="profile writes are paused because prior runtime cannot read accepted state"
WRITE_PROBE_SET="f1f1f1f1-f1f1-41f1-81f1-f1f1f1f1f1f1"
WRITE_PROBE_OPERATION="f2f2f2f2-f2f2-42f2-82f2-f2f2f2f2f2f2"

profile_write_pause_trigger_count() {
  psql_tAc "
    SELECT COUNT(*)::text
      FROM pg_catalog.pg_trigger AS t
      JOIN pg_catalog.pg_class AS c ON c.oid = t.tgrelid
      JOIN pg_catalog.pg_namespace AS n ON n.oid = c.relnamespace
     WHERE NOT t.tgisinternal
       AND n.nspname = 'language_profile'
       AND c.relname = 'language_sets'
       AND t.tgname = 'profile_write_pause_trg'"
}

# Same INSERT shape as SqlxProfileRepository::store_immutable_language_set.
profile_language_set_write_sql() {
  cat <<SQL
INSERT INTO language_profile.language_sets(
    language_set_id, product_user_id, version, native_option_id, learning_option_id,
    catalogue_version, normalization_rule_version, accepted_operation_id, created_at)
VALUES (
    '${WRITE_PROBE_SET}', '${OWNER}', 2, '${NATIVE_OPTION}', '${LEARNING_OPTION}',
    1, 'normalization-v1', '${WRITE_PROBE_OPERATION}', now());
SQL
}

install_profile_write_pause_control() {
  psql_q <<SQL
SET client_min_messages TO warning;
CREATE SCHEMA IF NOT EXISTS rollback_rehearsal;

CREATE OR REPLACE FUNCTION rollback_rehearsal.enforce_profile_write_pause()
RETURNS trigger
LANGUAGE plpgsql
AS \$\$
DECLARE
  v_status text;
BEGIN
  SELECT g.write_status
    INTO v_status
    FROM rollback_rehearsal.gate AS g
   LIMIT 1;
  IF v_status IS DISTINCT FROM 'open' THEN
    RAISE EXCEPTION '${WRITE_PAUSE_ERROR}';
  END IF;
  RETURN NEW;
EXCEPTION
  WHEN undefined_table THEN
    RAISE EXCEPTION '${WRITE_PAUSE_ERROR}';
END;
\$\$;

DROP TRIGGER IF EXISTS profile_write_pause_trg ON language_profile.language_sets;
CREATE TRIGGER profile_write_pause_trg
    BEFORE INSERT ON language_profile.language_sets
    FOR EACH ROW
    EXECUTE PROCEDURE rollback_rehearsal.enforce_profile_write_pause();
SQL
}

simulate_prior_runtime_cannot_read() {
  psql_q <<SQL
SET client_min_messages TO warning;
CREATE SCHEMA IF NOT EXISTS rollback_rehearsal;
DROP TABLE IF EXISTS rollback_rehearsal.gate;
CREATE TABLE rollback_rehearsal.gate (
    write_status text NOT NULL CHECK (write_status IN ('open', 'paused')),
    prior_runtime_can_read boolean NOT NULL,
    contract_major integer NOT NULL
);
INSERT INTO rollback_rehearsal.gate (write_status, prior_runtime_can_read, contract_major)
VALUES ('paused', false, 2);
SQL
  install_profile_write_pause_control
  local can_read major status attached
  can_read="$(psql_tAc "SELECT prior_runtime_can_read::text FROM rollback_rehearsal.gate")"
  major="$(psql_tAc "SELECT contract_major::text FROM rollback_rehearsal.gate")"
  status="$(psql_tAc "SELECT write_status FROM rollback_rehearsal.gate")"
  attached="$(profile_write_pause_trigger_count)"
  [[ "${can_read}" == "false" && "${major}" != "${CONTRACT_MAJOR_REQUIRED}" ]] \
    || fail "prior-runtime incompatibility marker was not installed"
  [[ "${status}" == "paused" ]] \
    || fail "incompatibility probe must activate the profile write-pause control"
  [[ "${attached}" == "1" ]] \
    || fail "incompatibility probe must attach the write-pause trigger to language_profile.language_sets"
  [[ ! -d "${CONTRACT_V2_DIR}" ]] \
    || fail "FR-SCR-010: simulated breaking major lacks a reviewed v2 contract"
  pass "prior runtime cannot read simulated breaking contract major"
}

pause_profile_writes() {
  local can_read attached status
  can_read="$(psql_tAc "SELECT prior_runtime_can_read::text FROM rollback_rehearsal.gate")"
  [[ "${can_read}" == "false" ]] \
    || fail "profile writes pause only when the prior runtime cannot read accepted state"
  attached="$(profile_write_pause_trigger_count)"
  [[ "${attached}" == "1" ]] \
    || fail "write-pause trigger must already be attached to language_profile.language_sets"
  psql_q -c "UPDATE rollback_rehearsal.gate SET write_status = 'paused'" >/dev/null
  status="$(psql_tAc "SELECT write_status FROM rollback_rehearsal.gate")"
  [[ "${status}" == "paused" ]] || fail "profile writes were not paused"
  pass "writes paused before rollback because prior runtime cannot read accepted state"
}

prove_profile_write_denied() {
  local attached output
  attached="$(profile_write_pause_trigger_count)"
  [[ "${attached}" == "1" ]] \
    || fail "write-denial probe requires the language_sets write-pause trigger"
  local sql
  sql="$(profile_language_set_write_sql)"
  if output="$(psql_q -c "${sql}" 2>&1)"; then
    fail "profile write succeeded while writes were paused"
  fi
  printf '%s\n' "${output}" | grep -Fq "${WRITE_PAUSE_ERROR}" \
    || fail "profile write must be rejected by the write-pause control on language_sets"
  if printf '%s\n' "${output}" | grep -Eqi 'read-only transaction|default_transaction_read_only'; then
    fail "profile write denial must not rely on an independent session read-only probe"
  fi
  pass "paused profile writes fail closed via language_sets write-pause control (${WRITE_PAUSE_ERROR})"
}

rollback_unreadable_marker() {
  psql_q -c "UPDATE rollback_rehearsal.gate
                SET prior_runtime_can_read = true,
                    contract_major = ${CONTRACT_MAJOR_REQUIRED}
              WHERE write_status = 'paused'" >/dev/null
  local can_read major status attached
  can_read="$(psql_tAc "SELECT prior_runtime_can_read::text FROM rollback_rehearsal.gate")"
  major="$(psql_tAc "SELECT contract_major::text FROM rollback_rehearsal.gate")"
  status="$(psql_tAc "SELECT write_status FROM rollback_rehearsal.gate")"
  attached="$(profile_write_pause_trigger_count)"
  [[ "${can_read}" == "true" && "${major}" == "${CONTRACT_MAJOR_REQUIRED}" ]] \
    || fail "rollback did not restore prior-runtime readable contract major ${CONTRACT_MAJOR_REQUIRED}"
  [[ "${status}" == "paused" ]] \
    || fail "writes must remain paused until accepted-state preservation is verified"
  [[ "${attached}" == "1" ]] \
    || fail "write-pause trigger must remain attached until writes resume"
  pass "rolled back unreadable marker to FR-SCR-010 major ${CONTRACT_MAJOR_REQUIRED}"
}

resume_profile_writes() {
  local can_read major attached status
  can_read="$(psql_tAc "SELECT prior_runtime_can_read::text FROM rollback_rehearsal.gate")"
  major="$(psql_tAc "SELECT contract_major::text FROM rollback_rehearsal.gate")"
  [[ "${can_read}" == "true" && "${major}" == "${CONTRACT_MAJOR_REQUIRED}" ]] \
    || fail "must not resume writes before rollback compatibility restores readable major ${CONTRACT_MAJOR_REQUIRED}"
  attached="$(profile_write_pause_trigger_count)"
  [[ "${attached}" == "1" ]] \
    || fail "resume must keep the language_sets write-pause control installed"
  psql_q -c "UPDATE rollback_rehearsal.gate SET write_status = 'open'" >/dev/null
  status="$(psql_tAc "SELECT write_status FROM rollback_rehearsal.gate")"
  [[ "${status}" == "open" ]] || fail "writes were not resumed after compatibility passed"
  pass "resumed writes after compatibility evidence passed"
}

prove_profile_writes_resumed() {
  local attached status
  attached="$(profile_write_pause_trigger_count)"
  status="$(psql_tAc "SELECT write_status FROM rollback_rehearsal.gate")"
  [[ "${attached}" == "1" && "${status}" == "open" ]] \
    || fail "resumed writes must still go through the open language_sets write-pause control"
  local sql
  sql="$(profile_language_set_write_sql)"
  psql_q -c "BEGIN; ${sql} ROLLBACK;" >/dev/null
  pass "profile writes resume through the open language_sets write-pause control"
}

emit_hooks() {
  local result="$1"
  local major="$2"
  local report
  report="$(cat <<EOF
{
  "schemaVersion": "lewo-language-profile-rollback-rehearsal/v1",
  "result": "${result}",
  "postgresMajor": ${major},
  "contractMajor": ${CONTRACT_MAJOR_REQUIRED},
  "emptyDatabaseCompatible": true,
  "acceptedStatePreserved": true,
  "writesPausedBeforeRollback": true,
  "versionsDigest": "${VERSIONS_DIGEST}",
  "operationsDigest": "${OPERATIONS_DIGEST}",
  "assignmentsDigest": "${ASSIGNMENTS_DIGEST}",
  "exposuresDigest": "${EXPOSURES_DIGEST}",
  "pendingOutboxDigest": "${OUTBOX_DIGEST}"
}
EOF
)"
  printf '%s\n' "ROLLBACK_REHEARSAL_HOOK result=${result}"
  printf '%s\n' "ROLLBACK_REHEARSAL_HOOK postgres_major=${major}"
  printf '%s\n' "ROLLBACK_REHEARSAL_HOOK contract_major=${CONTRACT_MAJOR_REQUIRED}"
  printf '%s\n' "ROLLBACK_REHEARSAL_HOOK empty_compatible=true"
  printf '%s\n' "ROLLBACK_REHEARSAL_HOOK accepted_state_preserved=true"
  printf '%s\n' "ROLLBACK_REHEARSAL_HOOK writes_paused_before_rollback=true"
  printf '%s\n' "ROLLBACK_REHEARSAL_HOOK versions_digest=${VERSIONS_DIGEST}"
  printf '%s\n' "ROLLBACK_REHEARSAL_HOOK operations_digest=${OPERATIONS_DIGEST}"
  printf '%s\n' "ROLLBACK_REHEARSAL_HOOK assignments_digest=${ASSIGNMENTS_DIGEST}"
  printf '%s\n' "ROLLBACK_REHEARSAL_HOOK exposures_digest=${EXPOSURES_DIGEST}"
  printf '%s\n' "ROLLBACK_REHEARSAL_HOOK pending_outbox_digest=${OUTBOX_DIGEST}"
  printf '%s\n' "${report}"
  if [[ -n "${LEWO_ROLLBACK_REPORT_PATH:-}" ]]; then
    local report_dir
    report_dir="$(dirname "${LEWO_ROLLBACK_REPORT_PATH}")"
    mkdir -p "${report_dir}"
    printf '%s\n' "${report}" >"${LEWO_ROLLBACK_REPORT_PATH}"
  fi
}

run_rehearsal() {
  export_libpq
  local major
  major="$(check_postgres_major)"
  check_empty_database_compatibility
  seed_accepted_state
  snapshot_accepted_state
  prove_language_set_not_rewritten
  assert_accepted_state_preserved
  simulate_prior_runtime_cannot_read
  pause_profile_writes
  prove_profile_write_denied
  assert_accepted_state_preserved
  rollback_unreadable_marker
  assert_accepted_state_preserved
  resume_profile_writes
  prove_profile_writes_resumed
  emit_hooks "pass" "${major}"
  pass "rollback rehearsal complete"
}

case "${mode}" in
  topology)
    check_topology
    pass "topology-only checks complete"
    ;;
  rehearse)
    if [[ -n "${REPO_ROOT}" && -f "${COMPOSE_FILE}" ]]; then
      check_topology
    fi
    run_rehearsal
    ;;
  *)
    fail "internal: unknown mode ${mode}"
    ;;
esac
