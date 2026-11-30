#!/bin/bash
# Installed as a root-owned SSH forced command for the provisioned test stand.
set -euo pipefail
umask 077
export PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
export DOCKER_CONFIG=/etc/lewo-test-deploy/docker

readonly helpers=/usr/local/libexec/lewo-test-deploy
readonly log_dir=/var/log/lewo-test-deploy
readonly image_name=ghcr.io/artem-alekseenko/lewo-isolated-test-stand
readonly app_container=lewo-isolated-test-stand-app-1

fail() {
  printf '%s\n' "$1" >&2
  exit 1
}

run() {
  local step=$1
  shift
  printf '%s\n' "$step" | tee -a "$log"
  "$@" >> "$log" 2>&1 || fail "$step failed. Host log: $log"
}

wait_for_health() {
  local attempt
  for attempt in {1..12}; do
    if timeout 10s "$helpers/direct-health.sh" >> "$log" 2>&1; then
      return 0
    fi
    (( attempt == 12 )) || sleep 5
  done
  return 1
}

(( EUID == 0 && $# == 0 )) || fail 'Run the installed command as root, without arguments.'
IFS= read -r -t 10 -n 113 request || fail 'Expected one line with an image digest and a revision.'
[[ "$request" =~ ^(sha256:[0-9a-f]{64})\ ([0-9a-f]{40})$ ]] || fail 'Invalid image digest or revision.'
digest=${BASH_REMATCH[1]}
revision=${BASH_REMATCH[2]}
image_ref=$image_name@$digest
export LEWO_ISOLATED_IMAGE_DIGEST=${digest#sha256:}

exec 9>"$log_dir/deploy.lock"
flock -n 9 || fail 'Another test deployment is still running.'
log=$(mktemp "$log_dir/$revision.XXXXXXXX.log")
printf 'Requested image %s for %s\n' "$image_ref" "$revision" | tee -a "$log"

run 'Pull the requested image' docker pull --platform linux/amd64 "$image_ref"
image_json=$(docker image inspect --format '{{json .}}' "$image_ref" 2>> "$log") || fail "Image inspection failed. Host log: $log"
image_id=$(jq -er --arg ref "$image_ref" --arg revision "$revision" '
  select((.RepoDigests | index($ref)) != null and
    .Config.User == "65532:65532" and
    .Config.Labels["org.opencontainers.image.revision"] == $revision and
    all(.Config.Env[]?; test("LEWO_DATABASE_|[.]hmac") | not))
  | .Id | select(test("^sha256:[0-9a-f]{64}$"))
' <<< "$image_json" 2>> "$log") || fail "Image metadata did not match the expected digest, revision or runtime configuration. Host log: $log"

previous=$(docker container inspect --format '{{.Config.Image}}' "$app_container" 2>> "$log") || previous='unavailable'
printf 'Previous image %s\n' "$previous" | tee -a "$log"

compose_step=$helpers/compose-step.sh
run 'Check isolated host configuration' "$helpers/check-before-app.sh"
run 'Start PostgreSQL and wait for readiness' "$compose_step" up -d --wait postgres
run 'Apply database migrations' "$compose_step" oneshot migrate
migration_log=$("$compose_step" logs --no-log-prefix migrate 2>> "$log") || fail "Cannot read migration logs. Host log: $log"
printf '%s\n' "$migration_log" >> "$log"
[[ "$migration_log" == *'migrate ok'* ]] || fail "Migration did not report success. Host log: $log"
run 'Configure database login roles' "$compose_step" oneshot login-roles
run 'Import the catalogue' "$compose_step" oneshot catalogue-import
run 'Start the telemetry collector' "$compose_step" up -d otel-collector
run 'Start the new application' "$compose_step" up -d --no-deps app

running=$(docker container inspect --format '{{.Config.Image}} {{.Image}} {{.State.Running}}' "$app_container" 2>> "$log") || fail "Application inspection failed. Host log: $log"
[[ "$running" == "$image_ref $image_id true" ]] || fail "The expected image is not running. Host log: $log"
if ! wait_for_health; then
  run 'Stop the unhealthy application' "$compose_step" stop app
  fail "The application failed liveness or readiness. Host log: $log"
fi
printf 'Healthy application running %s\n' "$image_ref" | tee -a "$log"
