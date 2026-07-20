#!/usr/bin/env bash
# Reproducible generated-contract verification gate (T031).
# Canonical TypeSpec project: specs/001-language-profile-onboarding/contracts/
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"
CONTRACTS="${REPO_ROOT}/specs/001-language-profile-onboarding/contracts"
GENERATED="${CONTRACTS}/generated"

status() {
  printf 'verify-generated: %s\n' "$*"
}

die() {
  printf 'verify-generated: FAIL: %s\n' "$*" >&2
  exit 1
}

require_file() {
  local path="$1"
  [[ -f "${path}" ]] || die "missing required file: ${path}"
}

hash_tree() {
  # Emit sorted "relpath<TAB>sha256" lines for every file under $1.
  local root="$1"
  (
    cd "${root}"
    find . -type f | sed 's|^\./||' | LC_ALL=C sort | while IFS= read -r rel; do
      if command -v sha256sum >/dev/null 2>&1; then
        sum="$(sha256sum -- "${rel}" | awk '{print $1}')"
      else
        sum="$(shasum -a 256 -- "${rel}" | awk '{print $1}')"
      fi
      printf '%s\t%s\n' "${rel}" "${sum}"
    done
  )
}

[[ -d "${CONTRACTS}" ]] || die "contracts project missing at ${CONTRACTS}"
require_file "${CONTRACTS}/package.json"
require_file "${CONTRACTS}/package-lock.json"
require_file "${CONTRACTS}/main.tsp"
require_file "${CONTRACTS}/tspconfig.yaml"

TMP_CONTRACTS=""
FIRST_PATHS=""
SECOND_PATHS=""
FIRST_HASHES=""
SECOND_HASHES=""

cleanup() {
  if [[ -n "${TMP_CONTRACTS}" && -d "${TMP_CONTRACTS}" ]]; then
    rm -rf "${TMP_CONTRACTS}"
  fi
  rm -f "${FIRST_PATHS:-}" "${SECOND_PATHS:-}" "${FIRST_HASHES:-}" "${SECOND_HASHES:-}"
}
trap cleanup EXIT

status "lockfile installation (canonical project)"
(
  cd "${CONTRACTS}"
  npm ci
)

status "compiler check (warnings as errors via tspconfig warn-as-error)"
(
  cd "${CONTRACTS}"
  npm run check
)

status "first generation: remove generated/ and npm run generate"
rm -rf "${GENERATED}"
(
  cd "${CONTRACTS}"
  npm run generate
)

[[ -d "${GENERATED}/openapi" ]] || die "missing generated/openapi after first generation"
[[ -d "${GENERATED}/json-schema" ]] || die "missing generated/json-schema after first generation"
[[ -f "${GENERATED}/openapi/lewo-onboarding.v1.openapi.yaml" ]] \
  || die "missing OpenAPI output lewo-onboarding.v1.openapi.yaml"

status "Git baseline comparison — unstaged (working tree vs HEAD)"
if ! git -C "${REPO_ROOT}" diff --exit-code -- "${GENERATED}" >/dev/null; then
  git -C "${REPO_ROOT}" --no-pager diff --stat -- "${GENERATED}" >&2 || true
  die "regeneration changed unstaged tracked files under contracts/generated/"
fi

status "Git baseline comparison — staged (index vs HEAD)"
if ! git -C "${REPO_ROOT}" diff --cached --exit-code -- "${GENERATED}" >/dev/null; then
  git -C "${REPO_ROOT}" --no-pager diff --cached --stat -- "${GENERATED}" >&2 || true
  die "staged contracts/generated/ differs from HEAD baseline"
fi

status "untracked-file comparison (generated tree only)"
untracked="$(
  git -C "${REPO_ROOT}" ls-files --others --exclude-standard -- "${GENERATED}" || true
)"
if [[ -n "${untracked}" ]]; then
  printf '%s\n' "${untracked}" >&2
  die "unexpected untracked files under contracts/generated/"
fi

status "second clean generation (temporary project copy)"
TMP_CONTRACTS="$(mktemp -d "${TMPDIR:-/tmp}/lewo-contracts-XXXXXX")"
if command -v rsync >/dev/null 2>&1; then
  rsync -a \
    --exclude node_modules \
    --exclude generated \
    --exclude '.DS_Store' \
    --exclude '*.swp' \
    --exclude '*~' \
    --exclude '.*.tmp' \
    "${CONTRACTS}/" "${TMP_CONTRACTS}/"
else
  mkdir -p "${TMP_CONTRACTS}"
  cp "${CONTRACTS}/package.json" "${CONTRACTS}/package-lock.json" \
    "${CONTRACTS}/main.tsp" "${CONTRACTS}/tspconfig.yaml" "${TMP_CONTRACTS}/"
  cp -a "${CONTRACTS}/v1" "${TMP_CONTRACTS}/v1"
  if [[ -d "${CONTRACTS}/fixtures" ]]; then
    cp -a "${CONTRACTS}/fixtures" "${TMP_CONTRACTS}/fixtures"
  fi
  if [[ -f "${CONTRACTS}/README.md" ]]; then
    cp "${CONTRACTS}/README.md" "${TMP_CONTRACTS}/README.md"
  fi
fi

status "lockfile installation (temporary copy)"
(
  cd "${TMP_CONTRACTS}"
  npm ci
)

status "compiler check (temporary copy)"
(
  cd "${TMP_CONTRACTS}"
  npm run check
)

status "generate (temporary copy)"
(
  cd "${TMP_CONTRACTS}"
  npm run generate
)

[[ -d "${TMP_CONTRACTS}/generated/openapi" ]] \
  || die "temporary generation missing openapi/"
[[ -d "${TMP_CONTRACTS}/generated/json-schema" ]] \
  || die "temporary generation missing json-schema/"

status "path comparison"
FIRST_PATHS="$(mktemp)"
SECOND_PATHS="$(mktemp)"
(
  cd "${GENERATED}"
  find . -type f | sed 's|^\./||' | LC_ALL=C sort
) >"${FIRST_PATHS}"
(
  cd "${TMP_CONTRACTS}/generated"
  find . -type f | sed 's|^\./||' | LC_ALL=C sort
) >"${SECOND_PATHS}"

if ! cmp -s "${FIRST_PATHS}" "${SECOND_PATHS}"; then
  diff -u "${FIRST_PATHS}" "${SECOND_PATHS}" >&2 || true
  die "generated relative-path lists differ between first and second generation"
fi
status "path comparison: PASS"

status "byte-hash comparison"
FIRST_HASHES="$(mktemp)"
SECOND_HASHES="$(mktemp)"
hash_tree "${GENERATED}" >"${FIRST_HASHES}"
hash_tree "${TMP_CONTRACTS}/generated" >"${SECOND_HASHES}"

if ! cmp -s "${FIRST_HASHES}" "${SECOND_HASHES}"; then
  diff -u "${FIRST_HASHES}" "${SECOND_HASHES}" >&2 || true
  die "generated byte hashes differ between first and second generation"
fi
status "byte-hash comparison: PASS"

status "PASS"
