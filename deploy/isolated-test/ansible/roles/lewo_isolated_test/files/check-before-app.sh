#!/usr/bin/env bash
# Read-only gate before the isolated app starts.
# Metadata only. This script does not chmod, chown, or print key bytes.
set -euo pipefail

root=/srv/apps/lewo-isolated-test
secrets=$root/secrets
keys=$secrets/keys
acl_dir=$'user::rwx\ngroup::---\nother::---'
acl_file=$'user::rw-\ngroup::---\nother::---'
hmac_names=(
  deleted-identity.hmac
  operation-digest.hmac
  event-digest.hmac
  timing-anchor.hmac
)
password_names=(
  LEWO_POSTGRES_PASSWORD
  LEWO_IDENTITY_ACCESS_PASSWORD
  LEWO_LANGUAGE_PROFILE_PASSWORD
  LEWO_ONBOARDING_PASSWORD
  LEWO_CATALOGUE_PUBLISH_PASSWORD
  LEWO_ACCOUNT_POLICY_PASSWORD
  LEWO_ACCOUNT_POLICY_ADMIN_PASSWORD
)

fail() {
  echo "$1" >&2
  exit 1
}

read_acl() {
  getfacl -n -c -- "$1" 2>/dev/null | sed '/^[[:space:]]*$/d'
}

options=$(docker info --format '{{json .SecurityOptions}}') || fail "docker user namespace"
[[ "$options" != *userns* ]] || fail "docker user namespace"

[[ -d "$keys" && ! -L "$keys" ]] || fail "key directory"
[[ "$(stat -c '%u:%g %a' "$keys")" == "65532:65532 700" ]] || fail "key directory"
[[ "$(read_acl "$keys")" == "$acl_dir" ]] || fail "key directory acl"

for name in "${hmac_names[@]}"; do
  path=$keys/$name
  [[ -f "$path" && ! -L "$path" ]] || fail "hmac metadata"
  [[ "$(stat -c '%u:%g %a' "$path")" == "65532:65532 600" ]] || fail "hmac metadata"
  [[ "$(read_acl "$path")" == "$acl_file" ]] || fail "hmac acl"
done

for name in "${password_names[@]}"; do
  path=$secrets/$name
  [[ -f "$path" && ! -L "$path" ]] || fail "password record"
  [[ "$(stat -c '%u' "$path")" != "65532" ]] || fail "password owned by container"
done

echo "pre-app check ok"
