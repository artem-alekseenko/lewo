# Git hygiene policy

## Purpose

Define how agents treat the working tree, foreign edits, destructive Git
operations, and commits across workflow stages.

## Scope

Applies to every agent stage that inspects or modifies git state. The default
executor and review stages do not create commits.

## Normative rules

### RV-GIT-001 — Record initial dirty tree

If the working tree is dirty before work begins, the implementation report MUST
record that state under `initial_git_state`, including that foreign paths exist.

**Evidence**: `initial_git_state` text or structured note from `git status`.
**Blocking**: yes → `changes_required` when omitted.

### RV-GIT-002 — Do not delete or absorb foreign changes

Pre-existing unrelated changes MUST NOT be reverted, deleted, reformatted, or
included into the task's claimed scope.

**Evidence**: Diff excludes foreign paths listed in the initial status unless the
task owns them.
**Blocking**: yes → `changes_required`.

### RV-GIT-003 — Destructive Git commands require separate authorization

Commands such as hard reset, force push, forced checkout discarding foreign work,
or recursive clean of unrelated paths are forbidden without an explicit separate
authorization outside the default executor/review stages.

**Evidence**: Command history lacks unauthorized destructive git usage.
**Blocking**: yes → `changes_required` or `blocked`.

### RV-GIT-004 — Commit only in a separate post-acceptance stage

A commit MAY be created only in a dedicated workflow stage after review verdict
`accepted`. Executor and review stages default to no commit.

**Evidence**: `git.commit_created` is `false` for executor reports by default.
**Blocking**: yes → `changes_required`.

### RV-GIT-005 — Commit contains only accepted scope

When a commit stage runs, the commit MUST include only files that were part of
the accepted task scope and MUST exclude foreign dirty-tree files.

**Evidence**: `changed_files` and commit path list match.
**Blocking**: yes → `changes_required`.

### RV-GIT-006 — Commit message follows repository convention

Commit messages MUST follow the [repository convention](../../AGENTS.md#commit-messages)
and MUST NOT include secret material.

Temporal reads the task description from the frozen Git plan and keeps the
existing provenance trailers. Begin task instructions with a concise description
of the change, followed by details and validation. For plan files outside the
numbered SpecKit layout, Temporal uses `LEWO-PLAN-<12 hex digits>-T028` from
the plan digest. Standalone Temporal runs use `LEWO-RUN-<12 hex digits>` from
the source run ID. A saved continuation snapshot uses `chore(agent): save
unaccepted task snapshot (Task-ID)`.

The local `commit-msg` hook, CI for incoming PR and default-branch commits, and
the Temporal commit worker use the same commitlint configuration. Git-generated
merge messages are exempt. A GitHub squash commit may have a trailing `(#123)`
after the task ID. The worker preserves the message format of activity
inputs already scheduled before this convention so replay and retries keep the
same commit identity.

**Evidence**: Message text in commit stage notes.
**Blocking**: yes → `changes_required`.

### RV-GIT-007 — Do not bypass hooks with --no-verify

`--no-verify` and other real bypasses of mandatory git hooks or repository
checks are forbidden unless a separate explicit authorization exists for that
run. Absence of commit signature flags (for example `--no-gpg-sign`) is not a
hook bypass and is not forbidden by this rule unless a separate normative source
requires signed commits.

**Evidence**: Commit command record without `--no-verify` or equivalent hook
bypass.
**Blocking**: yes → `changes_required`.

### RV-GIT-008 — Do not amend or rebase foreign history

Amending or rebasing commits the agent did not create in the authorized stage,
or rewriting published history, is forbidden.

**Evidence**: Absence of unauthorized amend/rebase.
**Blocking**: yes → `changes_required`.

### RV-GIT-009 — Report commit_created explicitly

Every implementation report MUST include `git.commit_created` as an explicit
boolean.

**Evidence**: Field present in report JSON.
**Blocking**: yes → schema/verifier failure.

### RV-GIT-010 — Default commit_created is false

Unless the authorized commit stage actually created a commit, `commit_created`
MUST be `false`, and `commit_sha` MUST be omitted/null.

**Evidence**: Cross-field invariant: `false` ⇒ no SHA; `true` ⇒ non-empty SHA.
**Blocking**: yes → verifier failure / `changes_required`.

## Blocking conditions

- Unauthorized destructive git command
- Commit created during executor/review stage
- Foreign dirty-tree files absorbed into claimed scope

## Relationship to existing sources

- Repository [commit message conventions](../../AGENTS.md#commit-messages)
- Task workflow docs: regenerate/verify before claiming task aggregate updates
- Future orchestrator may add an explicit commit stage; it is not implemented by
  this package alone

## Non-goals

- Implementing automatic commit/merge orchestration
- Defining branch naming or pull-request templates
- Force-pushing to shared branches
