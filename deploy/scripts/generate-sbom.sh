#!/usr/bin/env bash
# Generate application image and dependency SBOMs (T299, ADR-0006, FR-SEC-005).
#
# Writes CycloneDX JSON under artifacts/security/sbom/:
#   application-image.cdx.json  — packages in the local application image
#   backend-cargo.cdx.json      — backend/Cargo.lock
#   web-npm.cdx.json            — web/package-lock.json
#
# Prefers `syft` on PATH; otherwise runs the digest-pinned syft image via docker.
# Scan inputs are the image and the two application lockfiles only — never the
# rest of the repository, env files, or key material. Secrets, tokens, and
# image config env are never printed. SBOMs are never invented.

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"
SOURCE_ROOT="${LEWO_SCAN_SOURCE_ROOT:-${REPO_ROOT}}"
IMAGE="${LEWO_APP_IMAGE:-lewo-language-profile-onboarding:local}"
OUTPUT_DIR="${REPO_ROOT}/artifacts/security/sbom"
CARGO_LOCK="${SOURCE_ROOT}/backend/Cargo.lock"
NPM_LOCK="${SOURCE_ROOT}/web/package-lock.json"
# Multi-arch index digest for anchore/syft:v1.57.2 (ADR-0006 pin).
DEFAULT_SYFT_IMAGE="anchore/syft:v1.57.2@sha256:e97e20b6e6d1699c60296b66ab337941724f9bd06ac279d893eda89601fc4b2a"
SYFT_IMAGE="${LEWO_SYFT_IMAGE:-${DEFAULT_SYFT_IMAGE}}"

APP_SBOM_NAME="application-image.cdx.json"
CARGO_SBOM_NAME="backend-cargo.cdx.json"
NPM_SBOM_NAME="web-npm.cdx.json"

fail() {
  printf 'generate-sbom FAIL: %s\n' "$1" >&2
  exit 1
}

pass() {
  printf 'generate-sbom OK: %s\n' "$1"
}

require_digest_pinned_image() {
  local ref="$1"
  local digest="${ref##*@}"
  case "${ref}" in
    *@sha256:*)
      local hex="${digest#sha256:}"
      if [[ "${#hex}" -ne 64 || "${hex}" == *[!0-9a-f]* ]]; then
        fail "syft image must be digest-pinned (name@sha256:<64 lowercase hex>)"
      fi
      ;;
    *)
      fail "syft image must be digest-pinned (name@sha256:<64 lowercase hex>)"
      ;;
  esac
}

validate_cdx() {
  local path="$1"
  local label="$2"
  python3 - "$path" "$label" <<'PY'
import json
import sys

path, label = sys.argv[1], sys.argv[2]
try:
    with open(path, encoding="utf-8") as handle:
        data = json.load(handle)
except (OSError, json.JSONDecodeError, UnicodeError):
    raise SystemExit(f"invalid JSON: {label}")
if data.get("bomFormat") != "CycloneDX":
    raise SystemExit(f"not CycloneDX: {label}")
components = data.get("components")
if not isinstance(components, list) or len(components) < 1:
    raise SystemExit(f"no components: {label}")
PY
}

syft_local() {
  local source="$1"
  local dest="$2"
  syft -q "${source}" -o "cyclonedx-json=${dest}"
}

syft_docker() {
  local in_dir="$1"
  local out_dir="$2"
  local source="$3"
  local dest_name="$4"
  # Run as the invoking user so output is not root-owned. HOME/TMPDIR on a
  # tmpfs is scanner cache only — not host secret material (FR-SEC-005).
  docker run --rm \
    --user "$(id -u):$(id -g)" \
    --tmpfs /tmp:rw,mode=1777 \
    -e HOME=/tmp \
    -e TMPDIR=/tmp \
    -v "${in_dir}:/in:ro" \
    -v "${out_dir}:/out" \
    "${SYFT_IMAGE}" \
    -q "${source}" -o "cyclonedx-json=/out/${dest_name}"
}

# Remove prior reports before attempting a new check.
if [[ -d "${OUTPUT_DIR}" ]]; then
  rm -f -- "${OUTPUT_DIR}/${APP_SBOM_NAME}" "${OUTPUT_DIR}/${CARGO_SBOM_NAME}" "${OUTPUT_DIR}/${NPM_SBOM_NAME}"
fi

command -v docker >/dev/null 2>&1 || fail "docker is required"
command -v python3 >/dev/null 2>&1 || fail "python3 is required to validate SBOM JSON"

[[ -f "${CARGO_LOCK}" ]] || fail "missing ${CARGO_LOCK}"
[[ -f "${NPM_LOCK}" ]] || fail "missing ${NPM_LOCK}"

if ! IMAGE_ID="$(docker image inspect --format '{{.Id}}' "${IMAGE}" 2>/dev/null)"; then
  fail "application image '${IMAGE}' is missing; run docker compose build app"
fi
if [[ ! "${IMAGE_ID}" =~ ^sha256:[0-9a-f]{64}$ ]]; then
  fail "image id is not an immutable sha256 digest"
fi
if [[ "${IMAGE}" =~ ^sha256:[0-9a-f]{64}$ && "${IMAGE_ID}" != "${IMAGE}" ]]; then
  fail "resolved image id differs from the requested immutable id"
fi

use_local_syft=0
if command -v syft >/dev/null 2>&1; then
  use_local_syft=1
else
  require_digest_pinned_image "${SYFT_IMAGE}"
fi

umask 022
work="$(mktemp -d "${TMPDIR:-/tmp}/lewo-generate-sbom.XXXXXX")"
cleanup() {
  rm -rf "${work}"
}
trap cleanup EXIT

in_dir="${work}/in"
out_dir="${work}/out"
mkdir -p "${in_dir}" "${out_dir}"

if ! docker save -o "${in_dir}/image.tar" "${IMAGE_ID}"; then
  fail "unable to save application image '${IMAGE}' for SBOM scanning"
fi
python3 "${SCRIPT_DIR}/verify-image-archive.py" "${in_dir}/image.tar" "${IMAGE_ID}" \
  || fail "unable to verify saved image identity"

if [[ "${use_local_syft}" -eq 1 ]]; then
  syft_local "docker-archive:${in_dir}/image.tar" "${out_dir}/${APP_SBOM_NAME}"
  syft_local "${CARGO_LOCK}" "${out_dir}/${CARGO_SBOM_NAME}"
  syft_local "${NPM_LOCK}" "${out_dir}/${NPM_SBOM_NAME}"
else
  cp "${CARGO_LOCK}" "${in_dir}/Cargo.lock"
  cp "${NPM_LOCK}" "${in_dir}/package-lock.json"
  syft_docker "${in_dir}" "${out_dir}" "docker-archive:/in/image.tar" "${APP_SBOM_NAME}"
  syft_docker "${in_dir}" "${out_dir}" "/in/Cargo.lock" "${CARGO_SBOM_NAME}"
  syft_docker "${in_dir}" "${out_dir}" "/in/package-lock.json" "${NPM_SBOM_NAME}"
fi

validate_cdx "${out_dir}/${APP_SBOM_NAME}" "${APP_SBOM_NAME}" \
  || fail "application image SBOM is not a usable CycloneDX document"
validate_cdx "${out_dir}/${CARGO_SBOM_NAME}" "${CARGO_SBOM_NAME}" \
  || fail "backend Cargo.lock SBOM is not a usable CycloneDX document"
validate_cdx "${out_dir}/${NPM_SBOM_NAME}" "${NPM_SBOM_NAME}" \
  || fail "web package-lock.json SBOM is not a usable CycloneDX document"

mkdir -p "${OUTPUT_DIR}"
tmp_dest="$(mktemp -d "${OUTPUT_DIR}.tmp.XXXXXX")"
# Copy through install(1) so the published files are owned by the invoking
# user even if a scanner container wrote root-owned intermediates.
install -m 644 "${out_dir}/${APP_SBOM_NAME}" "${tmp_dest}/${APP_SBOM_NAME}"
install -m 644 "${out_dir}/${CARGO_SBOM_NAME}" "${tmp_dest}/${CARGO_SBOM_NAME}"
install -m 644 "${out_dir}/${NPM_SBOM_NAME}" "${tmp_dest}/${NPM_SBOM_NAME}"
mv -f "${tmp_dest}/${APP_SBOM_NAME}" "${OUTPUT_DIR}/${APP_SBOM_NAME}"
mv -f "${tmp_dest}/${CARGO_SBOM_NAME}" "${OUTPUT_DIR}/${CARGO_SBOM_NAME}"
mv -f "${tmp_dest}/${NPM_SBOM_NAME}" "${OUTPUT_DIR}/${NPM_SBOM_NAME}"
rmdir "${tmp_dest}"

pass "wrote image and dependency SBOMs under artifacts/security/sbom/"
