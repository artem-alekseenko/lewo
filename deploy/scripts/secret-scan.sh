#!/usr/bin/env bash
# Repository and image secret scanning (T302, ADR-0006, FR-SEC-005).
#
# Scans the repository working tree and the local application image for
# secrets using Trivy (`--scanners secret` only). Fails closed on any
# finding that is not a reviewed exception in deploy/SECURITY_SCAN_POLICY.md.
# Match text, private keys, tokens, and image Config.Env are never printed.
#
# Prefers `trivy` on PATH; otherwise runs the digest-pinned trivy image via
# docker. The application image is saved to a tar and scanned without a
# container-runtime socket mount. Local Trivy runs through a sanitized
# environment (PATH plus dedicated HOME/TMPDIR/cache only). The scanner
# container does not receive host secret environment.

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"
SOURCE_ROOT="${LEWO_SCAN_SOURCE_ROOT:-${REPO_ROOT}}"
IMAGE="${LEWO_APP_IMAGE:-lewo-language-profile-onboarding:local}"
POLICY="${REPO_ROOT}/deploy/SECURITY_SCAN_POLICY.md"
PY="${SCRIPT_DIR}/secret_scan.py"
OUTPUT_DIR="${REPO_ROOT}/artifacts/security/secret-scan"
# Multi-arch index digest for aquasec/trivy:0.76.2 (ADR-0006 pin).
DEFAULT_TRIVY_IMAGE="aquasec/trivy:0.76.2@sha256:8f6bb947dbc528902e11f2f5be52f7b519f6a39d5d148f41166f2040499768fb"
TRIVY_IMAGE="${LEWO_TRIVY_IMAGE:-${DEFAULT_TRIVY_IMAGE}}"

REPO_JSON_NAME="repository.json"
IMAGE_JSON_NAME="image.json"

fail() {
  printf 'secret-scan FAIL: %s\n' "$1" >&2
  exit 1
}

pass() {
  printf 'secret-scan OK: %s\n' "$1"
}

require_digest_pinned_image() {
  local ref="$1"
  local digest="${ref##*@}"
  case "${ref}" in
    *@sha256:*)
      local hex="${digest#sha256:}"
      if [[ "${#hex}" -ne 64 || "${hex}" == *[!0-9a-f]* ]]; then
        fail "trivy image must be digest-pinned (name@sha256:<64 lowercase hex>)"
      fi
      ;;
    *)
      fail "trivy image must be digest-pinned (name@sha256:<64 lowercase hex>)"
      ;;
  esac
}

append_skip_args() {
  local scan_root="$1"
  local rel
  local listing
  listing="$(python3 "${PY}" skip-paths --policy "${POLICY}")" \
    || fail "unable to read skip paths from policy"
  skip_args=()
  while IFS= read -r rel; do
    [[ -n "${rel}" ]] || continue
    skip_args+=(--skip-dirs "${scan_root%/}/${rel}")
  done <<<"${listing}"
  [[ "${#skip_args[@]}" -gt 0 ]] || fail "policy skip_paths is empty"
}

run_local_trivy() {
  # Host secret environment MUST NOT reach the scanner (FR-SEC-005, ADR-0006).
  if [[ -z "${trivy_home:-}" || -z "${trivy_tmp:-}" || -z "${trivy_cache:-}" ]]; then
    fail "local trivy cache paths were not initialized"
  fi
  env -i \
    PATH="${PATH}" \
    HOME="${trivy_home}" \
    TMPDIR="${trivy_tmp}" \
    TRIVY_CACHE_DIR="${trivy_cache}" \
    trivy "$@"
}

trivy_local() {
  local mode="$1"
  local source="$2"
  local dest="$3"
  shift 3
  if [[ "${mode}" == "filesystem" ]]; then
    run_local_trivy filesystem \
      --scanners secret \
      --offline-scan \
      --skip-db-update \
      --skip-version-check \
      --timeout 15m0s \
      --format json \
      --output "${dest}" \
      "$@" \
      "${source}"
  else
    run_local_trivy image \
      --scanners secret \
      --offline-scan \
      --skip-db-update \
      --skip-version-check \
      --timeout 15m0s \
      --format json \
      --output "${dest}" \
      --input "${source}"
  fi
}

trivy_docker() {
  local in_dir="$1"
  local out_dir="$2"
  local dest_name="$3"
  shift 3
  # Run as the invoking user so output is not root-owned. HOME/TMPDIR on a
  # tmpfs is scanner cache only — not host secret material (FR-SEC-005).
  docker run --rm \
    --user "$(id -u):$(id -g)" \
    --tmpfs /tmp:rw,mode=1777 \
    -e HOME=/tmp \
    -e TMPDIR=/tmp \
    -e TRIVY_CACHE_DIR=/tmp \
    -v "${in_dir}:/in:ro" \
    -v "${out_dir}:/out" \
    "${TRIVY_IMAGE}" \
    "$@" \
    --scanners secret \
    --offline-scan \
    --skip-db-update \
    --skip-version-check \
    --timeout 15m0s \
    --format json \
    --output "/out/${dest_name}"
}

# Remove prior reports before attempting a new check.
if [[ -d "${OUTPUT_DIR}" ]]; then
  rm -f -- "${OUTPUT_DIR}/${REPO_JSON_NAME}" "${OUTPUT_DIR}/${IMAGE_JSON_NAME}"
fi

command -v docker >/dev/null 2>&1 || fail "docker is required"
command -v python3 >/dev/null 2>&1 || fail "python3 is required to evaluate scan JSON"
[[ -f "${PY}" ]] || fail "missing ${PY}"
[[ -f "${POLICY}" ]] || fail "missing documented policy ${POLICY}"

if ! IMAGE_ID="$(docker image inspect --format '{{.Id}}' "${IMAGE}" 2>/dev/null)"; then
  fail "application image '${IMAGE}' is missing; run docker compose build app"
fi
if [[ ! "${IMAGE_ID}" =~ ^sha256:[0-9a-f]{64}$ ]]; then
  fail "image id is not an immutable sha256 digest"
fi
if [[ "${IMAGE}" =~ ^sha256:[0-9a-f]{64}$ && "${IMAGE_ID}" != "${IMAGE}" ]]; then
  fail "resolved image id differs from the requested immutable id"
fi

use_local_trivy=0
if command -v trivy >/dev/null 2>&1; then
  use_local_trivy=1
else
  require_digest_pinned_image "${TRIVY_IMAGE}"
fi

umask 022
work="$(mktemp -d "${TMPDIR:-/tmp}/lewo-secret-scan.XXXXXX")"
cleanup() {
  rm -rf "${work}"
}
trap cleanup EXIT

in_dir="${work}/in"
out_dir="${work}/out"
trivy_home="${work}/trivy-home"
trivy_tmp="${work}/trivy-tmp"
trivy_cache="${work}/trivy-cache"
mkdir -p "${in_dir}" "${out_dir}" "${trivy_home}" "${trivy_tmp}" "${trivy_cache}"

if ! docker save -o "${in_dir}/image.tar" "${IMAGE_ID}"; then
  fail "unable to save application image '${IMAGE}' for secret scanning"
fi
python3 "${SCRIPT_DIR}/verify-image-archive.py" "${in_dir}/image.tar" "${IMAGE_ID}" \
  || fail "unable to verify saved image identity"

if [[ "${use_local_trivy}" -eq 1 ]]; then
  append_skip_args "${SOURCE_ROOT}"
  if ! trivy_local filesystem "${SOURCE_ROOT}" "${out_dir}/${REPO_JSON_NAME}" "${skip_args[@]+"${skip_args[@]}"}"; then
    fail "repository secret scan failed"
  fi
  if ! trivy_local image "${in_dir}/image.tar" "${out_dir}/${IMAGE_JSON_NAME}"; then
    fail "image secret scan failed"
  fi
else
  append_skip_args "/in/repo"
  # Bind the repository as a separate read-only mount so skip paths stay
  # under /in/repo and the saved image tar is not part of the tree scan.
  docker run --rm \
    --user "$(id -u):$(id -g)" \
    --tmpfs /tmp:rw,mode=1777 \
    -e HOME=/tmp \
    -e TMPDIR=/tmp \
    -e TRIVY_CACHE_DIR=/tmp \
    -v "${SOURCE_ROOT}:/in/repo:ro" \
    -v "${out_dir}:/out" \
    "${TRIVY_IMAGE}" \
    filesystem \
    --scanners secret \
    --offline-scan \
    --skip-db-update \
    --skip-version-check \
    --timeout 15m0s \
    --format json \
    --output "/out/${REPO_JSON_NAME}" \
    "${skip_args[@]+"${skip_args[@]}"}" \
    /in/repo \
    || fail "repository secret scan failed"
  if ! trivy_docker "${in_dir}" "${out_dir}" "${IMAGE_JSON_NAME}" \
      image --input /in/image.tar; then
    fail "image secret scan failed"
  fi
fi

[[ -f "${out_dir}/${REPO_JSON_NAME}" ]] || fail "repository scan JSON was not produced"
[[ -f "${out_dir}/${IMAGE_JSON_NAME}" ]] || fail "image scan JSON was not produced"

mkdir -p "${OUTPUT_DIR}"
tmp_dest="$(mktemp -d "${OUTPUT_DIR}.tmp.XXXXXX")"
eval_ec=0
python3 "${PY}" evaluate \
  --policy "${POLICY}" \
  --source-root "${SOURCE_ROOT}" \
  --repo-json "${out_dir}/${REPO_JSON_NAME}" \
  --image-json "${out_dir}/${IMAGE_JSON_NAME}" \
  --redacted-repo "${tmp_dest}/${REPO_JSON_NAME}" \
  --redacted-image "${tmp_dest}/${IMAGE_JSON_NAME}" \
  || eval_ec=$?

if [[ ! -f "${tmp_dest}/${REPO_JSON_NAME}" || ! -f "${tmp_dest}/${IMAGE_JSON_NAME}" ]]; then
  rm -rf "${tmp_dest}"
  fail "redacted secret-scan evidence was not produced"
fi

chmod 644 "${tmp_dest}/${REPO_JSON_NAME}" "${tmp_dest}/${IMAGE_JSON_NAME}"
mv -f "${tmp_dest}/${REPO_JSON_NAME}" "${OUTPUT_DIR}/${REPO_JSON_NAME}"
mv -f "${tmp_dest}/${IMAGE_JSON_NAME}" "${OUTPUT_DIR}/${IMAGE_JSON_NAME}"
rm -rf "${tmp_dest}"

if [[ "${eval_ec}" -ne 0 ]]; then
  exit "${eval_ec}"
fi

pass "repository and image secret scans produced no non-allowlisted findings"
