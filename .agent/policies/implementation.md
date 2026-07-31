# Implementation (executor) policy

## Purpose

Constrain the executor agent that implements one assigned task and emits a
structured implementation report.

## Scope

Applies to the executor stage only: reading the task, editing the working tree,
running validation commands, and writing the implementation report. Does not
authorize review fixes, commits, or starting the next task.

## Normative rules

### RV-IMPL-001 — Study task, dependencies, refs, and invariants first

Before editing, the executor MUST read the assigned task text, its `depends`
list, cited refs (spec/ADR/contract/data-model/quickstart as named), and any
invariants those refs mark as affected.

**Evidence**: `summary` or `requirement_mapping` cites the task ID and the refs
actually used.
**Blocking**: yes → `changes_required`.

### RV-IMPL-002 — Record initial git status

Before edits, the executor MUST capture `git status` (short) and record whether
the tree was clean or already dirty, including paths not owned by the task.

**Evidence**: `initial_git_state` in the implementation report.
**Blocking**: yes → `changes_required`.

### RV-IMPL-003 — Minimal coherent diff

The executor MUST produce the smallest coherent change set that satisfies the
task acceptance criteria and does not leave the repository in a knowingly broken
intermediate state for that task's declared scope.

**Evidence**: `changed_files` limited to task-justified paths.
**Blocking**: yes → `changes_required`.

### RV-IMPL-004 — Do not modify neighboring tasks

The executor MUST NOT edit other task definitions, checkboxes, or status rows
except where the assigned task explicitly requires a documented status update
for itself after acceptance criteria are met.

**Evidence**: Diff excludes unrelated `Txxx` text and status tables.
**Blocking**: yes → `changes_required`.

### RV-IMPL-005 — Do not mark task complete before acceptance criteria pass

Task checkbox/status transitions to completed are forbidden until every stated
acceptance criterion for the assigned task has evidence of success.

**Evidence**: Command records and requirement mapping cover each acceptance
criterion before any status flip; otherwise status remains unchanged.
**Blocking**: yes → `changes_required`.

### RV-IMPL-006 — Do not hand-edit generated aggregates

Files marked generated (including `tasks.generated.md` and
`contracts/generated/**`) MUST NOT be edited as ordinary source.

**Evidence**: Diff for generated paths is absent, or produced only via
RV-IMPL-007.
**Blocking**: yes → `changes_required`.

### RV-IMPL-007 — Update generated files only through authoritative generators

When generation is required, the executor MUST run the repository's
authoritative generator/verification script for that artifact family and keep
the resulting tree.

**Evidence**: `generated_artifacts` lists generator command(s) with
`passed`/`failed` status and `output_ref`.
**Blocking**: yes → `changes_required`.

### RV-IMPL-008 — Do not conceal deviations or failed commands

Failed commands, skipped gates, and intentional deviations MUST appear in the
report. Omitting a failed run or rewriting history to show only the last green
run is forbidden.

**Evidence**: `commands` and `deviations` include unsuccessful attempts with
non-zero `exit_code` or explicit notes.
**Blocking**: yes → `changes_required`.

### RV-IMPL-009 — Do not claim unrun checks

A command MAY be marked `passed` only after it was executed in this work session
(or an explicitly referenced reused evidence artifact authorized by the task).
`not_run` MUST be used when a listed check was not executed.

**Evidence**: `commands[].status` and `exit_code` consistency.
**Blocking**: yes → `changes_required`.

### RV-IMPL-010 — Do not weaken tests to obtain green results

Deleting assertions, narrowing filters to hide failures, marking failing tests
ignored, or otherwise reducing coverage to force a green command is forbidden
unless the assigned task explicitly requires that test change and cites the
normative reason.

**Evidence**: Test diff reviewed against acceptance criteria; no unexplained
assertion removal.
**Blocking**: yes → `changes_required`.

### RV-IMPL-011 — Preserve negative and regression coverage

Negative cases and regression tests that protect existing invariants MUST NOT be
removed or bypassed without an explicit task requirement citing the normative
change that retires them.

**Evidence**: Diff and `requirement_mapping` for any test removal.
**Blocking**: yes → `changes_required`.

### RV-IMPL-012 — No commit in the implementation stage

The executor MUST NOT create a git commit. `git.commit_created` MUST be `false`
unless a separately authorized commit stage (outside this executor stage) ran
after `accepted`.

**Evidence**: `git.commit_created` default `false`; no new commit SHA from the
executor stage.
**Blocking**: yes → `changes_required`.

### RV-IMPL-013 — Stop after the current task

When the assigned task's implementation and required local validation are done,
or when blocked, the executor MUST stop. It MUST NOT continue into the next task.

**Evidence**: Single `task_id`; summary states completion or blockage only for
that task.
**Blocking**: yes → `changes_required`.

### RV-IMPL-014 — Emit a structured implementation report

The executor MUST emit a JSON implementation report conforming to
`.agent/schemas/implementation-report.schema.json` and the cross-field
invariants enforced by `scripts/verify-agent-policies.py`.

**Evidence**: Report file validates structurally and semantically.
**Blocking**: yes → `changes_required` (or `blocked` when the report cannot be
completed due to external blockage, with `status: blocked`).

## Blocking conditions

- Prerequisites from `depends` incomplete
- Initial dirty tree includes conflicting foreign edits to the same paths
- Required generator or validation environment unavailable (report `blocked`)
- Acceptance criteria cannot be mapped to evidence

## Relationship to existing sources

- `tasks.md` + phase fragments: assigned work and acceptance conditions
- `tasks/README.md`: regenerate/verify workflow for task aggregates
- `IMPLEMENTATION.md`: operational implementation entry point
- Constitution XI and quickstart: testing expectations the executor must evidence

## Non-goals

- Performing independent review
- Creating commits, PRs, or merges
- Changing CI/CD, Ansible, or deployment topology unless the assigned task
  explicitly names those paths
- Redefining product requirements
