#!/usr/bin/env bash
# Disposable DAC/ACL proof for TA013.2 (capability ACLs + Git read/write DAC).
# Requires root + setfacl. Otherwise exits 77 (UNEXECUTED).
set -euo pipefail

if [[ "${EUID}" -ne 0 ]]; then
  echo "TA013.2 DAC proof UNEXECUTED: root required"
  exit 77
fi
if ! command -v setfacl >/dev/null || ! command -v getfacl >/dev/null; then
  echo "TA013.2 DAC proof UNEXECUTED: setfacl/getfacl unavailable"
  exit 77
fi

BASE="$(mktemp -d "${TMPDIR:-/var/tmp}/lewo-dac.XXXXXX")"
# Traverse-only on the disposable root so role-owned children are reachable.
chmod 0711 "$BASE"
USERS=(lewo-workspace lewo-executor lewo-validation lewo-report-validator lewo-commit)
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

# --- Capability DAC (existing model) ---
install -d -o lewo-workspace -g lewo-workspace -m 0700 "$BASE/artifacts.workspace"
install -d -o lewo-workspace -g lewo-workspace -m 0710 "$BASE/workspaces"
install -d -o lewo-workspace -g lewo-workspace -m 0700 "$BASE/idempotency.workspace"
install -d -o lewo-executor -g lewo-executor -m 0700 "$BASE/idempotency.executor"

setfacl -m u:lewo-report-validator:rX,d:u:lewo-report-validator:rX,m::rX,d:m::rX "$BASE/artifacts.workspace"
setfacl -m u:lewo-executor:rwx,d:u:lewo-executor:rwx,m::rwx,d:m::rwx "$BASE/workspaces"
setfacl -m u:lewo-validation:rwx,d:u:lewo-validation:rwx,m::rwx,d:m::rwx "$BASE/workspaces"

runuser -u lewo-workspace -- bash -ec "mkdir -p '$BASE/artifacts.workspace/runs/scope' && echo immutable > '$BASE/artifacts.workspace/runs/scope/artifact.txt'"
runuser -u lewo-report-validator -- bash -ec "test -r '$BASE/artifacts.workspace/runs/scope/artifact.txt' && cat '$BASE/artifacts.workspace/runs/scope/artifact.txt' | grep -qx immutable"

if runuser -u lewo-commit -- bash -ec "cat '$BASE/artifacts.workspace/runs/scope/artifact.txt'" 2>/dev/null; then
  echo "FAIL: unauthorized role read artifact"
  exit 1
fi

runuser -u lewo-executor -- bash -ec "mkdir -p '$BASE/workspaces/wt1' && echo x > '$BASE/workspaces/wt1/file'"
runuser -u lewo-validation -- bash -ec "echo z > '$BASE/workspaces/wt1/file'"

if runuser -u lewo-executor -- bash -ec "touch '$BASE/idempotency.workspace/x'" 2>/dev/null; then
  echo "FAIL: executor wrote foreign idempotency tree"
  exit 1
fi
if runuser -u lewo-workspace -- bash -ec "touch '$BASE/idempotency.executor/x'" 2>/dev/null; then
  echo "FAIL: workspace wrote foreign idempotency tree"
  exit 1
fi

# --- Git common read DAC + commit write / non-commit create deny ---
REPO="$BASE/repo"
mkdir -p "$REPO"
# Allow non-root Git workers to use this disposable repo without safe.directory friction.
git config --system --add safe.directory '*' 2>/dev/null || \
  git config --global --add safe.directory '*'
git -C "$REPO" init --initial-branch=main >/dev/null
git -C "$REPO" config user.email "dac@example.invalid"
git -C "$REPO" config user.name "DAC"
echo seed > "$REPO/seed.txt"
git -C "$REPO" add seed.txt
git -C "$REPO" commit -m seed >/dev/null

# Production-like 0750 on Git metadata
chmod 0750 "$REPO" "$REPO/.git" "$REPO/.git/objects" "$REPO/.git/refs" "$REPO/.git/logs"
mkdir -p "$REPO/.git/refs/heads" "$REPO/.git/logs/refs/heads" "$REPO/.git/objects/info" "$REPO/.git/objects/pack"
chmod 1750 "$REPO/.git/refs/heads" "$REPO/.git/logs/refs/heads"

READERS=(lewo-workspace lewo-executor lewo-validation lewo-commit)
for u in "${READERS[@]}"; do
  setfacl -m "u:${u}:rX,m::rX" "$REPO" "$REPO/.git" "$REPO/.git/HEAD" "$REPO/.git/config"
  setfacl -R -m "u:${u}:rX,d:u:${u}:rX,m::rX,d:m::rX" \
    "$REPO/.git/objects" "$REPO/.git/refs" "$REPO/.git/logs"
done

setfacl -R -m "u:lewo-commit:rwx,d:u:lewo-commit:rwx,m::rwx,d:m::rwx" "$REPO/.git/objects"
setfacl -m "u:lewo-commit:rwx,d:u:lewo-commit:rwx,m::rwx,d:m::rwx" \
  "$REPO/.git/refs/heads" "$REPO/.git/logs/refs/heads"
setfacl -m "u:lewo-commit:rw,m::rw" "$REPO/.git/refs/heads/main" "$REPO/.git/logs/refs/heads/main"

# Existing object readable by measurement roles
OBJ="$(git -C "$REPO" rev-parse HEAD)"
OBJ_PATH="$REPO/.git/objects/${OBJ:0:2}/${OBJ:2}"
for u in lewo-workspace lewo-executor lewo-validation; do
  runuser -u "$u" -- bash -ec "test -r '$OBJ_PATH'"
done

# Commit can write a new object; readers can read it via default ACL
NEW_BLOB_CONTENT="new-object-from-commit"
BLOB_OID="$(runuser -u lewo-commit -- bash -ec "cd '$REPO' && echo -n '$NEW_BLOB_CONTENT' | git hash-object -w --stdin")"
NEW_PATH="$REPO/.git/objects/${BLOB_OID:0:2}/${BLOB_OID:2}"
[[ -f "$NEW_PATH" ]] || { echo "FAIL: commit did not create object"; exit 1; }
for u in lewo-workspace lewo-executor lewo-validation; do
  runuser -u "$u" -- bash -ec "test -r '$NEW_PATH'"
done

# Non-commit roles cannot create common objects
for u in lewo-workspace lewo-executor lewo-validation; do
  if runuser -u "$u" -- bash -ec "cd '$REPO' && echo evil | git hash-object -w --stdin" 2>/dev/null; then
    echo "FAIL: $u created common object"
    exit 1
  fi
done

# Prepare two real commits as root BEFORE chowning the target ref (container
# root may lack CAP_DAC_OVERRIDE and cannot append to lewo-commit-owned reflogs).
OLD_COMMIT="$(git -C "$REPO" rev-parse HEAD)"
echo next > "$REPO/seed.txt"
git -C "$REPO" add seed.txt
git -C "$REPO" -c user.email=dac@example.invalid -c user.name=DAC commit -m next >/dev/null
NEW_COMMIT="$(git -C "$REPO" rev-parse HEAD)"
git -C "$REPO" update-ref refs/heads/main "$OLD_COMMIT"
# Detach HEAD so update-ref of refs/heads/main does not require HEAD.lock
# (production commit Worker uses update-ref CAS without a checked-out worktree).
git -C "$REPO" update-ref --no-deref HEAD "$OLD_COMMIT"

# Target ref owned by commit so Git lock-rename works under sticky bit;
# unrelated root-owned sibling refs cannot be replaced (sticky bit).
chown lewo-commit:lewo-commit "$REPO/.git/refs/heads/main" "$REPO/.git/logs/refs/heads/main"
chmod 0644 "$REPO/.git/refs/heads/main" "$REPO/.git/logs/refs/heads/main"
echo "$OLD_COMMIT" > "$REPO/.git/refs/heads/other"
chown root:root "$REPO/.git/refs/heads/other"
chmod 0444 "$REPO/.git/refs/heads/other"
# packed-refs must remain non-writable for lewo-commit
touch "$REPO/.git/packed-refs"
chown root:root "$REPO/.git/packed-refs"
chmod 0444 "$REPO/.git/packed-refs"
setfacl -R -m "u:lewo-commit:rwx,d:u:lewo-commit:rwx,m::rwx,d:m::rwx" "$REPO/.git/objects"
for u in "${READERS[@]}"; do
  setfacl -R -m "u:${u}:rX,d:u:${u}:rX,m::rX,d:m::rX" "$REPO/.git/objects"
done
setfacl -m "u:lewo-commit:rwx,m::rwx" "$REPO/.git/refs/heads" "$REPO/.git/logs/refs/heads"
setfacl -m "u:lewo-commit:rw,m::rw" "$REPO/.git/refs/heads/main" "$REPO/.git/logs/refs/heads/main"

# Existing root-owned sibling: overwrite denied
if runuser -u lewo-commit -- bash -ec "echo deadbeef > '$REPO/.git/refs/heads/other'" 2>/dev/null; then
  echo "FAIL: commit mutated unrelated refs/heads/other"
  exit 1
fi
# Existing root-owned sibling: unlink denied (sticky bit)
if runuser -u lewo-commit -- bash -ec "rm -f '$REPO/.git/refs/heads/other'" 2>/dev/null; then
  echo "FAIL: commit unlinked unrelated refs/heads/other"
  exit 1
fi
# Existing root-owned sibling: rename-replace denied (sticky bit)
if runuser -u lewo-commit -- bash -ec "
  echo '$OLD_COMMIT' > '$REPO/.git/refs/heads/tmp-sibling' &&
  mv -f '$REPO/.git/refs/heads/tmp-sibling' '$REPO/.git/refs/heads/other'
" 2>/dev/null; then
  echo "FAIL: commit rename-replaced unrelated refs/heads/other"
  exit 1
fi
rm -f "$REPO/.git/refs/heads/tmp-sibling" 2>/dev/null || true
[[ -f "$REPO/.git/refs/heads/other" ]] || {
  echo "FAIL: sibling other disappeared"
  exit 1
}
# packed-refs is not writable
if runuser -u lewo-commit -- bash -ec "echo evil >> '$REPO/.git/packed-refs'" 2>/dev/null; then
  echo "FAIL: commit wrote packed-refs"
  exit 1
fi

# Prove lock adjacency (Git creates <ref>.lock beside the ref).
runuser -u lewo-commit -- bash -ec "touch '$REPO/.git/refs/heads/main.lock' && rm -f '$REPO/.git/refs/heads/main.lock'"

# POSIX-DAC residual: creation of a NEW sibling inside the writable leaf is
# unavoidable given Git lock-file semantics. Do NOT label this as OS-denied.
# Application authority (TA012 exact targetRef / CommitExecutionAuthorityV1)
# supplies the security invariant against arbitrary sibling creation.
runuser -u lewo-commit -- bash -ec "echo '$OLD_COMMIT' > '$REPO/.git/refs/heads/new-sibling-residual'"
[[ -f "$REPO/.git/refs/heads/new-sibling-residual" ]] || {
  echo "FAIL: expected POSIX residual new-sibling creation to succeed"
  exit 1
}
rm -f "$REPO/.git/refs/heads/new-sibling-residual"
echo "NOTE: new-sibling creation inside writable leaf is POSIX-DAC residual (not OS-denied)"

runuser -u lewo-commit -- bash -ec "cd '$REPO' && git update-ref refs/heads/main '$NEW_COMMIT' '$OLD_COMMIT'"
[[ "$(git -C "$REPO" rev-parse refs/heads/main)" == "$NEW_COMMIT" ]] || {
  echo "FAIL: target ref CAS did not advance"
  exit 1
}

echo "TA013.2 DAC proof PASS"
