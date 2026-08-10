#!/usr/bin/env bash
# Standalone Compose authority wrapper for systemd units (TA013.3).
# Sources only env defaults — no heavy lib.sh imports.

set -euo pipefail

LEWO_BASE="${LEWO_BASE:-/var/lib/lewo-agent-orchestration}"
LEWO_TEMPORAL_RUNTIME_IMAGES_ENV="${LEWO_TEMPORAL_RUNTIME_IMAGES_ENV:-${LEWO_BASE}/temporal/runtime-images.env}"
LEWO_TEMPORAL_COMPOSE="${LEWO_TEMPORAL_COMPOSE:-${LEWO_BASE}/temporal/docker-compose.yml}"
LEWO_TEMPORAL_COMPOSE_PROJECT="${LEWO_TEMPORAL_COMPOSE_PROJECT:-lewo-agent-orchestration-prod}"

if [[ ! -f "$LEWO_TEMPORAL_RUNTIME_IMAGES_ENV" ]]; then
  echo "runtime-images.env missing: $LEWO_TEMPORAL_RUNTIME_IMAGES_ENV" >&2
  exit 1
fi
if [[ ! -f "$LEWO_TEMPORAL_COMPOSE" ]]; then
  echo "compose file missing: $LEWO_TEMPORAL_COMPOSE" >&2
  exit 1
fi

exec docker compose \
  --env-file "$LEWO_TEMPORAL_RUNTIME_IMAGES_ENV" \
  -f "$LEWO_TEMPORAL_COMPOSE" \
  -p "$LEWO_TEMPORAL_COMPOSE_PROJECT" \
  "$@"
