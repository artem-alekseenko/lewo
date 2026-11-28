#!/bin/sh
set -eu

repo=$(git -C "$(dirname -- "$0")" rev-parse --show-toplevel)
hooks=$repo/.githooks
configured=$(git -C "$repo" config --get core.hooksPath || true)
if [ "$configured" = "$hooks" ]; then
  exit 0
fi
if [ -n "$configured" ]; then
  printf 'Existing core.hooksPath is %s. Add %s/commit-msg to those hooks.\n' "$configured" "$hooks" >&2
  exit 1
fi

default_hooks=$(git -C "$repo" rev-parse --path-format=absolute --git-common-dir)/hooks
for hook in "$default_hooks"/*; do
  case "$hook" in *.sample) continue ;; esac
  if [ -f "$hook" ] && [ -x "$hook" ]; then
    printf 'Existing hook %s is active. Add %s/commit-msg to your hooks.\n' "$hook" "$hooks" >&2
    exit 1
  fi
done

# Linked worktrees also use these hooks, even when they check out older commits.
git -C "$repo" config --local core.hooksPath "$hooks"
