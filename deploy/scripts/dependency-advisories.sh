#!/usr/bin/env bash
# Rust and JavaScript dependency advisory/license checks (T301).
#
# Production Rust policy: backend/deny.toml (cargo-deny advisories + licenses).
# The accepted RUSTSEC-2023-0071 exception is temporary, scoped to rsa 0.9.10
# via jsonwebtoken 10.4.0, visible here, invalid when that package/version
# no longer matches, and removable after a compatible safe resolution.
# Raw `cargo audit` success is not the pass criterion while the exception
# remains in backend/deny.toml.
#
# Direct gated versions for sqlx, jsonwebtoken, jsonschema, and firebase are
# checked against Phase 2 gate evidence plus probe/production (or web)
# manifest/lockfile entries. Complete lockfile equality is not required.
#
# JavaScript: license allowlist on web/package-lock.json; production
# `npm audit --omit=dev` (research §1: triage output, never auto-mutate).

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"
SOURCE_ROOT="${LEWO_SCAN_SOURCE_ROOT:-${REPO_ROOT}}"
PY="${SCRIPT_DIR}/dependency_advisories.py"
DENY_TOML="${REPO_ROOT}/backend/deny.toml"
BACKEND_MANIFEST="${SOURCE_ROOT}/backend/Cargo.toml"
BACKEND_LOCK="${SOURCE_ROOT}/backend/Cargo.lock"

fail() {
  printf 'dependency-advisories FAIL: %s\n' "$1" >&2
  exit 1
}

pass() {
  printf 'dependency-advisories OK: %s\n' "$1"
}

command -v python3 >/dev/null 2>&1 || fail "python3 is required"
command -v cargo >/dev/null 2>&1 || fail "cargo is required"
command -v cargo-deny >/dev/null 2>&1 || fail "cargo-deny is required"
command -v cargo-audit >/dev/null 2>&1 || fail "cargo-audit is required"
command -v npm >/dev/null 2>&1 || fail "npm is required"
[[ -f "${PY}" ]] || fail "missing ${PY}"
[[ -f "${DENY_TOML}" ]] || fail "missing production policy ${DENY_TOML}"
[[ -f "${BACKEND_MANIFEST}" ]] || fail "missing ${BACKEND_MANIFEST}"
[[ -f "${BACKEND_LOCK}" ]] || fail "missing ${BACKEND_LOCK}"

static_out="$(python3 "${PY}" --repo-root "${REPO_ROOT}" static --source-root "${SOURCE_ROOT}")" \
  || fail "static gated-version / exception / license check failed"
printf '%s\n' "${static_out}"
exception_active=0
if grep -q 'dependency-advisories exception_active=yes' <<<"${static_out}"; then
  exception_active=1
fi

work="$(mktemp -d "${TMPDIR:-/tmp}/lewo-dependency-advisories.XXXXXX")"
cleanup() {
  rm -rf "${work}"
}
trap cleanup EXIT

npm_root="${SOURCE_ROOT}/web"
metadata_args=()
if [[ "${SOURCE_ROOT}" != "${REPO_ROOT}" ]]; then
  cd "${REPO_ROOT}"
  # Audit data only. Cargo runs outside the candidate's configuration tree,
  # and npm receives only the two files used by the production install.
  cargo metadata --locked --all-features --format-version 1 \
    --manifest-path "${BACKEND_MANIFEST}" > "${work}/metadata.json" \
    || fail "unable to resolve the frozen Cargo.lock"
  metadata_args=(--metadata-path "${work}/metadata.json")
  npm_root="${work}/web"
  mkdir "${npm_root}"
  cp -- "${SOURCE_ROOT}/web/"{package.json,package-lock.json} "${npm_root}/"
fi

audit_json="${work}/cargo-audit.json"
audit_human="${work}/cargo-audit.txt"
set +e
cargo audit --file "${BACKEND_LOCK}" --json >"${audit_json}" 2>"${work}/cargo-audit.stderr"
audit_ec=$?
cargo audit --file "${BACKEND_LOCK}" >"${audit_human}" 2>&1
set -e
# Human cargo-audit output is required for CI visibility of the reviewed
# exception; do not treat its exit status as the policy result.
cat "${audit_human}"

audit_args=(--repo-root "${REPO_ROOT}" evaluate-cargo-audit --json "${audit_json}" --exit-code "${audit_ec}")
if [[ "${exception_active}" -eq 1 ]]; then
  audit_args+=(--exception-active)
fi
python3 "${PY}" "${audit_args[@]}" \
  || fail "cargo audit evaluation failed"

cargo deny \
  --config "${DENY_TOML}" \
  --manifest-path "${BACKEND_MANIFEST}" \
  "${metadata_args[@]}" \
  --workspace \
  check advisories licenses \
  || fail "cargo deny advisories/licenses failed against backend/deny.toml"

npm_json="${work}/npm-audit.json"
set +e
npm audit --prefix "${npm_root}" --package-lock-only --omit=dev --json >"${npm_json}" 2>"${work}/npm-audit.stderr"
npm_ec=$?
npm audit --prefix "${npm_root}" --package-lock-only --omit=dev >"${work}/npm-audit.txt" 2>&1
npm_full_ec=0
npm audit --prefix "${npm_root}" --package-lock-only >"${work}/npm-audit-full.txt" 2>&1
npm_full_ec=$?
set -e
cat "${work}/npm-audit.txt"
if [[ "${npm_full_ec}" -ne 0 ]]; then
  printf 'dependency-advisories NOTE: full npm audit (including dev) is triaged and not auto-fixed:\n'
  cat "${work}/npm-audit-full.txt"
fi
# npm_ec is informational; production JSON totals are the fail-closed criterion.
python3 "${PY}" --repo-root "${REPO_ROOT}" evaluate-npm-audit --json "${npm_json}" \
  || fail "npm production audit evaluation failed"
: "${npm_ec}"

pass "Rust cargo-deny policy, visible cargo-audit exception handling, and JS production audit/licenses"
