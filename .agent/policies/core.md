# Core agent governance

## Purpose

Define the governance boundary for every executor and reviewer agent that operates
on this repository. This file establishes source authority, scope discipline,
evidence rules, and the separated implementation-status and review-verdict models
shared by all specialized policies.

## Scope

Applies to every agent stage that reads requirements, edits the working tree,
runs validation, or emits an implementation report or review result under the
`.agent/` policy package.

## Normative rules

### RV-CORE-001 — Normative sources remain authoritative

Constitution (`.specify/memory/constitution.md`), accepted feature ADRs, and
feature artifacts with product/architecture authority (`spec.md`, `plan.md`,
`research.md`, `data-model.md`, editable task fragments, and TypeSpec source)
remain the normative product and architecture sources.

Operational documents such as `quickstart.md` and `IMPLEMENTATION.md` are
validation/process entry points. They MUST NOT be treated as product-requirement
authority.

**Evidence**: Citations in reports name the concrete normative path or ADR ID.
**Blocking**: yes. Verdict on violation: `blocked` when conflict prevents safe
continuation; otherwise `changes_required`.

### RV-CORE-002 — Policy package cannot redefine product requirements

`.agent/` policies operationalize process, evidence, and review criteria. They
MUST NOT invent, replace, or weaken product requirements stated in constitution,
ADR, or feature artifacts.

**Evidence**: Diff and report claims map to an existing normative source or an
explicit task acceptance condition.
**Blocking**: yes → `changes_required` (or `blocked` if the agent attempted to
resolve a product question by policy alone).

### RV-CORE-003 — Conflicts among normative sources are not resolved by guesswork

When constitution, ADR, spec, plan, data-model, contracts, or task text conflict
on a material requirement, the agent MUST NOT invent a reconciliation.

**Evidence**: Report lists each conflicting citation and the unresolved point.
**Blocking**: yes → `blocked`.

### RV-CORE-004 — Material contradiction yields blocked

A material contradiction that prevents determining a correct, safe change MUST
produce implementation `status: blocked` or review `verdict: blocked`, not a
speculative implementation.

**Evidence**: `blockers` (implementation report) or `external_blockers` (review
result) names the contradiction.
**Blocking**: yes → `blocked`.

### RV-CORE-005 — Generated artifacts are not normative

Generated files (including `tasks.generated.md`, `contracts/generated/**`, and
other emitter outputs) are derived. They MUST NOT be treated as the authority
that overrides TypeSpec source, editable task fragments, or ADRs.

**Evidence**: Changes to generated trees are produced only by the authoritative
generator and verified against source.
**Blocking**: yes → `changes_required`.

### RV-CORE-006 — Work only the explicitly assigned current task

The agent MAY change only files and behaviors required by the explicitly named
current task ID and its stated acceptance criteria.

**Evidence**: `task_id` in the report matches the assigned task; `changed_files`
are justified by that task.
**Blocking**: yes → `changes_required` for scope creep; `blocked` if the
assigned task is unspecified.

### RV-CORE-007 — Do not start the next task before acceptance

The agent MUST NOT begin implementation of a subsequent task ID until the
current task has an `accepted` review verdict (or an explicitly authorized
workflow exception outside this package).

**Evidence**: Report covers exactly one `task_id`; no unfinished sibling task
work appears in the diff.
**Blocking**: yes → `changes_required`.

### RV-CORE-008 — No speculative or unrelated changes

Drive-by refactors, opportunistic cleanups, dependency bumps, formatting-only
sweeps outside the task formatter gate, and unrelated fixes are forbidden.

**Evidence**: Each changed path appears in `requirement_mapping` or is listed
under `deviations` with a blocking explanation.
**Blocking**: yes → `changes_required`.

### RV-CORE-009 — Claims require evidence

Any claim that a requirement is satisfied, a command passed, or a risk is
absent MUST be backed by concrete evidence (command record, diff path, fixture,
or cited normative text).

**Evidence**: Matching entry in `commands`, `changed_files`, or finding
`evidence`.
**Blocking**: yes → `changes_required`.

### RV-CORE-010 — Missing evidence is not success

Absence of a command record, output reference, or required artifact MUST NOT be
interpreted as a passing check.

**Evidence**: Required gates appear with status other than implied success by
omission; `not_run` remains visible.
**Blocking**: yes → `changes_required` when the gate was required and runnable;
`blocked` when the environment prevents running a required gate.

### RV-CORE-011 — Undeclared scope exit is a violation

Any edit, deletion, status change, or workflow action outside the declared task
scope that is not recorded as a blocker/deviation is a policy violation.

**Evidence**: Diff inventory compared to `changed_files` and
`requirement_mapping`.
**Blocking**: yes → `changes_required`.

### RV-CORE-012 — Implementation status and review verdict models

Executor implementation reports and reviewer results use two different models.

#### Executor implementation status

| Status | Meaning |
| --- | --- |
| `completed` | The executor finished the current implementation and every required runnable gate passed. This does **not** mean an independent reviewer accepted the work. |
| `blocked` | Safe continuation is impossible due to an external obstacle, missing prerequisite, normative conflict, or unusable environment. |

Implementation reports MUST NOT use review-only values `accepted` or
`changes_required` as `status`.

#### Reviewer verdict

| Verdict | Meaning |
| --- | --- |
| `accepted` | Independent reviewer acceptance: required gates passed, scope held, no blocking findings. Only a reviewer may emit `accepted`. |
| `changes_required` | Implementation is reviewable, but correctable blocking findings exist. Only a reviewer may emit `changes_required`. |
| `blocked` | Safe continuation is impossible due to an external obstacle, missing prerequisite, normative conflict, or unusable environment. Ordinary correctable defects are not `blocked`. |

`blocked` may appear at either stage, but only for external/prerequisite/
environment/normative blockers—not for ordinary fixable implementation defects
(`changes_required` on review, incomplete work without an external blocker on
implementation).

**Evidence**: Implementation report `status` uses only `completed`/`blocked`;
review result `verdict` uses only `accepted`/`changes_required`/`blocked`, each
with matching semantics and required blocker fields.
**Blocking**: yes → `changes_required` when a wrong non-blocked verdict/status is
used; `blocked` when continuation is unsafe.

## Blocking conditions

- Normative-source conflict without resolution authority
- Assigned task missing, already owned by another incomplete change set, or
  prerequisite unfinished when the task depends on it
- Required evidence unavailable and environment failure is not an implementation defect
- Attempt to treat `.agent/` or generated files as product-requirement authority

## Relationship to existing sources

- Constitution: governance precedence and delivery/compliance expectations
- Feature `spec.md` / `plan.md` / `research.md` / `data-model.md` / ADRs: product
  and architecture authority
- `tasks/` fragments + `tasks.md`: executable work units and status
- TypeSpec sources (`contracts/main.tsp`, `contracts/v1/`): canonical external
  contracts (not `contracts/generated/`)
- `quickstart.md` and `IMPLEMENTATION.md`: operational validation/process entry
  points (not product-requirement authority)
- Spec quality checklists and contracts tooling README: operational only
- Generated aggregates and emitter outputs: derived only
- Verifier/generator scripts: validation gates only

## Non-goals

- Replacing constitution, ADR, or feature specifications
- Defining product behavior for onboarding, identity, or experiments
- Implementing the future planner/executor/reviewer orchestrator
- Creating commits, pull requests, or merges
