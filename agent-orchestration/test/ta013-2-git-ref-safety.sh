#!/usr/bin/env bash
# TA013.2 Git target-ref safety regressions (lexical + resolve semantics).
# Does not require root. Exit 0 = PASS.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
VALIDATOR="${ROOT}/../deploy/ansible/roles/lewo_agent_orchestration/files/git_target_ref_validate.py"
if [[ ! -f "$VALIDATOR" ]]; then
  VALIDATOR="$(cd "$(dirname "$0")/../.." && pwd)/deploy/ansible/roles/lewo_agent_orchestration/files/git_target_ref_validate.py"
fi
[[ -f "$VALIDATOR" ]] || { echo "FAIL: validator missing at $VALIDATOR"; exit 1; }

pass=0
fail=0

expect_lexical_ok() {
  local ref="$1"
  if python3 "$VALIDATOR" --lexical-only --ref "$ref" >/dev/null; then
    echo "OK lexical accept: $ref"
    pass=$((pass + 1))
  else
    echo "FAIL lexical should accept: $ref"
    fail=$((fail + 1))
  fi
}

expect_lexical_reject() {
  local ref="$1"
  if python3 "$VALIDATOR" --lexical-only --ref "$ref" >/dev/null 2>&1; then
    echo "FAIL lexical should reject: $ref"
    fail=$((fail + 1))
  else
    echo "OK lexical reject: $ref"
    pass=$((pass + 1))
  fi
}

expect_lexical_ok "refs/heads/main"
expect_lexical_ok "refs/heads/release/v1"

expect_lexical_reject "refs/heads/../config"
expect_lexical_reject "refs/heads/../../config"
expect_lexical_reject "refs/heads//main"
expect_lexical_reject "refs/heads/./main"
expect_lexical_reject "refs/heads/main.lock"
expect_lexical_reject "refs/heads/foo/../main"
expect_lexical_reject "refs/heads/"

BASE="$(mktemp -d "${TMPDIR:-/tmp}/lewo-git-ref.XXXXXX")"
trap 'rm -rf "$BASE"' EXIT
REPO="$BASE/repo"
mkdir -p "$REPO"
git -C "$REPO" init --initial-branch=main >/dev/null
git -C "$REPO" config user.email "ref@example.invalid"
git -C "$REPO" config user.name "ref"
echo seed >"$REPO/seed.txt"
git -C "$REPO" add seed.txt
git -C "$REPO" commit -m seed >/dev/null
OID="$(git -C "$REPO" rev-parse HEAD)"

# Existing loose target -> accepted
PLAN="$(python3 "$VALIDATOR" --repository "$REPO" --ref refs/heads/main)"
echo "$PLAN" | python3 -c 'import json,sys; p=json.load(sys.stdin); assert p["mode"]=="loose"; assert p["create_loose_ref"] is False'
echo "OK existing loose target accepted"
pass=$((pass + 1))

# Packed-only -> accepted, no empty loose ref appears
git -C "$REPO" pack-refs --all
LOOSE="$REPO/.git/refs/heads/main"
[[ ! -e "$LOOSE" ]] || { echo "FAIL: expected pack-refs to remove loose main"; exit 1; }
PLAN="$(python3 "$VALIDATOR" --repository "$REPO" --ref refs/heads/main)"
echo "$PLAN" | python3 -c "import json,sys; p=json.load(sys.stdin); assert p['mode']=='packed_only'; assert p['oid']=='$OID'; assert p['create_loose_ref'] is False"
[[ ! -e "$LOOSE" ]] || { echo "FAIL: empty loose target ref was created"; exit 1; }
echo "OK packed-only target accepted without inventing loose ref"
pass=$((pass + 1))

# Restore loose for further cases
echo "$OID" >"$LOOSE"

# Missing target -> fail closed
if python3 "$VALIDATOR" --repository "$REPO" --ref refs/heads/missing-branch >/dev/null 2>&1; then
  echo "FAIL: missing target should fail closed"
  fail=$((fail + 1))
else
  echo "OK missing target fail closed"
  pass=$((pass + 1))
fi

# Symlink target -> fail closed
mv "$LOOSE" "$REPO/.git/refs/heads/main.real"
ln -s main.real "$LOOSE"
if python3 "$VALIDATOR" --repository "$REPO" --ref refs/heads/main >/dev/null 2>&1; then
  echo "FAIL: symlink target should fail closed"
  fail=$((fail + 1))
else
  echo "OK symlink target fail closed"
  pass=$((pass + 1))
fi
rm -f "$LOOSE"
mv "$REPO/.git/refs/heads/main.real" "$LOOSE"

# Invalid/corrupt target -> fail closed
echo "not-a-commit" >"$LOOSE"
if python3 "$VALIDATOR" --repository "$REPO" --ref refs/heads/main >/dev/null 2>&1; then
  echo "FAIL: corrupt target should fail closed"
  fail=$((fail + 1))
else
  echo "OK corrupt target fail closed"
  pass=$((pass + 1))
fi

# Packed-only + .git/refs symlink + missing heads -> reject; outside/heads stays absent
OUTSIDE_REFS="$BASE/outside-refs-empty"
mkdir -p "$OUTSIDE_REFS"
rm -rf "$REPO/.git/refs"
ln -s "$OUTSIDE_REFS" "$REPO/.git/refs"
if python3 "$VALIDATOR" --repository "$REPO" --ref refs/heads/main >/dev/null 2>&1; then
  echo "FAIL: packed-only with .git/refs symlink should fail closed"
  fail=$((fail + 1))
else
  echo "OK packed-only .git/refs symlink + missing heads rejected"
  pass=$((pass + 1))
fi
[[ ! -e "$OUTSIDE_REFS/heads" ]] || {
  echo "FAIL: outside/heads was created through refs symlink"
  fail=$((fail + 1))
  exit 1
}
echo "OK outside/heads remained absent"
pass=$((pass + 1))

# Restore real refs tree and re-pack so main stays packed-only for next cases
rm -f "$REPO/.git/refs"
mkdir -p "$REPO/.git/refs/heads"
git -C "$REPO" pack-refs --all
[[ ! -e "$LOOSE" ]] || { echo "FAIL: expected packed-only after restore"; exit 1; }

# Packed-only + .git/logs symlink + missing descendants -> reject
OUTSIDE_LOGS="$BASE/outside-logs-empty"
mkdir -p "$OUTSIDE_LOGS"
if [[ -e "$REPO/.git/logs" || -L "$REPO/.git/logs" ]]; then
  rm -rf "$REPO/.git/logs"
fi
ln -s "$OUTSIDE_LOGS" "$REPO/.git/logs"
if python3 "$VALIDATOR" --repository "$REPO" --ref refs/heads/main >/dev/null 2>&1; then
  echo "FAIL: packed-only with .git/logs symlink should fail closed"
  fail=$((fail + 1))
else
  echo "OK packed-only .git/logs symlink + missing descendants rejected"
  pass=$((pass + 1))
fi
[[ ! -e "$OUTSIDE_LOGS/refs/heads" ]] || {
  echo "FAIL: outside/refs/heads was created through logs symlink"
  fail=$((fail + 1))
  exit 1
}
echo "OK outside/refs/heads remained absent"
pass=$((pass + 1))

# Restore logs; keep packed-only main positive
rm -f "$REPO/.git/logs"
mkdir -p "$REPO/.git/logs/refs/heads"
PLAN="$(python3 "$VALIDATOR" --repository "$REPO" --ref refs/heads/main)"
echo "$PLAN" | python3 -c "import json,sys; p=json.load(sys.stdin); assert p['mode']=='packed_only'; assert p['oid']=='$OID'"
[[ ! -e "$LOOSE" ]] || { echo "FAIL: positive packed-only invented loose ref"; exit 1; }
echo "OK normal packed-only positive still accepted"
pass=$((pass + 1))

# Nested branch parent symlink even when final loose ref is absent
git -C "$REPO" branch release/v1 >/dev/null
git -C "$REPO" pack-refs --all
NESTED_LOOSE="$REPO/.git/refs/heads/release/v1"
[[ ! -e "$NESTED_LOOSE" ]] || { echo "FAIL: expected packed-only nested ref"; exit 1; }
OUTSIDE_RELEASE="$BASE/outside-release"
mkdir -p "$OUTSIDE_RELEASE"
rm -rf "$REPO/.git/refs/heads/release"
ln -s "$OUTSIDE_RELEASE" "$REPO/.git/refs/heads/release"
if python3 "$VALIDATOR" --repository "$REPO" --ref refs/heads/release/v1 >/dev/null 2>&1; then
  echo "FAIL: nested ancestor symlink should fail closed"
  fail=$((fail + 1))
else
  echo "OK nested-ref ancestor symlink rejected"
  pass=$((pass + 1))
fi
[[ ! -e "$OUTSIDE_RELEASE/v1" ]] || {
  echo "FAIL: outside nested leaf was created"
  fail=$((fail + 1))
  exit 1
}

# Confirm deploy tasks no longer create empty target refs; preflight owns validation
ROLE_TASKS="$(cd "$(dirname "$VALIDATOR")/.." && pwd)/tasks"
GIT_DAC="$ROLE_TASKS/git_dac.yml"
PREFLIGHT="$ROLE_TASKS/preflight.yml"
if grep -q 'Create empty target ref' "$GIT_DAC"; then
  echo "FAIL: git_dac.yml still creates empty target ref"
  fail=$((fail + 1))
else
  echo "OK git_dac.yml does not create empty target ref"
  pass=$((pass + 1))
fi
if grep -q 'Create empty target reflog' "$GIT_DAC"; then
  echo "FAIL: git_dac.yml still creates empty target reflog"
  fail=$((fail + 1))
else
  echo "OK git_dac.yml does not create empty target reflog"
  pass=$((pass + 1))
fi
if ! grep -q 'git_target_ref_validate' "$PREFLIGHT"; then
  echo "FAIL: preflight.yml must run git_target_ref_validate"
  fail=$((fail + 1))
else
  echo "OK preflight.yml runs target-ref validation"
  pass=$((pass + 1))
fi
if grep -q 'lewo-git-target-ref-validate' "$GIT_DAC"; then
  echo "FAIL: git_dac.yml still installs/runs libexec target-ref validator"
  fail=$((fail + 1))
else
  echo "OK git_dac.yml consumes preflight plan only"
  pass=$((pass + 1))
fi
if ! grep -q 'lewo_commit_target_ref_plan' "$GIT_DAC"; then
  echo "FAIL: git_dac.yml must consume lewo_commit_target_ref_plan"
  fail=$((fail + 1))
else
  echo "OK git_dac.yml requires preflight trusted plan"
  pass=$((pass + 1))
fi

echo "TA013.2 git-ref-safety: $pass passed, $fail failed"
[[ "$fail" -eq 0 ]]
