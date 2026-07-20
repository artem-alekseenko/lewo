#!/usr/bin/env bash
# Authoritative quickstart filter discovery/execution helper.
# Phase 3 creates this mechanism; do not treat full-registry green as a Phase 3 gate.
set -euo pipefail

usage() {
  cat <<'EOF'
Usage:
  deploy/scripts/verify-quickstart-filters.sh --list
  deploy/scripts/verify-quickstart-filters.sh --run

--list  Discover tests for each authoritative filter; fail on zero discoveries.
--run   Discover, then execute each filtered suite; fail on discovery or suite errors.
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

count_tests() {
  # Count libtest discovery lines ending with ": test".
  local output="$1"
  local count=0
  local line
  while IFS= read -r line || [[ -n "${line}" ]]; do
    if [[ "${line}" == *": test" ]]; then
      count=$((count + 1))
    fi
  done <<<"${output}"
  printf '%s' "${count}"
}

discover_filter() {
  local filter="$1"
  local output
  local count

  set +e
  output="$(
    cd "${BACKEND_DIR}" && cargo test --locked --workspace "${filter}" -- --list 2>&1
  )"
  local status=$?
  set -e

  if [[ ${status} -ne 0 ]]; then
    echo "error: cargo test --list failed for filter '${filter}'" >&2
    printf '%s\n' "${output}" >&2
    return 1
  fi

  count="$(count_tests "${output}")"
  if [[ "${count}" -eq 0 ]]; then
    echo "error: filter '${filter}' discovered zero tests" >&2
    printf '%s\n' "${output}" >&2
    return 1
  fi

  echo "filter=${filter} discovered=${count}"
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

for filter in "${FILTERS[@]}"; do
  discover_filter "${filter}"
  if [[ "${mode}" == "run" ]]; then
    run_filter "${filter}"
  fi
done

echo "verify-quickstart-filters: ${mode} completed for ${#FILTERS[@]} filters"
