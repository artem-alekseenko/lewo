#!/usr/bin/env bash
# Record the immutable application image digest (T297, ADR-0006).
#
# Inspects the local image produced by `docker compose build app` and writes a
# single `sha256:<64 lowercase hex>` line to artifacts/security/image-digest.txt.
# The digest is the image Id (content-addressable); it is never invented, padded,
# or taken from an untrusted file. Secrets are never printed.

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"
IMAGE="${LEWO_APP_IMAGE:-lewo-language-profile-onboarding:local}"
OUTPUT="${REPO_ROOT}/artifacts/security/image-digest.txt"
NONROOT_USER="65532:65532"

fail() {
  printf 'record-image-digest FAIL: %s\n' "$1" >&2
  exit 1
}

pass() {
  printf 'record-image-digest OK: %s\n' "$1"
}

command -v docker >/dev/null 2>&1 || fail "docker is required"

id=""
user=""
if ! id="$(docker image inspect --format '{{.Id}}' "${IMAGE}" 2>/dev/null)"; then
  fail "application image '${IMAGE}' is missing; run docker compose build app"
fi
if ! user="$(docker image inspect --format '{{.Config.User}}' "${IMAGE}" 2>/dev/null)"; then
  fail "application image '${IMAGE}' is missing; run docker compose build app"
fi

id="$(printf '%s' "${id}" | tr -d '[:space:]' | tr 'A-F' 'a-f')"
case "${id}" in
  sha256:*)
    hex="${id#sha256:}"
    if [[ "${#hex}" -ne 64 || "${hex}" == *[!0-9a-f]* ]]; then
      fail "image id is not an immutable sha256 digest"
    fi
    ;;
  *)
    fail "image id is not an immutable sha256 digest"
    ;;
esac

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
mkdir -p "$(dirname "${OUTPUT}")"
tmp="$(mktemp "${OUTPUT}.tmp.XXXXXX")"
printf '%s\n' "${id}" > "${tmp}"
chmod 644 "${tmp}"
mv -f "${tmp}" "${OUTPUT}"

pass "recorded immutable digest for non-root image ${IMAGE}"
