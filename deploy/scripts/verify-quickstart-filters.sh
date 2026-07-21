#!/usr/bin/env bash
# Authoritative quickstart filter discovery/execution helper.
# Phase 3 creates this mechanism; do not treat full-registry green as a Phase 3 gate.
set -euo pipefail

usage() {
  cat <<'EOF'
Usage:
  deploy/scripts/verify-quickstart-filters.sh --list
  deploy/scripts/verify-quickstart-filters.sh --run

--list  Validate prefix membership for each authoritative filter; fail on zero valid
        members, substring collisions, or ambiguous multi-prefix membership.
--run   Validate discovery first, then execute each filtered suite; fail on discovery or
        suite errors.
EOF
}

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"
BACKEND_DIR="${REPO_ROOT}/backend"

if [[ ! -f "${BACKEND_DIR}/Cargo.toml" ]]; then
  echo "error: backend workspace not found at ${BACKEND_DIR}/Cargo.toml" >&2
  exit 1
fi

# Authoritative filter list (must stay aligned with backend/crates/lewo_tests/README.md).
FILTERS=(
  contract_
  architecture_
  auth_
  identity_
  eligibility_
  rate_limit_
  profile_domain_
  profile_postgres_
  profile_concurrency_
  operation_replay_
  operation_resurrection_
  screen_document_
  offline_sync_
  analytics_delivery_fault_
  experiment_assignment_
  exposure_timing_
  onboarding_event_idempotency_
  experiment_analysis_
  observability_
  fault_injection_
  owner_export_
  retention_
  deletion_contribution_
)

mode=""
if [[ $# -ne 1 ]]; then
  usage >&2
  exit 2
fi
case "$1" in
  --list) mode="list" ;;
  --run) mode="run" ;;
  -h|--help)
    usage
    exit 0
    ;;
  *)
    usage >&2
    exit 2
    ;;
esac

declare -a ALL_QUALIFIED=()
declare -a AMBIGUOUS_LINES=()
declare -A VALID_COUNT=()
declare -A COLLISION_LINES=()
IGNORED_DOCTESTS=0

for filter in "${FILTERS[@]}"; do
  VALID_COUNT["${filter}"]=0
  COLLISION_LINES["${filter}"]=""
done

leaf_name() {
  local qualified="$1"
  if [[ "${qualified}" == *"::"* ]]; then
    printf '%s' "${qualified##*::}"
  else
    printf '%s' "${qualified}"
  fi
}

contains_filter_substring() {
  local haystack="$1"
  local needle="$2"
  case "${haystack}" in
    *"${needle}"*) return 0 ;;
    *) return 1 ;;
  esac
}

starts_with_filter_prefix() {
  local leaf="$1"
  local prefix="$2"
  case "${leaf}" in
    "${prefix}"*) return 0 ;;
    *) return 1 ;;
  esac
}

is_rustdoc_test_list_entry() {
  local qualified="$1"
  [[ "${qualified}" == *" - "* && "${qualified}" == *"(line "* ]]
}

parse_test_list_line() {
  local line="$1"
  case "${line}" in
    *": test")
      local qualified="${line%: test}"
      if is_rustdoc_test_list_entry "${qualified}"; then
        IGNORED_DOCTESTS=$((IGNORED_DOCTESTS + 1))
        return 0
      fi
      ALL_QUALIFIED+=("${qualified}")
      ;;
  esac
}

append_collision_line() {
  local filter="$1"
  local qualified="$2"
  local leaf="$3"
  local match_site="$4"

  if [[ -n "${COLLISION_LINES[${filter}]}" ]]; then
    COLLISION_LINES["${filter}"]+=$'\n'
  fi
  COLLISION_LINES["${filter}"]+="  collision prefix=${filter} qualified=${qualified} leaf=${leaf} match_site=${match_site}"
}

classify_qualified_name() {
  local qualified="$1"
  local leaf
  local filter
  local prefix_count=0
  local matching_prefixes=""
  leaf="$(leaf_name "${qualified}")"

  for filter in "${FILTERS[@]}"; do
    if starts_with_filter_prefix "${leaf}" "${filter}"; then
      prefix_count=$((prefix_count + 1))
      if [[ -n "${matching_prefixes}" ]]; then
        matching_prefixes+=","
      fi
      matching_prefixes+="${filter}"
      VALID_COUNT["${filter}"]=$((VALID_COUNT["${filter}"] + 1))
    fi
  done

  if [[ ${prefix_count} -gt 1 ]]; then
    AMBIGUOUS_LINES+=(
      "  ambiguous qualified=${qualified} leaf=${leaf} prefixes=${matching_prefixes}"
    )
  fi

  for filter in "${FILTERS[@]}"; do
    if starts_with_filter_prefix "${leaf}" "${filter}"; then
      continue
    fi
    if contains_filter_substring "${qualified}" "${filter}"; then
      if contains_filter_substring "${leaf}" "${filter}"; then
        append_collision_line "${filter}" "${qualified}" "${leaf}" "leaf"
      else
        append_collision_line "${filter}" "${qualified}" "${leaf}" "qualified_path"
      fi
    fi
  done
}

collect_workspace_test_list() {
  local output
  local line

  set +e
  output="$(
    cd "${BACKEND_DIR}" && cargo test --locked --workspace -- --list 2>&1
  )"
  local status=$?
  set -e

  if [[ ${status} -ne 0 ]]; then
    echo "error: cargo test --locked --workspace -- --list failed" >&2
    printf '%s\n' "${output}" >&2
    return 1
  fi

  while IFS= read -r line || [[ -n "${line}" ]]; do
    parse_test_list_line "${line}"
  done <<<"${output}"
}

validate_registry_membership() {
  local failed=0
  local filter
  local line

  if ! collect_workspace_test_list; then
    return 1
  fi

  echo "ignored_doctests=${IGNORED_DOCTESTS}"

  local qualified
  for qualified in "${ALL_QUALIFIED[@]}"; do
    classify_qualified_name "${qualified}"
  done

  if [[ ${#AMBIGUOUS_LINES[@]} -gt 0 ]]; then
    echo "error: discovered Rust tests with ambiguous multi-prefix leaf membership:" >&2
    for line in "${AMBIGUOUS_LINES[@]}"; do
      printf '%s\n' "${line}" >&2
    done
    failed=1
  fi

  for filter in "${FILTERS[@]}"; do
    if [[ "${VALID_COUNT[${filter}]}" -eq 0 ]]; then
      echo "error: filter '${filter}' has zero valid leaf-prefix members" >&2
      failed=1
    else
      echo "filter=${filter} valid_members=${VALID_COUNT[${filter}]}"
    fi

    if [[ -n "${COLLISION_LINES[${filter}]}" ]]; then
      echo "error: filter '${filter}' has qualified-name substring collisions (Cargo would execute unrelated tests):" >&2
      printf '%s\n' "${COLLISION_LINES[${filter}]}" >&2
      failed=1
    fi
  done

  if [[ ${failed} -ne 0 ]]; then
    return 1
  fi

  return 0
}

run_filter() {
  local filter="$1"
  echo "running filter=${filter}"
  (
    cd "${BACKEND_DIR}" && cargo test --locked --workspace "${filter}" -- --nocapture
  )
}

echo "repo_root=${REPO_ROOT}"
echo "mode=${mode}"
echo "discovery=preflight cargo test --locked --workspace -- --list with qualified-name collision checks and leaf-prefix membership"

if ! validate_registry_membership; then
  echo "verify-quickstart-filters: ${mode} failed during discovery validation" >&2
  exit 1
fi

if [[ "${mode}" == "run" ]]; then
  # `--run` uses Cargo's substring filter against complete qualified names. Preflight has
  # proved that every discovered name containing a registry prefix has a leaf starting
  # with that prefix, so filtered execution cannot pick up unrelated module-path matches.
  for filter in "${FILTERS[@]}"; do
    run_filter "${filter}"
  done
fi

echo "verify-quickstart-filters: ${mode} completed for ${#FILTERS[@]} filters"
