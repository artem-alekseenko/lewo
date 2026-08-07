#!/usr/bin/env bash
# Privileged disposable container gate for DAC/TLS proofs when host sudo is unavailable.
# Does not touch the real VPS. Exit 77 = UNEXECUTED. Exit 0 = PASS.
set -euo pipefail

if ! command -v docker >/dev/null || ! docker info >/dev/null 2>&1; then
  echo "TA013.2 container DAC/TLS proof UNEXECUTED: docker unavailable"
  exit 77
fi

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
IMAGE="debian:bookworm-slim"

docker run --rm --privileged \
  -v "$ROOT/test/ta013-2-tls-proof.sh:/proofs/tls.sh:ro" \
  -v "$ROOT/test/ta013-2-dac-proof.sh:/proofs/dac.sh:ro" \
  "$IMAGE" bash -ec '
    set -euo pipefail
    export DEBIAN_FRONTEND=noninteractive
    export TMPDIR=/var/tmp
    apt-get update -qq
    apt-get install -y -qq acl passwd adduser python3 git ca-certificates >/dev/null
    cp /proofs/tls.sh /tmp/tls.sh
    cp /proofs/dac.sh /tmp/dac.sh
    chmod +x /tmp/tls.sh /tmp/dac.sh
    /tmp/tls.sh
    /tmp/dac.sh
  '

echo "TA013.2 container DAC/TLS proof PASS"
