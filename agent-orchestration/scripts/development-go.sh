#!/usr/bin/env bash
# Start a development campaign for the checked-out feature branch in one step.
#
# Usage: development-go.sh <feature-branch> [extra preflight/start flags...]
#   e.g. development-go.sh 006-isolated-test-stand --max-tasks-per-run 3
#
# Steps: branch/clean-tree check, model profile print, runtime freshness
# (restarts the runtime in the background when stale or absent), preflight,
# adopt (baseline present) or start, executionBaseRevision check (cancels the
# campaign on mismatch). Prints the workflow id and the watch command.
set -euo pipefail

die() { printf 'development-go: %s\n' "$*" >&2; exit 1; }

[ $# -ge 1 ] || die "usage: development-go.sh <feature-branch> [flags...]"
feature=$1
shift

repo=$(git rev-parse --show-toplevel)
cd "$repo"

node_dir=${LEWO_NODE_DIR:-${NVM_DIR:-$HOME/.nvm}/versions/node/v$(tr -d '[:space:]' < "$repo/.nvmrc")/bin}
if [ -d "$node_dir" ]; then
  export PATH="$node_dir:$PATH"
fi

branch=$(git symbolic-ref --short HEAD)
[ "$branch" = "$feature" ] || die "checked-out branch is $branch, expected $feature"
[ -z "$(git status --porcelain)" ] || die "working tree is not clean; commit or stash first"

tasks="specs/$feature/tasks.md"
baseline="specs/$feature/development-baseline.json"
[ -f "$tasks" ] || die "missing $tasks"

export LEWO_COMMIT_TARGET_REF="refs/heads/$feature"
head=$(git rev-parse HEAD)
policy_flags=(--orchestration-policy-version 2.0.0 --policy-version 1.0.0)
plan_flags=(--repository-key lewo --plan-source-revision "$head" --source-plan-locator "$tasks")
adopt_baseline=false
if [ -f "$baseline" ] && ! jq -es '. == [{"schemaVersion":"development-completion-baseline/1", "completedSourceTaskIds":[]}]' "$baseline" >/dev/null; then
  adopt_baseline=true
  plan_flags+=(--baseline-source-locator "$baseline")
fi

ao() { npm --prefix agent-orchestration run -s "$@"; }

echo "== feature $feature @ ${head:0:12} -> $LEWO_COMMIT_TARGET_REF"
echo "== model profile"
ao development:models -- show

state_dir=${LEWO_STORAGE_ROOT:-$HOME/.local/share/lewo-agent-orchestration}/runtime
mkdir -p "$state_dir"

start_runtime() {
  echo "== restarting runtime"
  ao development:runtime:down >/dev/null 2>&1 || true
  ao build >/dev/null
  local log
  log="$state_dir/runtime-$(date +%Y%m%dT%H%M%S).log"
  nohup npm --prefix agent-orchestration run -s development:runtime >"$log" 2>&1 &
  # The runtime reads LEWO_COMMIT_TARGET_REF once at start; remember it.
  printf '%s\n' "$LEWO_COMMIT_TARGET_REF" >"$state_dir/target-ref"
  echo "   runtime log: $log"
  for _ in $(seq 1 120); do
    sleep 5
    if [ "$(ao development:runtime:status 2>/dev/null | jq -r '.freshness // empty')" = "running_current" ]; then
      echo "   runtime ready"
      return 0
    fi
  done
  die "runtime did not become ready; see $log"
}

run_preflight() {
  ao development:preflight -- "${plan_flags[@]}" "$@"
}

echo "== task size check (warning only)"
python3 - "$tasks" <<'PY'
import re, sys
for line in open(sys.argv[1], encoding="utf-8"):
    m = re.match(r"- \[ \] (T\d+)\s+(.*)", line.strip())
    if not m:
        continue
    text = re.sub(r"\((validation|depends|refs):[^)]*\)", "", m.group(2)).strip()
    if len(text) > 450:
        print(f"   WARNING {m.group(1)}: {len(text)} chars; consider splitting it into smaller tasks")
    if "(validation:" not in m.group(2):
        print(f"   WARNING {m.group(1)}: no (validation: ...) declaration")
PY

# A runtime started for another feature would commit to that feature's branch.
if [ "$(cat "$state_dir/target-ref" 2>/dev/null)" != "$LEWO_COMMIT_TARGET_REF" ]; then
  start_runtime
fi

echo "== preflight"
if ! preflight_out=$(run_preflight "$@" 2>&1); then
  if printf '%s' "$preflight_out" | grep -q 'development_runtime_freshness\|freshness'; then
    start_runtime
    preflight_out=$(run_preflight "$@" 2>&1) || { printf '%s\n' "$preflight_out"; die "preflight failed"; }
  else
    printf '%s\n' "$preflight_out"
    die "preflight failed"
  fi
fi
printf '%s\n' "$preflight_out" | tail -n 5

echo "== starting campaign"
if [ "$adopt_baseline" = true ]; then
  start_out=$(ao development:adopt -- "${plan_flags[@]}" "${policy_flags[@]}" "$@")
else
  start_out=$(ao development:start -- --repository-key lewo --plan-source-revision "$head" \
    --source-plan-locator "$tasks" "${policy_flags[@]}" "$@")
fi
workflow_id=$(printf '%s' "$start_out" | jq -r '.workflowId // empty')
base=$(printf '%s' "$start_out" | jq -r '.executionBaseRevision // empty')
if [ -z "$workflow_id" ]; then
  printf '%s\n' "$start_out"
  die "campaign did not start"
fi
if [ "$base" != "$head" ]; then
  temporal workflow cancel --address "${TEMPORAL_ADDRESS:-127.0.0.1:7233}" \
    --namespace "${TEMPORAL_NAMESPACE:-lewo-agent-dev}" --workflow-id "$workflow_id" >/dev/null || true
  die "executionBaseRevision $base != feature tip $head; campaign cancelled"
fi

echo "== started"
echo "workflowId: $workflow_id"
echo "executionBaseRevision: $base"
echo "watch: npm --prefix agent-orchestration run -s development:watch -- $workflow_id"
