#!/usr/bin/env bash
# Acceptance checks for the isolated directories role.
# The stand script runs in a local container with no network. Secret bytes
# stay in that container and are not printed.
set -euo pipefail

root=$(CDPATH= cd -- "$(dirname -- "$0")/../../../.." && pwd)
role=$root/deploy/isolated-test/ansible/roles/lewo_isolated_test
playbook=$root/deploy/isolated-test/ansible/playbooks/isolated-directories.yml
script=$role/files/provision-secrets.sh
wrapper=$root/deploy/isolated-test/provision-secrets.sh
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

fail() {
  echo "isolated role test failed: $1" >&2
  exit 1
}

grep -q 'hosts: web' "$playbook" || fail "playbook host"
grep -q 'connection: ssh' "$playbook" || fail "playbook connection"
if grep -q 'hosts: localhost' "$playbook" || grep -q 'connection: local' "$playbook"; then
  fail "playbook host"
fi
if grep -n 'git' "$playbook" "$role"/tasks/*.yml "$role"/vars/*.yml; then
  fail "role yaml must not invoke git"
fi
# Preparation may copy only the provisioner from the controller.
# Fetch, template, and a repository module stay forbidden.
if grep -n -E 'delegate_to:|ansible\.builtin\.(get_url|uri|template|git):|setfacl|remote_src:[[:space:]]*(true|yes)' \
  "$playbook" "$role"/tasks/main.yml "$role"/vars/*.yml; then
  fail "remote fetch or named ACL grant"
fi
if grep -n 'ansible.builtin.copy:' "$playbook" "$role"/vars/*.yml; then
  fail "playbook copies files"
fi
copies=$(grep -c 'ansible.builtin.copy:' "$role/tasks/main.yml" || true)
[[ "$copies" -eq 1 ]] || fail "provisioner copy"
grep -q 'src: provision-secrets.sh' "$role/tasks/main.yml" || fail "provisioner source"
grep -q 'remote_src: false' "$role/tasks/main.yml" || fail "provisioner source"
grep -F -q 'dest: "{{ lewo_isolated_deploy }}/provision-secrets.sh"' "$role/tasks/main.yml" || fail "provisioner dest"
if grep -F -q '{{ role_path }}/files/provision-secrets.sh' "$role/tasks/main.yml"; then
  fail "provisioner still runs from the controller role path"
fi
grep -F -q '{{ lewo_isolated_deploy }}/provision-secrets.sh' "$role/tasks/main.yml" || fail "remote provisioner"
if grep -n -E 'src: .*(compose\.yaml|otel-collector|grant-local)' "$role/tasks/main.yml"; then
  fail "compose resources are copied"
fi
if grep -F -q "lookup('env', 'SUDO_UID')" "$role/tasks/main.yml"; then
  fail "controller identity"
fi
grep -q '/usr/bin/id' "$role/tasks/main.yml" || fail "remote identity"
grep -q 'become: false' "$role/tasks/main.yml" || fail "remote identity"
if grep -n 'require_cmd git' "$script"; then
  fail "provisioning script requires git"
fi
grep -q '65532:65532' "$script" || fail "hmac owner"
grep -q 'chmod 0600' "$script" || fail "hmac mode"

ansible-playbook --syntax-check "$playbook" >/dev/null

expect_fail() {
  local needle=$1
  shift
  local err=$tmp/err status
  set +e
  "$@" >"$tmp/out" 2>"$err"
  status=$?
  set -e
  [[ "$status" -ne 0 ]] || fail "expected failure ($needle)"
  grep -q "$needle" "$err" || {
    cat "$err" >&2
    fail "missing failure text ($needle)"
  }
}

expect_fail "root is required" env -u SUDO_UID -u SUDO_GID bash "$script"
expect_fail "root is required" env -u SUDO_UID -u SUDO_GID bash "$wrapper"

(
  # shellcheck disable=SC1090
  source "$script"
  worktree=
  refuse_location /srv/apps/lewo-isolated-test/secrets
) || fail "empty worktree refused an isolated path"

expect_fail "production path is refused" bash -c '
  source "$1"
  worktree=
  refuse_location /srv/apps/lewo/secrets
' bash "$script"

expect_fail "git worktree is refused" bash -c '
  source "$1"
  worktree=/tmp/example-worktree
  refuse_location /tmp/example-worktree/secrets
' bash "$script"

# Checkout protection is a .git file, directory, or symlink above this
# script. Git is not required. A host with no marker still accepts the
# isolated stand path. Paths inside a checkout are refused when git is
# missing and when git cannot resolve the worktree.
nogit=$tmp/nogit
gitbin=$tmp/gitbin
mkdir -p "$nogit" "$gitbin"
ln -s /usr/bin/dirname "$nogit/dirname"
ln -s /usr/bin/realpath "$nogit/realpath"
cat >"$gitbin/git" <<'EOF'
#!/bin/sh
exit 1
EOF
chmod 755 "$gitbin/git"

expect_checkout_refused() {
  local path_env=$1 copy=$2 expected=$3
  expect_fail "git worktree is refused" env PATH="$path_env" /usr/bin/bash -c '
    set -euo pipefail
    # shellcheck disable=SC1090
    source "$1"
    resolve_worktree
    [[ "$worktree" == "$2" ]] || { echo "detected:${worktree}" >&2; exit 1; }
    refuse_location "$worktree/secrets"
  ' bash "$copy" "$expected"
}

expect_stand_allowed() {
  local path_env=$1 copy=$2 label=$3
  env PATH="$path_env" /usr/bin/bash -c '
    set -euo pipefail
    # shellcheck disable=SC1090
    source "$1"
    resolve_worktree
    [[ -z "$worktree" ]] || { echo "detected:${worktree}" >&2; exit 1; }
    [[ "${#worktree_roots[@]}" -eq 0 ]]
    refuse_location /srv/apps/lewo-isolated-test/secrets
    printf "%s\n" "$2"
  ' bash "$copy" "$label" | grep -q "$label" || fail "$label"
}

expect_stand_outside_checkout() {
  local path_env=$1 copy=$2
  env PATH="$path_env" /usr/bin/bash -c '
    set -euo pipefail
    # shellcheck disable=SC1090
    source "$1"
    resolve_worktree
    [[ -n "$worktree" ]] || { echo "missing-worktree" >&2; exit 1; }
    refuse_location /srv/apps/lewo-isolated-test/secrets
    echo stand-outside-checkout
  ' bash "$copy" | grep -q stand-outside-checkout || fail "stand path outside the checkout was refused"
}

prepare_checkout() {
  local root=$1 marker=$2
  mkdir -p "$root/deploy"
  case "$marker" in
    dir) mkdir -p "$root/.git" ;;
    file) printf 'gitdir: /nonexistent/gitdir\n' >"$root/.git" ;;
    link) ln -s /nonexistent/gitdir "$root/.git" ;;
    *) fail "marker" ;;
  esac
  cp "$script" "$root/deploy/provision-secrets.sh"
}

plain=$tmp/no-checkout
mkdir -p "$plain/deploy"
cp "$script" "$plain/deploy/provision-secrets.sh"
expect_stand_allowed "$nogit" "$plain/deploy/provision-secrets.sh" "host-without-checkout"
expect_stand_allowed "$gitbin:$nogit" "$plain/deploy/provision-secrets.sh" "unresolved-git-without-checkout"

for marker in dir file link; do
  checkout=$tmp/checkout-$marker
  prepare_checkout "$checkout" "$marker"
  expect_checkout_refused "$nogit" "$checkout/deploy/provision-secrets.sh" "$(realpath -e "$checkout")"
  expect_checkout_refused "$gitbin:$nogit" "$checkout/deploy/provision-secrets.sh" "$(realpath -e "$checkout")"
done

nested=$tmp/nested-outer
mkdir -p "$nested/inner/deploy" "$nested/.git" "$nested/inner/.git"
cp "$script" "$nested/inner/deploy/provision-secrets.sh"
expect_checkout_refused "$nogit" "$nested/inner/deploy/provision-secrets.sh" "$(realpath -e "$nested")"

repo_real=$(realpath -e "$root")
expect_checkout_refused "$nogit" "$script" "$repo_real"
expect_checkout_refused "$gitbin:$nogit" "$script" "$repo_real"
expect_checkout_refused "/usr/bin:/bin" "$script" "$repo_real"
expect_stand_outside_checkout "$nogit" "$script"
expect_stand_outside_checkout "/usr/bin:/bin" "$script"

[[ -f /usr/bin/getfacl && -f /usr/bin/chacl && -f /lib/x86_64-linux-gnu/libacl.so.1 ]] \
  || fail "host acl tools"
docker image inspect golang:1.26.4 >/dev/null

cat >"$tmp/inside.sh" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
export PATH=/tmp/fake:/usr/local/bin:/usr/bin:/bin
export LEWO_KEY_MATERIAL_DIR=/srv/apps/lewo-isolated-test/secrets/keys
export SUDO_UID=1
export SUDO_GID=1
secrets=/srv/apps/lewo-isolated-test/secrets
keys=$secrets/keys
script=/opt/provision-secrets.sh
names=(
  LEWO_POSTGRES_PASSWORD
  LEWO_IDENTITY_ACCESS_PASSWORD
  LEWO_LANGUAGE_PROFILE_PASSWORD
  LEWO_ONBOARDING_PASSWORD
  LEWO_CATALOGUE_PUBLISH_PASSWORD
  LEWO_ACCOUNT_POLICY_PASSWORD
  LEWO_ACCOUNT_POLICY_ADMIN_PASSWORD
)
hmac_names=(
  deleted-identity.hmac
  operation-digest.hmac
  event-digest.hmac
  timing-anchor.hmac
)

fail() {
  echo "inside: $1" >&2
  exit 1
}

mkdir -p /tmp/fake
cat >/tmp/fake/docker <<'DOCKER'
#!/bin/sh
[ "$1" = "info" ] || exit 1
printf '%s\n' 'name=seccomp,profile=builtin' 'name=cgroupns'
DOCKER
chmod 755 /tmp/fake/docker
if [[ -e /usr/bin/git ]]; then
  mv /usr/bin/git /usr/bin/git.hidden
fi
command -v git >/dev/null 2>&1 && fail "git is on PATH"

expect_fail() {
  local needle=$1
  shift
  local status
  set +e
  "$@" >/tmp/out 2>/tmp/err
  status=$?
  set -e
  [[ "$status" -ne 0 ]] || fail "expected failure ($needle)"
  grep -q "$needle" /tmp/err || {
    cat /tmp/err >&2
    fail "missing failure text ($needle)"
  }
}

run_ok() {
  local out
  out=$(bash "$script" 2>/tmp/err) || {
    cat /tmp/err >&2
    fail "provision"
  }
  printf '%s\n' "$out" | grep -q 'isolated test secret provisioning completed' || fail "completion"
  printf '%s\n' "$out" | grep -q "$1" || fail "changed marker $1"
  python3 - "$out" "$secrets" <<'PY'
import pathlib, sys
out, secrets = sys.argv[1], pathlib.Path(sys.argv[2])
names = [
    "LEWO_POSTGRES_PASSWORD",
    "LEWO_IDENTITY_ACCESS_PASSWORD",
    "LEWO_LANGUAGE_PROFILE_PASSWORD",
    "LEWO_ONBOARDING_PASSWORD",
    "LEWO_CATALOGUE_PUBLISH_PASSWORD",
    "LEWO_ACCOUNT_POLICY_PASSWORD",
    "LEWO_ACCOUNT_POLICY_ADMIN_PASSWORD",
]
values = []
for name in names:
    text = (secrets / name).read_text(encoding="utf-8")
    prefix = name + "="
    if not text.startswith(prefix) or not text.endswith("\n"):
        raise SystemExit("password record")
    value = text[len(prefix):-1]
    if len(value) != 48 or any(ch not in "0123456789abcdef" for ch in value):
        raise SystemExit("password value")
    if value in out:
        raise SystemExit("password leaked")
    values.append(value)
if len(set(values)) != 7:
    raise SystemExit("password reused")
PY
}

acl_file=$'user::rw-\ngroup::---\nother::---'
acl_dir=$'user::rwx\ngroup::---\nother::---'
read_acl() {
  getfacl -n -c -- "$1" 2>/dev/null | sed '/^[[:space:]]*$/d'
}

expect_fail "LEWO_KEY_MATERIAL_DIR" \
  env LEWO_KEY_MATERIAL_DIR=/tmp/other-keys bash "$script"
expect_fail "secret directory is missing" bash "$script"

# The isolated stand path is itself a checkout. Git unavailable, and git
# present but unable to resolve it, must both refuse that tree and must
# not create credentials. The later success path has no checkout.
stand=/srv/apps/lewo-isolated-test
rm -rf "$stand"
mkdir -p "$stand/deploy" "$stand/secrets"
mkdir -p "$stand/.git"
cp "$script" "$stand/deploy/provision-secrets.sh"
chown 1:1 "$stand/secrets"
chmod 0700 "$stand/secrets"
detected=$(bash -c 'source "$1"; resolve_worktree; printf %s "$worktree"' bash "$stand/deploy/provision-secrets.sh")
[[ "$detected" == "$(realpath -e "$stand")" ]] || fail "stand checkout was not detected"
expect_fail "git worktree is refused" bash "$stand/deploy/provision-secrets.sh"
find "$stand/secrets" -type f | grep -q . && fail "wrote a secret inside the checkout"
cat >/tmp/fake/git <<'GIT'
#!/bin/sh
exit 1
GIT
chmod 755 /tmp/fake/git
detected=$(bash -c 'source "$1"; resolve_worktree; printf %s "$worktree"' bash "$stand/deploy/provision-secrets.sh")
[[ "$detected" == "$(realpath -e "$stand")" ]] || fail "unresolved git hid the stand checkout"
expect_fail "git worktree is refused" bash "$stand/deploy/provision-secrets.sh"
find "$stand/secrets" -type f | grep -q . && fail "wrote a secret inside the checkout"
rm -f /tmp/fake/git
rm -rf "$stand"
command -v git >/dev/null 2>&1 && fail "git is on PATH"

mkdir -p /srv/apps/lewo/secrets /srv/apps/lewo-isolated-test
ln -s /srv/apps/lewo/secrets "$secrets"
expect_fail "production path is refused" bash "$script"
find /srv/apps/lewo -type f | grep -q . && fail "wrote a production file"
rm "$secrets"

mkdir -p "$secrets"
chown 1:1 "$secrets"
chmod 0755 "$secrets"
expect_fail "secret directory mode" bash "$script"
chmod 0700 "$secrets"

run_ok "provision_changed=1"

[[ "$(stat -c '%u:%g' "$keys")" == "65532:65532" ]] || fail "key directory owner"
[[ "$(stat -c '%a' "$keys")" == "700" ]] || fail "key directory mode"
[[ "$(read_acl "$keys")" == "$acl_dir" ]] || fail "key directory acl"
# The container mount is the key directory itself. Enter that directory as
# root, then drop to 65532 so the parent secret directory is not traversed.
cd "$keys"
for name in "${hmac_names[@]}"; do
  path=$keys/$name
  [[ "$(stat -c '%u:%g' "$path")" == "65532:65532" ]] || fail "hmac owner"
  [[ "$(stat -c '%a' "$path")" == "600" ]] || fail "hmac mode"
  [[ "$(stat -c '%s' "$path")" == "32" ]] || fail "hmac length"
  [[ "$(read_acl "$path")" == "$acl_file" ]] || fail "hmac acl"
  setpriv --reuid=65532 --regid=65532 --clear-groups --inh-caps=-all \
    bash -c 'wc -c < "$1"' bash "$name" >/tmp/count || fail "container cannot read hmac"
  [[ "$(tr -d "[:space:]" </tmp/count)" == "32" ]] || fail "container read"
  if setpriv --reuid=1 --regid=1 --clear-groups --inh-caps=-all \
    bash -c 'wc -c < "$1"' bash "$name" >/tmp/count 2>/tmp/err; then
    fail "operator read an hmac file"
  fi
done
cd "$secrets"
for name in "${names[@]}"; do
  path=$secrets/$name
  [[ "$(stat -c '%u:%g' "$path")" == "1:1" ]] || fail "password owner"
  [[ "$(stat -c '%u' "$path")" != "65532" ]] || fail "password owned by container"
  [[ "$(stat -c '%a' "$path")" == "600" ]] || fail "password mode"
  [[ "$(read_acl "$path")" == "$acl_file" ]] || fail "password acl"
  setpriv --reuid=1 --regid=1 --clear-groups --inh-caps=-all \
    bash -c 'wc -c < "$1" >/dev/null' bash "$name" || fail "operator cannot read password"
  if setpriv --reuid=65532 --regid=65532 --clear-groups --inh-caps=-all \
    bash -c 'wc -c < "$1" >/dev/null' bash "$name" >/tmp/count 2>/tmp/err; then
    fail "container read a password"
  fi
done
cd /

digest() {
  sha256sum "$keys"/*.hmac "$secrets"/LEWO_*_PASSWORD "$secrets"/LEWO_POSTGRES_PASSWORD
}
before=$(digest)
run_ok "provision_changed=0"
after=$(digest)
[[ "$before" == "$after" ]] || fail "rerun rotated bytes"

sample=$keys/timing-anchor.hmac
sample_digest=$(sha256sum "$sample")
chown 1:1 "$sample"
chmod 0640 "$sample"
run_ok "provision_changed=1"
[[ "$(sha256sum "$sample")" == "$sample_digest" ]] || fail "repair rotated bytes"
[[ "$(stat -c '%u:%g %a' "$sample")" == "65532:65532 600" ]] || fail "repair metadata"

cat >/tmp/fake/docker <<'DOCKER'
#!/bin/sh
[ "$1" = "info" ] || exit 1
printf '%s\n' 'name=userns'
DOCKER
chmod 755 /tmp/fake/docker
before=$(digest)
expect_fail "docker user namespace" bash "$script"
after=$(digest)
[[ "$before" == "$after" ]] || fail "user namespace check rotated bytes"
cat >/tmp/fake/docker <<'DOCKER'
#!/bin/sh
[ "$1" = "info" ] || exit 1
printf '%s\n' 'name=seccomp,profile=builtin' 'name=cgroupns'
DOCKER
chmod 755 /tmp/fake/docker

echo extra >"$keys/extra"
expect_fail "key directory contains an unexpected name" bash "$script"
[[ -f "$keys/extra" ]] || fail "unexpected name was deleted"
rm -f "$keys/extra"

short=$keys/event-digest.hmac
printf 'short' >"$short"
chown 65532:65532 "$short"
chmod 0600 "$short"
short_digest=$(sha256sum "$short")
expect_fail "hmac length" bash "$script"
[[ "$(sha256sum "$short")" == "$short_digest" ]] || fail "short hmac was replaced"
echo inside-ok
EOF

docker run --rm --network none \
  -v "$script":/opt/provision-secrets.sh:ro \
  -v "$tmp/inside.sh":/opt/inside.sh:ro \
  -v /usr/bin/getfacl:/usr/local/bin/getfacl:ro \
  -v /usr/bin/chacl:/usr/local/bin/chacl:ro \
  -v /lib/x86_64-linux-gnu/libacl.so.1:/lib/x86_64-linux-gnu/libacl.so.1:ro \
  golang:1.26.4 \
  bash /opt/inside.sh >"$tmp/docker-out"
grep -q 'inside-ok' "$tmp/docker-out" || {
  cat "$tmp/docker-out" >&2
  fail "container scenario"
}

echo "isolated role checks passed"
