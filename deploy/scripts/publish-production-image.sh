#!/usr/bin/env bash
# Publish the locally scanned production image and verify its registry reference.
set -euo pipefail

fail() {
  printf 'publish-production-image: %s\n' "$1" >&2
  exit 1
}

readonly registry_image=ghcr.io/artem-alekseenko/lewo
revision=${GITHUB_SHA:?GitHub event SHA required}
[[ "$revision" =~ ^[0-9a-f]{40}$ ]] || fail 'invalid event SHA'
tag="$registry_image:$revision"
[[ "${LEWO_APP_IMAGE:-}" == "$tag" ]] || fail 'local image tag does not match the event SHA'
scanned_id=${LEWO_SCANNED_IMAGE_ID:?Scanned image ID required}
[[ "$scanned_id" =~ ^sha256:[0-9a-f]{64}$ ]] || fail 'invalid scanned image ID'
: "${GITHUB_OUTPUT:?GitHub Actions output path required}"
: "${GITHUB_ACTOR:?GHCR username required}"
: "${GHCR_TOKEN:?GHCR token required}"

local_id=$(docker image inspect --format '{{.Id}}' "$tag")
[[ "$local_id" == "$scanned_id" ]] || fail "local image ID $local_id differs from scanned image ID $scanned_id"

umask 077
docker_config=$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/lewo-ghcr.XXXXXXXX")
trap 'rm -rf -- "$docker_config"' EXIT
cat > "$docker_config/docker-credential-lewo-ghcr" <<'HELPER'
#!/bin/sh
set -eu
[ "${1:-}" = get ] || exit 1
server=
IFS= read -r server || [ -n "$server" ]
[ "$server" = ghcr.io ] || exit 1
exec jq -nc '{ServerURL: "ghcr.io", Username: env.GITHUB_ACTOR, Secret: env.GHCR_TOKEN}'
HELPER
chmod 0700 "$docker_config/docker-credential-lewo-ghcr"
printf '%s\n' '{"credHelpers":{"ghcr.io":"lewo-ghcr"}}' > "$docker_config/config.json"
unset DOCKER_AUTH_CONFIG
export DOCKER_CONFIG="$docker_config" PATH="$docker_config:$PATH"

docker push "$tag"
digest=$(docker buildx imagetools inspect --format '{{json .Manifest}}' "$tag" |
  jq -er '.digest | select(test("^sha256:[0-9a-f]{64}$"))')
image_ref="$registry_image@$digest"
docker pull --platform linux/amd64 "$image_ref"

registry_id=$(docker image inspect --format '{{.Id}}' "$image_ref")
[[ "$registry_id" == "$scanned_id" ]] || fail "registry image ID $registry_id differs from scanned image ID $scanned_id"
registry_revision=$(docker image inspect --format '{{index .Config.Labels "org.opencontainers.image.revision"}}' "$image_ref")
[[ "$registry_revision" == "$revision" ]] || fail "registry revision $registry_revision differs from event SHA $revision"
registry_user=$(docker image inspect --format '{{.Config.User}}' "$image_ref")
[[ "$registry_user" == 65532:65532 ]] || fail "registry image user '$registry_user' differs from 65532:65532"

printf 'image_ref=%s\n' "$image_ref" >> "$GITHUB_OUTPUT"
