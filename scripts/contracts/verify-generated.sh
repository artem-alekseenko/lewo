#!/usr/bin/env bash
# Reproducible generated-contract verification gate.
# Canonical TypeSpec projects, in order:
#   1. specs/001-language-profile-onboarding/contracts
#      (language-profile; OpenAPI lewo-onboarding.v1.openapi.yaml)
#   2. specs/004-registration-account-policy/contracts
#      (account-policy; OpenAPI account-policy.v1.openapi.yaml; Node.js from .nvmrc)
#   3. specs/018-vocabulary-core/contracts
#      (vocabulary; OpenAPI vocabulary.v1.openapi.yaml; Node.js from .nvmrc)
# Account-policy and vocabulary verification use the exact Node.js version in the root
# .nvmrc (FR-014). Ambient node is used when it is already that version
# (CI setup-node). Otherwise the script selects an installed copy under
# nvm's versions/node layout and fails closed if it is absent.
# Drift is measured against the generated/ tree under review (the working tree
# before regeneration), not against Git HEAD. On a clean checkout (CI) the two
# are identical; before a commit this lets new or changed generated output be
# verified. Any drift, hand edit or unexpected file still fails the gate.
# generated/ may contain only regular files and directories with newline-free
# names; a symbolic link, any other special entry or a newline-bearing name
# fails the gate instead of escaping the comparison.
# Do not reimplement this procedure in workflow YAML.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"
ACCOUNT_POLICY_NODE_VERSION="v$(tr -d '[:space:]' < "${REPO_ROOT}/.nvmrc")"

CONTRACTS=""
GENERATED=""
ENFORCE_NODE_ENGINE=0
PINNED_NPM=""
TMP_CONTRACTS=""
BASELINE_HASHES=""
FIRST_PATHS=""
SECOND_PATHS=""
FIRST_HASHES=""
SECOND_HASHES=""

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

reject_special_entries() {
  # Fail unless $2 is a real directory holding only regular files and
  # directories whose names contain no newline. hash_tree compares regular
  # files only and is line-based, so anything else (symbolic links, FIFOs,
  # sockets, devices, newline-bearing names) must be rejected explicitly.
  # Every reported entry keeps its "./" prefix, so even a name made only of
  # newlines yields nonempty output after command substitution.
  local label="$1" root="$2" offending
  [[ ! -L "${root}" ]] || die "${label}: ${root} is a symbolic link"
  [[ -d "${root}" ]] || die "${label}: ${root} is not a directory"
  offending="$(cd "${root}" && find . \( ! -type f ! -type d \) -print -o -name $'*\n*' -print)"
  if [[ -n "${offending}" ]]; then
    printf '%s\n' "${offending}" >&2
    die "${label}: ${root} contains entries that are not regular files or directories, or whose names contain a newline"
  fi
}

hash_tree() {
  # Emit sorted "relpath<TAB>sha256" lines for every file under $1.
  # Callers run reject_special_entries first.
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

cleanup() {
  if [[ -n "${TMP_CONTRACTS}" && -d "${TMP_CONTRACTS}" ]]; then
    rm -rf "${TMP_CONTRACTS}"
  fi
  local path
  for path in "${BASELINE_HASHES:-}" "${FIRST_PATHS:-}" "${SECOND_PATHS:-}" "${FIRST_HASHES:-}" "${SECOND_HASHES:-}"; do
    if [[ -n "${path}" ]]; then
      rm -f -- "${path}"
    fi
  done
}
trap cleanup EXIT

# Directory that contains node and npm for ACCOUNT_POLICY_NODE_VERSION.
# Prints the directory and returns 0, or returns 1 when the pin is absent.
resolve_pinned_node_bin() {
  local version="" candidate="" current_bin="" versions_root=""
  local -a candidates=()

  if command -v node >/dev/null 2>&1; then
    version="$(node -v 2>/dev/null || true)"
    if [[ "${version}" == "${ACCOUNT_POLICY_NODE_VERSION}" ]]; then
      dirname -- "$(command -v node)"
      return 0
    fi
    current_bin="$(dirname -- "$(command -v node)")"
    if [[ "${current_bin}" == */versions/node/v*/bin ]]; then
      versions_root="${current_bin%/v*/bin}"
      candidates+=("${versions_root}/${ACCOUNT_POLICY_NODE_VERSION}/bin")
    fi
  fi
  if [[ -n "${NVM_DIR:-}" ]]; then
    candidates+=("${NVM_DIR}/versions/node/${ACCOUNT_POLICY_NODE_VERSION}/bin")
  fi
  if [[ -n "${HOME:-}" ]]; then
    candidates+=("${HOME}/.nvm/versions/node/${ACCOUNT_POLICY_NODE_VERSION}/bin")
  fi

  if [[ ${#candidates[@]} -eq 0 ]]; then
    return 1
  fi
  for candidate in "${candidates[@]}"; do
    if [[ -x "${candidate}/node" && -x "${candidate}/npm" ]]; then
      version="$("${candidate}/node" -v 2>/dev/null || true)"
      if [[ "${version}" == "${ACCOUNT_POLICY_NODE_VERSION}" ]]; then
        printf '%s\n' "${candidate}"
        return 0
      fi
    fi
  done
  return 1
}

npm_ci() {
  if [[ "${ENFORCE_NODE_ENGINE}" == "1" ]]; then
    [[ -n "${PINNED_NPM}" ]] || die "pinned npm for ${ACCOUNT_POLICY_NODE_VERSION} is unset"
    npm_config_engine_strict=true "${PINNED_NPM}" ci
  else
    npm ci
  fi
}

npm_check() {
  if [[ "${ENFORCE_NODE_ENGINE}" == "1" ]]; then
    [[ -n "${PINNED_NPM}" ]] || die "pinned npm for ${ACCOUNT_POLICY_NODE_VERSION} is unset"
    npm_config_engine_strict=true "${PINNED_NPM}" run check
  else
    npm run check
  fi
}

npm_generate() {
  if [[ "${ENFORCE_NODE_ENGINE}" == "1" ]]; then
    [[ -n "${PINNED_NPM}" ]] || die "pinned npm for ${ACCOUNT_POLICY_NODE_VERSION} is unset"
    npm_config_engine_strict=true "${PINNED_NPM}" run generate
  else
    npm run generate
  fi
}

verify_project() {
  local label="$1"
  local contracts_rel="$2"
  local openapi_rel="$3"
  ENFORCE_NODE_ENGINE="$4"

  CONTRACTS="${REPO_ROOT}/${contracts_rel}"
  GENERATED="${CONTRACTS}/generated"
  TMP_CONTRACTS=""
  BASELINE_HASHES=""
  FIRST_PATHS=""
  SECOND_PATHS=""
  FIRST_HASHES=""
  SECOND_HASHES=""

  [[ -d "${CONTRACTS}" ]] || die "${label}: contracts project missing at ${CONTRACTS}"
  require_file "${CONTRACTS}/package.json"
  require_file "${CONTRACTS}/package-lock.json"
  require_file "${CONTRACTS}/main.tsp"
  require_file "${CONTRACTS}/tspconfig.yaml"

  if [[ "${ENFORCE_NODE_ENGINE}" == "1" ]]; then
    local node_bin node_version
    node_bin="$(resolve_pinned_node_bin)" \
      || die "${label}: Node.js ${ACCOUNT_POLICY_NODE_VERSION} is required and was not found on PATH or under nvm versions/node"
    export PATH="${node_bin}:${PATH}"
    hash -r
    PINNED_NPM="${node_bin}/npm"
    node_version="$("${node_bin}/node" -v)"
    [[ "${node_version}" == "${ACCOUNT_POLICY_NODE_VERSION}" ]] \
      || die "${label}: Node.js ${node_version} does not match pinned ${ACCOUNT_POLICY_NODE_VERSION}"
    status "${label}: Node.js ${node_version}"
  else
    PINNED_NPM=""
  fi

  status "${label}: lockfile installation (canonical project)"
  (
    cd "${CONTRACTS}"
    npm_ci
  )

  status "${label}: compiler check (warnings as errors via tspconfig warn-as-error)"
  (
    cd "${CONTRACTS}"
    npm_check
  )

  status "${label}: baseline snapshot of the generated/ tree under review"
  [[ -e "${GENERATED}" || -L "${GENERATED}" ]] \
    || die "${label}: missing generated/ tree; generate it and include it in the change"
  reject_special_entries "${label}" "${GENERATED}"
  BASELINE_HASHES="$(mktemp)"
  hash_tree "${GENERATED}" >"${BASELINE_HASHES}"

  status "${label}: first generation: remove generated/ and npm run generate"
  rm -rf "${GENERATED}"
  (
    cd "${CONTRACTS}"
    npm_generate
  )

  [[ -d "${GENERATED}/openapi" ]] || die "${label}: missing generated/openapi after first generation"
  [[ -d "${GENERATED}/json-schema" ]] || die "${label}: missing generated/json-schema after first generation"
  [[ -f "${GENERATED}/${openapi_rel}" ]] \
    || die "${label}: missing OpenAPI output ${openapi_rel}"

  status "${label}: baseline comparison (regenerated vs generated/ under review)"
  reject_special_entries "${label}" "${GENERATED}"
  FIRST_HASHES="$(mktemp)"
  hash_tree "${GENERATED}" >"${FIRST_HASHES}"
  if ! cmp -s "${BASELINE_HASHES}" "${FIRST_HASHES}"; then
    diff -u "${BASELINE_HASHES}" "${FIRST_HASHES}" >&2 || true
    die "${label}: regeneration does not reproduce contracts/generated/ (drift, hand edit or unexpected file)"
  fi
  status "${label}: baseline comparison: PASS"

  status "${label}: second clean generation (temporary project copy)"
  TMP_CONTRACTS="$(mktemp -d "${TMPDIR:-/tmp}/lewo-contracts-XXXXXX")"
  if [[ "${LEWO_VERIFY_GENERATED_FORCE_CP_FALLBACK:-}" == "1" ]] || ! command -v rsync >/dev/null 2>&1; then
    cp -a "${CONTRACTS}/." "${TMP_CONTRACTS}/"
    rm -rf "${TMP_CONTRACTS}/node_modules" "${TMP_CONTRACTS}/generated"
    find "${TMP_CONTRACTS}" \( -name '.DS_Store' -o -name '*.swp' -o -name '*~' -o -name '.*.tmp' \) -delete
  else
    rsync -a \
      --exclude node_modules \
      --exclude generated \
      --exclude '.DS_Store' \
      --exclude '*.swp' \
      --exclude '*~' \
      --exclude '.*.tmp' \
      "${CONTRACTS}/" "${TMP_CONTRACTS}/"
  fi

  status "${label}: lockfile installation (temporary copy)"
  (
    cd "${TMP_CONTRACTS}"
    npm_ci
  )

  status "${label}: compiler check (temporary copy)"
  (
    cd "${TMP_CONTRACTS}"
    npm_check
  )

  status "${label}: generate (temporary copy)"
  (
    cd "${TMP_CONTRACTS}"
    npm_generate
  )

  [[ -d "${TMP_CONTRACTS}/generated/openapi" ]] \
    || die "${label}: temporary generation missing openapi/"
  [[ -d "${TMP_CONTRACTS}/generated/json-schema" ]] \
    || die "${label}: temporary generation missing json-schema/"

  status "${label}: path comparison"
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
    die "${label}: generated relative-path lists differ between first and second generation"
  fi
  status "${label}: path comparison: PASS"

  status "${label}: byte-hash comparison"
  reject_special_entries "${label}" "${TMP_CONTRACTS}/generated"
  SECOND_HASHES="$(mktemp)"
  hash_tree "${TMP_CONTRACTS}/generated" >"${SECOND_HASHES}"

  if ! cmp -s "${FIRST_HASHES}" "${SECOND_HASHES}"; then
    diff -u "${FIRST_HASHES}" "${SECOND_HASHES}" >&2 || true
    die "${label}: generated byte hashes differ between first and second generation"
  fi
  status "${label}: byte-hash comparison: PASS"

  cleanup
  TMP_CONTRACTS=""
  BASELINE_HASHES=""
  FIRST_PATHS=""
  SECOND_PATHS=""
  FIRST_HASHES=""
  SECOND_HASHES=""
  status "${label}: PASS"
}

verify_project \
  "language-profile" \
  "specs/001-language-profile-onboarding/contracts" \
  "openapi/lewo-onboarding.v1.openapi.yaml" \
  0

verify_project \
  "account-policy" \
  "specs/004-registration-account-policy/contracts" \
  "openapi/account-policy.v1.openapi.yaml" \
  1

verify_project \
  "vocabulary" \
  "specs/018-vocabulary-core/contracts" \
  "openapi/vocabulary.v1.openapi.yaml" \
  1

status "PASS"
