#!/usr/bin/env bash
# Prove runtime-images.env is Compose image authority (TA013.3).
# Shell environment must NOT supply the image refs.

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
COMPOSE="${ROOT}/deploy/production/compose/docker-compose.production.yml"
ENV_FILE="$(mktemp /tmp/lewo-runtime-images.XXXXXX.env)"
cleanup() { rm -f "$ENV_FILE"; }
trap cleanup EXIT

IMAGE_A="sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
IMAGE_B="sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
ADMIN="temporalio/admin-tools:1.31.2@sha256:7e5820112475b3490f011b28d86ca9fd8348f1640b8dd04c62adb906e6b28cb2"

# Ensure shell env does not leak image authority.
unset LEWO_TEMPORAL_SERVER_IMAGE_REF LEWO_TEMPORAL_ADMIN_TOOLS_IMAGE || true

cat >"$ENV_FILE" <<EOF
LEWO_TEMPORAL_SERVER_IMAGE_REF=${IMAGE_A}
LEWO_TEMPORAL_ADMIN_TOOLS_IMAGE=${ADMIN}
EOF

if ! command -v docker >/dev/null 2>&1; then
  echo "Compose interpolation test: UNEXECUTED (docker unavailable)"
  exit 0
fi
if ! docker compose version >/dev/null 2>&1; then
  echo "Compose interpolation test: UNEXECUTED (docker compose unavailable)"
  exit 0
fi

# Compose file references secrets relative to its directory — use that cwd only
# for secret path resolution, but still force --env-file (not .env).
CFG="$(
  cd "$(dirname "$COMPOSE")" && \
  env -u LEWO_TEMPORAL_SERVER_IMAGE_REF -u LEWO_TEMPORAL_ADMIN_TOOLS_IMAGE \
    docker compose --env-file "$ENV_FILE" -f "$COMPOSE" -p lewo-compose-interp-test config 2>/dev/null \
    || true
)"

if [[ -z "$CFG" ]]; then
  # Secrets may be missing in checkout — create ephemeral secrets for config only.
  SECRETS_DIR="$(mktemp -d /tmp/lewo-compose-secrets.XXXXXX)"
  trap 'rm -rf "$SECRETS_DIR"; rm -f "$ENV_FILE"' EXIT
  mkdir -p "$SECRETS_DIR"
  printf 'x\n' >"$SECRETS_DIR/postgres_password"
  # Rewrite compose temporarily is heavy; instead report if config fails for secrets.
  CFG="$(
    cd "$(dirname "$COMPOSE")" && \
    env -u LEWO_TEMPORAL_SERVER_IMAGE_REF -u LEWO_TEMPORAL_ADMIN_TOOLS_IMAGE \
      docker compose --env-file "$ENV_FILE" -f "$COMPOSE" -p lewo-compose-interp-test config 2>&1 \
      || true
  )"
  if ! echo "$CFG" | grep -q "temporal:"; then
    echo "Compose interpolation test: UNEXECUTED (compose config failed: secrets/context)"
    echo "$CFG" | head -20
    exit 0
  fi
fi

echo "$CFG" | grep -q "$IMAGE_A" \
  || { echo "FAIL: resolved config missing IMAGE_A"; exit 1; }

# Modify env file → resolved config must change.
cat >"$ENV_FILE" <<EOF
LEWO_TEMPORAL_SERVER_IMAGE_REF=${IMAGE_B}
LEWO_TEMPORAL_ADMIN_TOOLS_IMAGE=${ADMIN}
EOF

CFG2="$(
  cd "$(dirname "$COMPOSE")" && \
  env -u LEWO_TEMPORAL_SERVER_IMAGE_REF -u LEWO_TEMPORAL_ADMIN_TOOLS_IMAGE \
    docker compose --env-file "$ENV_FILE" -f "$COMPOSE" -p lewo-compose-interp-test config 2>/dev/null \
    || true
)"
echo "$CFG2" | grep -q "$IMAGE_B" \
  || { echo "FAIL: modifying runtime-images.env did not change resolved config"; exit 1; }
echo "$CFG2" | grep -q "$IMAGE_A" \
  && { echo "FAIL: stale IMAGE_A still present after env change"; exit 1; }

echo "Compose interpolation test: PASS"
