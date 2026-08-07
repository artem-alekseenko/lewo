#!/usr/bin/env bash
# Disposable TLS directory-traversal proof for TA013.2.
# Models the exact production hierarchy from tasks/tls_material.yml.
# Requires root to create service users. Otherwise exits 77 (UNEXECUTED).
set -euo pipefail

if [[ "${EUID}" -ne 0 ]]; then
  echo "TA013.2 TLS proof UNEXECUTED: root required"
  exit 77
fi

BASE="$(mktemp -d "${TMPDIR:-/var/tmp}/lewo-tls.XXXXXX")"
chmod 0711 "$BASE"
USERS=(lewo-executor lewo-reviewer)
cleanup() {
  for u in "${USERS[@]}"; do
    userdel "$u" 2>/dev/null || true
    groupdel "$u" 2>/dev/null || true
  done
  rm -rf "$BASE"
}
trap cleanup EXIT

for u in "${USERS[@]}"; do
  groupadd -f "$u"
  id "$u" >/dev/null 2>&1 || useradd -r -g "$u" -M -s /usr/sbin/nologin "$u"
done

# Exact production directory authority model
install -d -o root -g root -m 0711 "$BASE"
install -d -o root -g root -m 0711 "$BASE/clients"
install -d -o root -g lewo-executor -m 0750 "$BASE/clients/executor"
install -d -o root -g lewo-reviewer -m 0750 "$BASE/clients/reviewer"
install -d -o root -g root -m 0700 "$BASE/clients/admin"
install -d -o root -g root -m 0700 "$BASE/clients/operator"
install -d -o 65532 -g 65532 -m 0750 "$BASE/server"

# Leaf files (structured manifest modes — never world-readable keys)
install -o lewo-executor -g lewo-executor -m 0400 /dev/null "$BASE/clients/executor/key.pem"
echo "executor-key" > "$BASE/clients/executor/key.pem"
chown lewo-executor:lewo-executor "$BASE/clients/executor/key.pem"
chmod 0400 "$BASE/clients/executor/key.pem"

install -o root -g lewo-executor -m 0440 /dev/null "$BASE/clients/executor/cert.pem"
echo "executor-cert" > "$BASE/clients/executor/cert.pem"
chown root:lewo-executor "$BASE/clients/executor/cert.pem"
chmod 0440 "$BASE/clients/executor/cert.pem"

install -o lewo-reviewer -g lewo-reviewer -m 0400 /dev/null "$BASE/clients/reviewer/key.pem"
echo "reviewer-key" > "$BASE/clients/reviewer/key.pem"
chown lewo-reviewer:lewo-reviewer "$BASE/clients/reviewer/key.pem"
chmod 0400 "$BASE/clients/reviewer/key.pem"

install -o root -g root -m 0400 /dev/null "$BASE/clients/admin/key.pem"
echo "admin-key" > "$BASE/clients/admin/key.pem"
chown root:root "$BASE/clients/admin/key.pem"
chmod 0400 "$BASE/clients/admin/key.pem"

echo "server-key" > "$BASE/server/frontend.key"
chown 65532:65532 "$BASE/server/frontend.key"
chmod 0400 "$BASE/server/frontend.key"

# Static mode/ownership regression checks
assert_mode() {
  local path="$1" want="$2"
  local got
  got="$(stat -c '%a' "$path")"
  [[ "$got" == "$want" ]] || { echo "FAIL: mode $path got $got want $want"; exit 1; }
}
assert_owner() {
  local path="$1" want_uid="$2" want_gid="$3"
  local got
  got="$(stat -c '%u:%g' "$path")"
  [[ "$got" == "${want_uid}:${want_gid}" ]] || { echo "FAIL: owner $path got $got want ${want_uid}:${want_gid}"; exit 1; }
}

assert_mode "$BASE" "711"
assert_mode "$BASE/clients" "711"
assert_mode "$BASE/clients/executor" "750"
assert_mode "$BASE/clients/admin" "700"
assert_mode "$BASE/server" "750"
assert_mode "$BASE/clients/executor/key.pem" "400"
assert_owner "$BASE/server" "65532" "65532"

# executor -> own key: readable (traverse 0711 + leaf 0750 + key 0400)
runuser -u lewo-executor -- bash -ec "test -r '$BASE/clients/executor/key.pem'"

# executor -> reviewer key: denied
if runuser -u lewo-executor -- bash -ec "test -r '$BASE/clients/reviewer/key.pem'" 2>/dev/null; then
  echo "FAIL: executor read reviewer key"
  exit 1
fi

# executor -> admin key: denied
if runuser -u lewo-executor -- bash -ec "test -r '$BASE/clients/admin/key.pem'" 2>/dev/null; then
  echo "FAIL: executor read admin key"
  exit 1
fi

# executor -> server key: denied
if runuser -u lewo-executor -- bash -ec "test -r '$BASE/server/frontend.key'" 2>/dev/null; then
  echo "FAIL: executor read server key"
  exit 1
fi

# Temporal UID 65532 -> server keys: readable
if ! runuser -u '#65532' -- bash -ec "test -r '$BASE/server/frontend.key'" 2>/dev/null; then
  # runuser may not resolve numeric UID; fall back to setpriv/su
  if command -v setpriv >/dev/null; then
    setpriv --reuid=65532 --regid=65532 --clear-groups -- bash -ec "test -r '$BASE/server/frontend.key'"
  else
    # Direct open via python with seteuid
    python3 - <<PY
import os, sys
os.seteuid(65532)
os.setegid(65532)
open("$BASE/server/frontend.key", "rb").read()
print("65532 read ok")
PY
  fi
fi

# Keys must not be world-readable
perm="$(stat -c '%a' "$BASE/clients/executor/key.pem")"
[[ "$perm" == "400" ]] || { echo "FAIL: executor key world-readable mode $perm"; exit 1; }

echo "TA013.2 TLS proof PASS"
