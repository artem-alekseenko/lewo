#!/usr/bin/env bash
# Provision isolated-stand database passwords and four HMAC files.
#
# Stand-host entry point used by the isolated Ansible role. It has no
# remote target and does not need a git checkout. A checkout is any
# directory above this file that contains a .git file, directory, or
# symlink. That checkout is refused even when git is missing or cannot
# resolve the worktree. A host with no such marker still provisions the
# fixed isolated path.
#
# Invoke it with sudo from the operator account after that account has
# created /srv/apps/lewo-isolated-test/secrets mode 0700:
#
#   export LEWO_KEY_MATERIAL_DIR=/srv/apps/lewo-isolated-test/secrets/keys
#   sudo --preserve-env=LEWO_KEY_MATERIAL_DIR \
#     deploy/isolated-test/provision-secrets.sh
#
# Password env files stay in the parent secret directory, one NAME=value
# line each, operator-owned, stat mode 0600, with no named ACL. They are
# not mounted and are not owned by UID 65532. HMAC files live only in
# secrets/keys, owned by 65532:65532, stat mode 0600. The key directory is
# 65532:65532 and stat mode 0700. getfacl -n -c on those paths is the
# three-line text below, with no named user, named group, mask, or default
# entry. A rerun does not rotate password or HMAC bytes and does not
# restore a named ACL. Root performs the chown and the rerun read.
#
# Do not call setfacl. Do not chmod an HMAC file to 0640 or 0644. Do not
# chown an HMAC file to the operator. The operator UID is not required to
# be 65532. chacl -B removes a named or default ACL; it does not grant one.
#
# Rejected without writing a partial set and without rotating bytes:
# /srv/apps/lewo and any path under it, the git worktree, a realpath that
# leaves /srv/apps/lewo-isolated-test/secrets, a non-exact
# LEWO_KEY_MATERIAL_DIR, a Docker user namespace, and invalid file metadata.

set -euo pipefail
umask 077
export LC_ALL=C

SECRET_DIR=/srv/apps/lewo-isolated-test/secrets
KEY_DIR=/srv/apps/lewo-isolated-test/secrets/keys
KEY_OWNER=65532:65532
ACL_DIR=$'user::rwx\ngroup::---\nother::---'
ACL_FILE=$'user::rw-\ngroup::---\nother::---'
HMAC_NAMES=(
  deleted-identity.hmac
  operation-digest.hmac
  event-digest.hmac
  timing-anchor.hmac
)
PASSWORD_NAMES=(
  LEWO_POSTGRES_PASSWORD
  LEWO_IDENTITY_ACCESS_PASSWORD
  LEWO_LANGUAGE_PROFILE_PASSWORD
  LEWO_ONBOARDING_PASSWORD
  LEWO_CATALOGUE_PUBLISH_PASSWORD
  LEWO_ACCOUNT_POLICY_PASSWORD
  LEWO_ACCOUNT_POLICY_ADMIN_PASSWORD
)

operator_uid=
operator_gid=
worktree=
worktree_roots=()
created_hmac=()
password_missing_names=()
hmac_missing_names=()
hmac_repair_names=()
repair_key_dir=0
key_dir_exists=0
declare -A password_values=()
declare -A password_seen=()
declare -A hmac_digest_before=()
generated_password=

fail() {
  echo "secret provisioning failed: $1" >&2
  exit 1
}

on_exit() {
  local status=$?
  if [[ "$status" -ne 0 && "${#created_hmac[@]}" -gt 0 ]]; then
    rm -f -- "${created_hmac[@]}" || true
  fi
}
trap on_exit EXIT

path_is_under() {
  local path="$1" root="$2" prefix
  [[ "$path" == "$root" ]] && return 0
  prefix="${root%/}/"
  [[ "${path#"$prefix"}" != "$path" ]]
}

refuse_location() {
  local path="$1" root
  if path_is_under "$path" /srv/apps/lewo; then
    fail "production path is refused"
  fi
  # An empty root must not become prefix "/" and refuse every path.
  # A host with no checkout leaves these empty.
  if [[ -n "$worktree" ]] && path_is_under "$path" "$worktree"; then
    fail "git worktree is refused"
  fi
  if [[ "${#worktree_roots[@]}" -gt 0 ]]; then
    for root in "${worktree_roots[@]}"; do
      if [[ -n "$root" ]] && path_is_under "$path" "$root"; then
        fail "git worktree is refused"
      fi
    done
  fi
}

require_cmd() {
  command -v "$1" >/dev/null 2>&1 || fail "$2"
}

read_acl() {
  getfacl -n -c -- "$1" 2>/dev/null | sed '/^[[:space:]]*$/d'
}

hmac_size() {
  local count
  count=$(wc -c < "$1") || return 1
  count=${count//[[:space:]]/}
  [[ "$count" =~ ^[0-9]+$ ]] || return 1
  printf '%s' "$count"
}

note_password() {
  local value="$1"
  if [[ -n "${password_seen[$value]+x}" ]]; then
    fail "password reused"
  fi
  password_seen["$value"]=1
}

extract_password() {
  local name="$1" path="$2" size line prefix value
  local -a lines
  size=$(stat -c '%s' -- "$path") || return 1
  [[ "$size" -gt 0 && "$size" -le 4096 ]] || return 1
  mapfile -t lines < "$path" || return 1
  [[ "${#lines[@]}" -eq 1 ]] || return 1
  line="${lines[0]}"
  prefix="${name}="
  [[ "$line" == "$prefix"* ]] || return 1
  value="${line#"$prefix"}"
  [[ "$value" =~ ^[A-Za-z0-9._~-]+$ ]] || return 1
  printf '%s' "$value"
}

metadata_ok() {
  local path="$1" stat_mode="$2" owner="$3" expect_acl="$4" acl
  [[ "$(stat -c '%a' -- "$path")" == "$stat_mode" ]] || return 1
  [[ "$(stat -c '%u:%g' -- "$path")" == "$owner" ]] || return 1
  acl=$(read_acl "$path") || fail "getfacl is unavailable"
  [[ "$acl" == "$expect_acl" ]]
}

apply_metadata() {
  local path="$1" chmod_mode="$2" stat_mode="$3" owner="$4"
  local expect_acl="$5" label="$6"
  local before="" after="" acl=""
  if [[ -f "$path" ]]; then
    before=$(sha256sum -- "$path") || fail "hmac length"
  fi
  acl=$(read_acl "$path") || fail "getfacl is unavailable"
  if [[ "$acl" != "$expect_acl" ]]; then
    chacl -B "$path" || fail "ownership change was rejected"
  fi
  if [[ "$(stat -c '%u:%g' -- "$path")" != "$owner" ]]; then
    chown "$owner" -- "$path" || fail "ownership change was rejected"
  fi
  if [[ "$(stat -c '%a' -- "$path")" != "$stat_mode" ]]; then
    chmod "$chmod_mode" -- "$path" || fail "ownership change was rejected"
  fi
  if [[ -n "$before" ]]; then
    after=$(sha256sum -- "$path") || fail "hmac length"
    [[ "$after" == "$before" ]] || fail "hmac length"
  fi
  acl=$(read_acl "$path") || fail "getfacl is unavailable"
  [[ "$acl" == "$expect_acl" ]] || fail "$label"
  [[ "$(stat -c '%u:%g' -- "$path")" == "$owner" ]] || fail "$label"
  [[ "$(stat -c '%a' -- "$path")" == "$stat_mode" ]] || fail "$label"
}

require_identity() {
  local trace="$-"
  [[ "$trace" != *x* ]] || fail "usage"
  [[ "$(id -u)" -eq 0 ]] || fail "root is required"
  operator_uid="${SUDO_UID:-}"
  operator_gid="${SUDO_GID:-}"
  [[ "$operator_uid" =~ ^[1-9][0-9]*$ ]] || fail "calling account cannot be determined"
  [[ "$operator_gid" =~ ^[0-9]+$ ]] || fail "calling account cannot be determined"
  [[ "$operator_uid" != "65532" ]] || fail "calling account cannot be determined"
}

require_tools() {
  local cmd
  require_cmd getfacl "getfacl is unavailable"
  require_cmd chacl "getfacl is unavailable"
  require_cmd docker "docker info unavailable"
  for cmd in openssl stat realpath find wc sha256sum install chown chmod mktemp; do
    require_cmd "$cmd" "$cmd is unavailable"
  done
  getfacl -n -c -- / >/dev/null 2>&1 || fail "getfacl is unavailable"
}

require_key_env() {
  [[ "${LEWO_KEY_MATERIAL_DIR:-}" == "$KEY_DIR" ]] || fail "LEWO_KEY_MATERIAL_DIR"
}

record_worktree_root() {
  local candidate="$1" real existing
  real=$(realpath -e -- "$candidate") || fail "git worktree is refused"
  [[ "$real" == /* ]] || fail "git worktree is refused"
  if [[ "${#worktree_roots[@]}" -gt 0 ]]; then
    for existing in "${worktree_roots[@]}"; do
      if [[ "$existing" == "$real" ]]; then
        return 0
      fi
    done
  fi
  worktree_roots+=("$real")
  if [[ -z "$worktree" ]] || path_is_under "$worktree" "$real"; then
    worktree=$real
  fi
}

collect_checkout_roots() {
  local dir="$1"
  [[ "$dir" == /* ]] || fail "git worktree is refused"
  while true; do
    if [[ -e "$dir/.git" || -L "$dir/.git" ]]; then
      record_worktree_root "$dir"
    fi
    [[ "$dir" == "/" ]] && break
    dir=$(dirname -- "$dir")
  done
}

resolve_worktree() {
  local script_logical script_physical inside git_root
  # The checkout is the one that contains this file, not the caller's $0.
  script_logical=$(CDPATH= cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
  script_physical=$(CDPATH= cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)
  worktree=
  worktree_roots=()
  collect_checkout_roots "$script_physical"
  if [[ "$script_logical" != "$script_physical" ]]; then
    collect_checkout_roots "$script_logical"
  fi
  # Git is optional. A missing binary or a failed rev-parse must not drop
  # a checkout already found above, and must not fail a host that has none.
  if ! command -v git >/dev/null 2>&1; then
    return 0
  fi
  # sudo may run as root against an operator-owned checkout. This read is
  # only the worktree path; safe.directory does not write git config.
  if ! inside=$(git -c safe.directory='*' -C "$script_physical" rev-parse --is-inside-work-tree 2>/dev/null); then
    return 0
  fi
  [[ "$inside" == "true" ]] || return 0
  git_root=$(git -c safe.directory='*' -C "$script_physical" rev-parse --show-toplevel 2>/dev/null) \
    || fail "git worktree is refused"
  record_worktree_root "$git_root"
}

inspect_secret_dir() {
  local real acl
  if [[ ! -e "$SECRET_DIR" && ! -L "$SECRET_DIR" ]]; then
    fail "secret directory is missing"
  fi
  if [[ -L "$SECRET_DIR" ]]; then
    real=$(realpath -e -- "$SECRET_DIR") || fail "path is not confined to the isolated secret directory"
    refuse_location "$real"
    fail "path is not confined to the isolated secret directory"
  fi
  [[ -d "$SECRET_DIR" ]] || fail "secret directory is missing"
  real=$(realpath -e -- "$SECRET_DIR") || fail "secret directory is missing"
  refuse_location "$real"
  [[ "$real" == "$SECRET_DIR" ]] || fail "path is not confined to the isolated secret directory"
  [[ "$(stat -c '%a' -- "$SECRET_DIR")" == "700" ]] || fail "secret directory mode"
  [[ "$(stat -c '%u' -- "$SECRET_DIR")" == "$operator_uid" ]] || fail "secret directory owner"
  [[ "$(stat -c '%g' -- "$SECRET_DIR")" == "$operator_gid" ]] || fail "secret directory owner"
  acl=$(read_acl "$SECRET_DIR") || fail "getfacl is unavailable"
  [[ "$acl" == "$ACL_DIR" ]] || fail "secret directory acl"
}

require_no_user_namespace() {
  local opts line
  # name=cgroupns is not a user namespace. Fail when Docker reports userns
  # or rootless, including any other remap token in those fields.
  opts=$(docker info --format '{{range .SecurityOptions}}{{println .}}{{end}}{{range .Warnings}}{{println .}}{{end}}') \
    || fail "docker info unavailable"
  while IFS= read -r line; do
    [[ -z "$line" ]] && continue
    case "$line" in
      *userns*|*rootless*) fail "docker user namespace" ;;
    esac
  done <<<"$opts"
}

reject_unexpected_key_names() {
  local base
  while IFS= read -r base; do
    [[ -z "$base" ]] && continue
    case "$base" in
      deleted-identity.hmac|operation-digest.hmac|event-digest.hmac|timing-anchor.hmac) ;;
      *) fail "key directory contains an unexpected name" ;;
    esac
  done < <(find "$KEY_DIR" -mindepth 1 -maxdepth 1 -printf '%f\n')
}

classify_hmac() {
  local name="$1" path="$KEY_DIR/$name" real size acl
  if [[ ! -e "$path" && ! -L "$path" ]]; then
    hmac_missing_names+=("$name")
    return 0
  fi
  if [[ -L "$path" ]]; then
    real=$(realpath -e -- "$path") || fail "path is not confined to the isolated secret directory"
    refuse_location "$real"
    fail "hmac file is not a regular file"
  fi
  [[ -f "$path" ]] || fail "hmac file is not a regular file"
  [[ "$(stat -c '%h' -- "$path")" == "1" ]] || fail "hmac file is not a regular file"
  real=$(realpath -e -- "$path") || fail "path is not confined to the isolated secret directory"
  [[ "$real" == "$path" ]] || fail "path is not confined to the isolated secret directory"
  refuse_location "$real"
  path_is_under "$real" "$KEY_DIR" || fail "path is not confined to the isolated secret directory"
  size=$(hmac_size "$path") || fail "hmac length"
  [[ "$size" -ge 32 && "$size" -le 64 ]] || fail "hmac length"
  hmac_digest_before["$name"]=$(sha256sum -- "$path") || fail "hmac length"
  acl=$(read_acl "$path") || fail "getfacl is unavailable"
  if [[ "$(stat -c '%a' -- "$path")" != "600" \
    || "$(stat -c '%u:%g' -- "$path")" != "$KEY_OWNER" \
    || "$acl" != "$ACL_FILE" ]]; then
    hmac_repair_names+=("$name")
  fi
}

inspect_key_tree() {
  local real name
  if [[ -L "$KEY_DIR" ]]; then
    real=$(realpath -e -- "$KEY_DIR") || fail "path is not confined to the isolated secret directory"
    refuse_location "$real"
    fail "path is not confined to the isolated secret directory"
  fi
  if [[ -e "$KEY_DIR" && ! -d "$KEY_DIR" ]]; then
    fail "key directory metadata"
  fi
  if [[ ! -d "$KEY_DIR" ]]; then
    key_dir_exists=0
    hmac_missing_names=("${HMAC_NAMES[@]}")
    return 0
  fi
  key_dir_exists=1
  real=$(realpath -e -- "$KEY_DIR") || fail "path is not confined to the isolated secret directory"
  [[ "$real" == "$KEY_DIR" ]] || fail "path is not confined to the isolated secret directory"
  refuse_location "$real"
  reject_unexpected_key_names
  if ! metadata_ok "$KEY_DIR" 700 "$KEY_OWNER" "$ACL_DIR"; then
    repair_key_dir=1
  fi
  for name in "${HMAC_NAMES[@]}"; do
    classify_hmac "$name"
  done
}

inspect_password_metadata() {
  local name="$1" path="$SECRET_DIR/$name" real acl
  if [[ -L "$path" ]]; then
    real=$(realpath -e -- "$path") || fail "path is not confined to the isolated secret directory"
    refuse_location "$real"
    fail "password file"
  fi
  [[ -f "$path" ]] || fail "password file"
  [[ "$(stat -c '%h' -- "$path")" == "1" ]] || fail "password file"
  [[ "$(stat -c '%a' -- "$path")" == "600" ]] || fail "password file"
  [[ "$(stat -c '%u' -- "$path")" == "$operator_uid" ]] || fail "password file"
  [[ "$(stat -c '%g' -- "$path")" == "$operator_gid" ]] || fail "password file"
  [[ "$(stat -c '%u' -- "$path")" != "65532" ]] || fail "password file"
  real=$(realpath -e -- "$path") || fail "path is not confined to the isolated secret directory"
  [[ "$real" == "$path" ]] || fail "path is not confined to the isolated secret directory"
  refuse_location "$real"
  if path_is_under "$real" "$KEY_DIR"; then
    fail "password file"
  fi
  acl=$(read_acl "$path") || fail "getfacl is unavailable"
  [[ "$acl" == "$ACL_FILE" ]] || fail "password file"
}

inspect_passwords() {
  local name path value
  for name in "${PASSWORD_NAMES[@]}"; do
    path="$SECRET_DIR/$name"
    if [[ ! -e "$path" && ! -L "$path" ]]; then
      password_missing_names+=("$name")
      continue
    fi
    inspect_password_metadata "$name"
    value=$(extract_password "$name" "$path") || fail "password value"
    note_password "$value"
    password_values["$name"]=$value
  done
}

generate_password() {
  local value="" attempt
  generated_password=
  for attempt in 1 2 3 4 5; do
    value=$(openssl rand -hex 24) || return 1
    value=${value//$'\n'/}
    value=${value//$'\r'/}
    [[ "$value" =~ ^[0-9a-f]{48}$ ]] || return 1
    if [[ -z "${password_seen[$value]+x}" ]]; then
      generated_password=$value
      return 0
    fi
  done
  return 1
}

create_exclusive() {
  local path="$1"
  [[ -e "$path" || -L "$path" ]] && return 1
  (set -o noclobber; : > "$path")
}

write_new_password() {
  local name="$1" value="$2" path="$SECRET_DIR/$name" acl
  create_exclusive "$path" || fail "password file"
  if ! printf '%s=%s\n' "$name" "$value" > "$path"; then
    rm -f -- "$path"
    fail "password file"
  fi
  if ! chacl -B "$path"; then
    rm -f -- "$path"
    fail "ownership change was rejected"
  fi
  if ! chown "${operator_uid}:${operator_gid}" -- "$path"; then
    rm -f -- "$path"
    fail "ownership change was rejected"
  fi
  if ! chmod 0600 -- "$path"; then
    rm -f -- "$path"
    fail "ownership change was rejected"
  fi
  acl=$(read_acl "$path") || {
    rm -f -- "$path"
    fail "getfacl is unavailable"
  }
  if [[ "$acl" != "$ACL_FILE" \
    || "$(stat -c '%a' -- "$path")" != "600" \
    || "$(stat -c '%u:%g' -- "$path")" != "${operator_uid}:${operator_gid}" ]]; then
    rm -f -- "$path"
    fail "password file"
  fi
}

create_missing_passwords() {
  local name value
  for name in "${password_missing_names[@]}"; do
    generate_password || fail "password value"
    value=$generated_password
    note_password "$value"
    password_values["$name"]=$value
    write_new_password "$name" "$value"
  done
}

create_key_dir() {
  install -d -m 0700 -o 65532 -g 65532 "$KEY_DIR" \
    || fail "ownership change was rejected"
  apply_metadata "$KEY_DIR" 0700 700 "$KEY_OWNER" "$ACL_DIR" "key directory metadata"
}

create_hmac() {
  local name="$1" path="$KEY_DIR/$name" size
  create_exclusive "$path" || fail "hmac file is not a regular file"
  created_hmac+=("$path")
  openssl rand -out "$path" 32 || fail "hmac length"
  size=$(hmac_size "$path") || fail "hmac length"
  [[ "$size" == "32" ]] || fail "hmac length"
  apply_metadata "$path" 0600 600 "$KEY_OWNER" "$ACL_FILE" "hmac metadata"
}

final_verify() {
  local name path value size digest
  inspect_secret_dir
  [[ -d "$KEY_DIR" && ! -L "$KEY_DIR" ]] || fail "key directory metadata"
  [[ "$(realpath -e -- "$KEY_DIR")" == "$KEY_DIR" ]] || fail "key directory metadata"
  reject_unexpected_key_names
  metadata_ok "$KEY_DIR" 700 "$KEY_OWNER" "$ACL_DIR" || fail "key directory metadata"
  for name in "${HMAC_NAMES[@]}"; do
    path="$KEY_DIR/$name"
    [[ -f "$path" && ! -L "$path" ]] || fail "hmac file is not a regular file"
    [[ "$(stat -c '%h' -- "$path")" == "1" ]] || fail "hmac file is not a regular file"
    metadata_ok "$path" 600 "$KEY_OWNER" "$ACL_FILE" || fail "hmac metadata"
    size=$(hmac_size "$path") || fail "hmac length"
    [[ "$size" -ge 32 && "$size" -le 64 ]] || fail "hmac length"
    if [[ -n "${hmac_digest_before[$name]:-}" ]]; then
      digest=$(sha256sum -- "$path") || fail "hmac length"
      [[ "$digest" == "${hmac_digest_before[$name]}" ]] || fail "hmac length"
    else
      [[ "$size" == "32" ]] || fail "hmac length"
    fi
  done
  for name in "${PASSWORD_NAMES[@]}"; do
    inspect_password_metadata "$name"
    value=$(extract_password "$name" "$SECRET_DIR/$name") || fail "password value"
    [[ "$value" == "${password_values[$name]}" ]] || fail "password value"
  done
}

main() {
  [[ "$#" -eq 0 ]] || fail "usage"
  require_identity
  require_tools
  require_key_env
  resolve_worktree
  inspect_secret_dir
  require_no_user_namespace
  inspect_key_tree
  inspect_passwords
  create_missing_passwords
  if [[ "$key_dir_exists" -eq 0 ]]; then
    create_key_dir
  elif [[ "$repair_key_dir" -eq 1 ]]; then
    apply_metadata "$KEY_DIR" 0700 700 "$KEY_OWNER" "$ACL_DIR" "key directory metadata"
  fi
  if [[ "${#hmac_repair_names[@]}" -gt 0 ]]; then
    for name in "${hmac_repair_names[@]}"; do
      apply_metadata "$KEY_DIR/$name" 0600 600 "$KEY_OWNER" "$ACL_FILE" "hmac metadata"
    done
  fi
  if [[ "${#hmac_missing_names[@]}" -gt 0 ]]; then
    for name in "${hmac_missing_names[@]}"; do
      create_hmac "$name"
    done
  fi
  final_verify
  if [[ "$key_dir_exists" -eq 1 \
    && "$repair_key_dir" -eq 0 \
    && "${#password_missing_names[@]}" -eq 0 \
    && "${#hmac_missing_names[@]}" -eq 0 \
    && "${#hmac_repair_names[@]}" -eq 0 ]]; then
    echo "provision_changed=0"
  else
    echo "provision_changed=1"
  fi
  echo "isolated test secret provisioning completed"
}

if [[ "${BASH_SOURCE[0]}" == "$0" ]]; then
  main "$@"
fi
