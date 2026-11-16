# Testing and validation policy

## Purpose

Define how required validation commands are selected, evidenced, and interpreted
for a task. This policy does not hardcode one global command matrix for every
task.

## Scope

Applies to executor command selection/reporting and reviewer evaluation of test
and validation evidence.

## Command selection mechanism

Required commands are the union of:

1. commands or exact test filters named in the assigned task text;
2. the phase **Checkpoint** commands when the task claims phase completion;
3. quickstart sections cited by the task (`refs: quickstart §…`);
4. repository tooling gates implied by edited artifact families (see examples).

Optional broader suites MAY be run for confidence but MUST NOT replace a more
specific required gate named by the task or checkpoint.

### Validator authority (orchestrated runs)

In Temporal runs the validator, not the executor, selects and executes the
required gates: the task's `(validation: …)` checks plus every gate of each
touched area (`web/` → web typecheck, unit and build; `backend/` → Cargo
family; `agent-orchestration/` → orchestrator unit tests; always
`git diff --check`). The validator report is the required command evidence.
Executor-run commands are descriptive only. A gate the reviewer believes is
missing is a `gate_gap:` residual risk (RV-REVIEW-019), not a correction.

### Example repository gates (not a universal matrix)

| When the task touches… | Example authoritative commands |
| --- | --- |
| Task fragments / `tasks.md` | `python3 scripts/tasks/generate-language-profile-onboarding-tasks.py --check`; `python3 scripts/tasks/verify-language-profile-onboarding-tasks.py` |
| TypeSpec / contracts | `bash scripts/contracts/verify-generated.sh`; consumer suites named by quickstart §1 |
| Rust sources in scope | task-named `cargo test …` filters; often also `cargo fmt --all -- --check` and `cargo clippy …` when the task/phase requires them |
| Web sources in scope | task-named `npm run … --prefix web` scripts |
| Any textual change | `git diff --check` as a minimum repository hygiene gate |
| Policy package (`.agent/`) | `python3 scripts/verify-agent-policies.py`; `python3 -m unittest scripts.tests.test_verify_agent_policies` |

## Normative rules

### RV-TEST-001 — Derive required commands from task and tooling

The executor MUST derive the required command set using the selection mechanism
above and list each required command in the implementation report.

**Evidence**: `commands` includes every required gate with status. In
orchestrated runs the validator report satisfies this rule.
**Blocking**: yes → `changes_required` if omitted while runnable; `blocked` if
environment prevents a required gate.

### RV-TEST-002 — Point tests do not replace required regression suites

A narrowly targeted new test MUST NOT substitute for a task- or
checkpoint-required regression suite or exact filter family.

**Evidence**: Required suite/filter commands present, not only ad-hoc binaries.
**Blocking**: yes → `changes_required`.

### RV-TEST-003 — Command evidence triad

For every required command, the report MUST include the exact command string,
process `exit_code` when executed, and `output_ref` pointing to stored
stdout/stderr or an equivalent durable log path.

**Evidence**: `commands[]` fields populated; `not_run` may use `exit_code: null`
with an explanatory note.
**Blocking**: yes → `changes_required`.

### RV-TEST-004 — Required command evidence for pass claims

An agent MUST NOT claim a command passed if the implementation report lacks the
command string, integer `exit_code`, and `output_ref` for that run.

**Evidence**: status `passed` implies `exit_code: 0` and non-empty `output_ref`.
**Blocking**: yes → `changes_required`.

### RV-TEST-005 — git diff --check minimum gate

Unless the task is documentation-only with no textual diff, the executor MUST
run `git diff --check` on the resulting changes and record the result.

**Evidence**: Command entry for `git diff --check`.
**Blocking**: yes → `changes_required`.

### RV-TEST-006 — Scope-appropriate quality gates

Formatter, linter, compiler, unit, integration, and contract checks MUST be run
according to the touched scope and task/phase requirements. Unused gates for
untouched subsystems are not required solely by this policy.

**Evidence**: Commands match edited families per selection mechanism.
**Blocking**: yes → `changes_required` when a selected gate failed. A gate that
the validator did not select is a `gate_gap:` residual risk, not blocking.

### RV-TEST-007 — Environment failure is not a green test

Toolchain missing, Docker unavailable, auth to a required service failing, or
similar environment errors MUST be recorded as `failed` or lead to report
`blocked`. They MUST NOT be reported as `passed`.

**Evidence**: Non-zero exit or `blocked` with blocker text.
**Blocking**: yes → `blocked` when not an implementation defect; otherwise
`changes_required`.

### RV-TEST-008 — Unable to run required gate yields blocked

If a required gate cannot be executed and the inability is not caused by the
implementation under test, the implementation report status MUST be `blocked`.

**Evidence**: `status: blocked` and `blockers` entry.
**Blocking**: yes → `blocked`.

### RV-TEST-009 — Flaky and retry behavior must be visible

Retries, reruns, and flaky attribution MUST be described in `commands[].notes`
or `deviations`. Silent reruns are forbidden.

**Evidence**: Notes list prior failures and retry count.
**Blocking**: yes → `changes_required`.

### RV-TEST-010 — Do not hide the first failed run

A later successful run MUST NOT erase the record of an earlier failed required
command in the same work session. Both runs remain in `commands` or the failure
is summarized with exit code in `notes`/`deviations`.

**Evidence**: Failed attempt retained.
**Blocking**: yes → `changes_required`.

### RV-TEST-011 — Skipped, ignored, and filtered-out tests stay visible

If tests are skipped, ignored, or excluded by filter, the report MUST note that
visibility fact when it affects the claimed evidence surface.

**Evidence**: Notes or deviation entries.
**Blocking**: yes → `changes_required` when concealment affects acceptance.

### RV-TEST-012 — Test changes must match acceptance criteria

Edits to tests MUST be justified by the task acceptance criteria or an explicit
normative change. Opportunistic deletion of coverage is forbidden.

**Evidence**: `requirement_mapping` entries for test files.
**Blocking**: yes → `changes_required`.

### RV-TEST-013 — Defect fixes require negative or regression coverage

When the task fixes a discovered defect, the change set MUST add or extend a
negative or regression test that fails without the fix, unless a cited normative
source explains why such a test cannot exist.

**Evidence**: New/updated test path in `changed_files` and mapping.
**Blocking**: yes → `changes_required`.

## Blocking conditions

- Required command `failed` or `not_run` while claiming completion
- Green status claimed for environment/tooling failure
- Regression suite replaced by an ad-hoc subset without task authority

## Relationship to existing sources

- Constitution XI: testing is part of the feature
- `quickstart.md`: validation entry points and evidence expectations
- Phase checkpoints: exact command gates for phase completion
- `deploy/scripts/verify-quickstart-filters.sh`: authoritative filter discovery/run
  utility when tasks cite it

## Non-goals

- Mandating one identical command list for every task
- Replacing CI workflow authoring (Phase 24 tasks)
- Defining product acceptance criteria themselves
