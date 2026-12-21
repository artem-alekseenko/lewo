#!/usr/bin/env bash
# Final-image vulnerability scanning (T304, ADR-0006, quickstart Acceptance Record).
#
# Scans the local application image for OS/library vulnerabilities using
# Trivy (`--scanners vuln` only). Records the immutable image digest and
# fails closed per severity/exception policy in deploy/SECURITY_SCAN_POLICY.md.
# Advisory bodies, tokens, and image Config.Env are never printed.
#
# Prefers `trivy` on PATH; otherwise runs the digest-pinned trivy image via
# docker. The application image is saved to a tar and scanned without a
# container-runtime socket mount. Local Trivy runs through a sanitized
# environment (PATH plus dedicated HOME/TMPDIR/cache only). The scanner
# container does not receive host secret environment.

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"
IMAGE="${LEWO_APP_IMAGE:-lewo-language-profile-onboarding:local}"
POLICY="${REPO_ROOT}/deploy/SECURITY_SCAN_POLICY.md"
PY="${SCRIPT_DIR}/image_vuln_scan.py"
OUTPUT_DIR="${REPO_ROOT}/artifacts/security/image-vuln-scan"
DIGEST_OUTPUT="${REPO_ROOT}/artifacts/security/image-digest.txt"
# Multi-arch index digest for aquasec/trivy:0.76.2 (ADR-0006 pin).
DEFAULT_TRIVY_IMAGE="aquasec/trivy:0.76.2@sha256:8f6bb947dbc528902e11f2f5be52f7b519f6a39d5d148f41166f2040499768fb"
TRIVY_IMAGE="${LEWO_TRIVY_IMAGE:-${DEFAULT_TRIVY_IMAGE}}"
NONROOT_USER="65532:65532"
IMAGE_JSON_NAME="image.json"

fail() {
  printf 'image-vuln-scan FAIL: %s\n' "$1" >&2
  exit 1
}

pass() {
  printf 'image-vuln-scan OK: %s\n' "$1"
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

record_image_digest() {
  # Discard inspect JSON: Config.Env must never be printed (FR-SEC-005).
  local id=""
  local user=""
  if ! id="$(docker image inspect --format '{{.Id}}' "${IMAGE}" 2>/dev/null)"; then
    fail "application image '${IMAGE}' is missing; run docker compose build app"
  fi
  if [[ ! "${id}" =~ ^sha256:[0-9a-f]{64}$ ]]; then
    fail "image id is not an immutable sha256 digest"
  fi
  if [[ "${IMAGE}" =~ ^sha256:[0-9a-f]{64}$ && "${id}" != "${IMAGE}" ]]; then
    fail "resolved image id differs from the requested immutable id"
  fi
  if ! user="$(docker image inspect --format '{{.Config.User}}' "${id}" 2>/dev/null)"; then
    fail "application image '${IMAGE}' is missing; run docker compose build app"
  fi

  case "${user}" in
    "${NONROOT_USER}" | "65532") ;;
    "" | "0" | "0:0" | "root" | "root:root")
      fail "application image must run as numeric non-root ${NONROOT_USER}"
      ;;
    *)
      fail "application image must run as numeric non-root ${NONROOT_USER}"
      ;;
  esac

  umask 022
  mkdir -p "$(dirname "${DIGEST_OUTPUT}")"
  local tmp
  tmp="$(mktemp "${DIGEST_OUTPUT}.tmp.XXXXXX")"
  printf '%s\n' "${id}" > "${tmp}"
  chmod 644 "${tmp}"
  mv -f "${tmp}" "${DIGEST_OUTPUT}"
  IMAGE_DIGEST="${id}"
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

# Remove prior scan evidence before attempting a new check.
if [[ -d "${OUTPUT_DIR}" ]]; then
  rm -f -- "${OUTPUT_DIR}/${IMAGE_JSON_NAME}"
fi

command -v docker >/dev/null 2>&1 || fail "docker is required"
command -v python3 >/dev/null 2>&1 || fail "python3 is required to evaluate scan JSON"
[[ -f "${PY}" ]] || fail "missing ${PY}"
[[ -f "${POLICY}" ]] || fail "missing documented policy ${POLICY}"

record_image_digest

use_local_trivy=0
if command -v trivy >/dev/null 2>&1; then
  use_local_trivy=1
else
  require_digest_pinned_image "${TRIVY_IMAGE}"
fi

umask 022
work="$(mktemp -d "${TMPDIR:-/tmp}/lewo-image-vuln-scan.XXXXXX")"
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

if ! docker save -o "${in_dir}/image.tar" "${IMAGE_DIGEST}"; then
  fail "unable to save application image '${IMAGE}' for vulnerability scanning"
fi
python3 "${SCRIPT_DIR}/verify-image-archive.py" "${in_dir}/image.tar" "${IMAGE_DIGEST}" \
  || fail "unable to verify saved image identity"

if [[ "${use_local_trivy}" -eq 1 ]]; then
  if ! run_local_trivy image \
      --scanners vuln \
      --skip-version-check \
      --timeout 15m0s \
      --format json \
      --output "${out_dir}/${IMAGE_JSON_NAME}" \
      --input "${in_dir}/image.tar"; then
    fail "image vulnerability scan failed"
  fi
else
  # Run as the invoking user so output is not root-owned. HOME/TMPDIR on a
  # tmpfs is scanner cache only — not host secret material (FR-SEC-005).
  if ! docker run --rm \
      --user "$(id -u):$(id -g)" \
      --tmpfs /tmp:rw,mode=1777 \
      -e HOME=/tmp \
      -e TMPDIR=/tmp \
      -e TRIVY_CACHE_DIR=/tmp \
      -v "${in_dir}:/in:ro" \
      -v "${out_dir}:/out" \
      "${TRIVY_IMAGE}" \
      image \
      --scanners vuln \
      --skip-version-check \
      --timeout 15m0s \
      --format json \
      --output "/out/${IMAGE_JSON_NAME}" \
      --input /in/image.tar; then
    fail "image vulnerability scan failed"
  fi
fi

[[ -f "${out_dir}/${IMAGE_JSON_NAME}" ]] || fail "image scan JSON was not produced"

mkdir -p "${OUTPUT_DIR}"
tmp_dest="$(mktemp -d "${OUTPUT_DIR}.tmp.XXXXXX")"
eval_ec=0
python3 "${PY}" evaluate \
  --policy "${POLICY}" \
  --image-json "${out_dir}/${IMAGE_JSON_NAME}" \
  --redacted-image "${tmp_dest}/${IMAGE_JSON_NAME}" \
  --image-digest "${IMAGE_DIGEST}" \
  || eval_ec=$?

if [[ ! -f "${tmp_dest}/${IMAGE_JSON_NAME}" ]]; then
  rm -rf "${tmp_dest}"
  fail "redacted image-vuln-scan evidence was not produced"
fi

chmod 644 "${tmp_dest}/${IMAGE_JSON_NAME}"
mv -f "${tmp_dest}/${IMAGE_JSON_NAME}" "${OUTPUT_DIR}/${IMAGE_JSON_NAME}"
rm -rf "${tmp_dest}"

if [[ "${eval_ec}" -ne 0 ]]; then
  exit "${eval_ec}"
fi

pass "recorded digest ${IMAGE_DIGEST} and produced no non-allowlisted fail-severity findings"
