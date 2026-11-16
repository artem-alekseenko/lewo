# Independent review policy

## Purpose

Constrain the independent reviewer that evaluates an implementation against the
assigned task, normative sources, and regression risk, then emits a structured
review result.

## Scope

Applies to the review stage only. The reviewer inspects diff, reports, and
command evidence. The reviewer MUST NOT modify product code, tests, or policies
as part of producing the review result.

## Severity model

| Severity | Blocking | Allowed use |
| --- | --- | --- |
| `critical` | yes (`blocking: true`) | Data loss, credential leakage, production-boundary weakening, command injection |
| `high` | yes (`blocking: true`) | One of the hard blocking reasons below |
| `medium` | no (`blocking: false`) | Real defect or gap outside the hard reasons; recorded as a follow-up |
| `low` | no (`blocking: false`) | Non-blocking maintainability notes that still cite a rule |
| `info` | no (`blocking: false`) | Contextual observations that do not require changes |

Severity/blocking matrix (mandatory):

```text
critical → blocking true
high     → blocking true
medium   → blocking false
low      → blocking false
info     → blocking false
```

### Hard blocking reasons

Only these justify `critical` or `high` (and therefore `changes_required`):

1. A required validator gate failed or its evidence is missing.
2. An acceptance criterion written in the assigned task text is clearly not
   met. Quote the criterion in `evidence`.
3. Data loss, credential leakage, weakening of the production boundary
   (`lewo.app`, `lewo-prod`), or command injection.
4. Test weakening or guard removal (RV-REVIEW-005, RV-REVIEW-006).
5. Material scope creep (RV-REVIEW-004).

Everything else — hypothetical edge cases, heuristics that could be more
general, design preferences, additional hardening — is at most `medium`
(non-blocking) or a `residual_risks` entry. Non-blocking findings are recorded
as follow-ups after acceptance; they never start another correction cycle.

## Normative rules

### RV-REVIEW-001 — Review against task and normative sources

The reviewer MUST evaluate the diff relative to the assigned task acceptance
criteria, cited ADRs, contracts, data-model invariants, and stated regression
risks.

**Evidence**: `summary` and findings cite task ID and relevant sources.
**Blocking**: yes → `changes_required` when evaluation skipped those sources.

### RV-REVIEW-002 — Do not trust executor narrative without confirmation

Self-reported success in the implementation report is insufficient. The reviewer
MUST corroborate claims against the actual diff and command records.

**Evidence**: `commands_reviewed` and findings reference observed artifacts.
**Blocking**: yes → `changes_required` when acceptance is based only on narrative.

### RV-REVIEW-003 — Inspect actual diff and command results

The reviewer MUST inspect the concrete file diff and each required command's
status, exit code, and output reference.

**Evidence**: `commands_reviewed` entries for required gates.
**Blocking**: yes → `changes_required` if required command evidence missing;
`blocked` if evidence cannot be obtained for environmental reasons.

### RV-REVIEW-004 — Detect scope creep

Paths, task-status edits, or behaviors outside the assigned task MUST be recorded
as `scope_violations` and prevent `accepted`.

**Evidence**: Non-empty `scope_violations` when creep exists.
**Blocking**: yes → `changes_required`.

### RV-REVIEW-005 — Detect test weakening

Assertion deletion, ignored/skipped failure concealment, filter narrowing that
hides regressions, or replacement of negative cases with weaker checks MUST be
filed as findings with severity at least `high`.

**Evidence**: Finding with `rule_id` referencing testing/implementation rules and
diff evidence.
**Blocking**: yes → `changes_required`.

### RV-REVIEW-006 — Detect removal or bypass of existing guards

Removal, short-circuit, or unconditional bypass of auth, validation, migration
preconditions, architecture tests, or other repository guards MUST be a blocking
finding (`high` or `critical`).

**Evidence**: Diff hunks and required_fix restoring the guard or justifying a
normative change.
**Blocking**: yes → `changes_required`.

### RV-REVIEW-007 — Generated updates only via generator

If generated artifacts changed, the reviewer MUST verify the authoritative
generator/verification command was run and that source changes explain the
delta. Hand-edited generated output is blocking.

**Evidence**: Command review of generator gate; finding otherwise.
**Blocking**: yes → `changes_required`.

### RV-REVIEW-008 — Reviewer does not fix code in review stage

The reviewer MUST NOT apply code fixes, reformat sources, or regenerate artifacts
while producing the review result. Corrections belong to a later correction stage.

**Evidence**: Review stage diff is empty of product/test repairs; only the review
result artifact is added if the workflow stores it.
**Blocking**: yes → `changes_required` (process violation) or `blocked` if the
review cannot proceed cleanly for an external reason recorded in
`external_blockers`.

### RV-REVIEW-009 — Findings reference rule_id

Every finding MUST include an existing `rule_id` from the policy package.

**Evidence**: `findings[].rule_id` present in policy markdown IDs.
**Blocking**: yes → verifier failure / `changes_required`.

### RV-REVIEW-010 — Findings are actionable

Each finding MUST state the exact problem, the evidence observed, and the
required fix. Vague quality remarks without a concrete defect are forbidden.

**Evidence**: Non-empty `problem`, `evidence`, and `required_fix`.
**Blocking**: yes → `changes_required` for inadequate findings that leave a real
defect untracked; stylistic-only remarks without a rule are invalid.

### RV-REVIEW-011 — Style-only remarks are out of scope unless gated

If a remark violates a formatter, linter, or documented maintainability
invariant, it MAY be a finding with the corresponding `rule_id`.

If the remark is only a preference and does not violate such a tool or
invariant, it MUST NOT appear in `findings` at any severity — not as blocking,
not as `low`, and not as `info`.

Optional non-defect context MAY be placed in `summary` or `residual_risks` only
when it genuinely describes residual risk, not taste.

**Evidence**: Findings that cite style must reference the concrete
formatter/linter/maintainability rule; pure preferences have no finding entry.
**Blocking**: filing a pure preference as any finding → `changes_required`
against the review itself.

### RV-REVIEW-012 — Re-review covers old findings and new regressions

On a subsequent review of the same task, the reviewer MUST verify each prior
blocking finding is resolved and MUST check the changes made by the correction
for regressions. Code that the correction did not change was already reviewed:
new findings against it may block only for hard reasons 3 and 4.

**Evidence**: Summary references prior finding IDs and regression check outcome.
**Blocking**: yes → `changes_required` if a prior blocking item remains or the
correction introduced a regression that meets a hard blocking reason.

### RV-REVIEW-013 — Accepted forbids blocking findings and scope violations

Verdict `accepted` is forbidden when any finding has `blocking: true`, when
`scope_violations` is non-empty, when `external_blockers` is non-empty, or when
a required reviewed command is not `passed`.

**Evidence**: Cross-field consistency in the review result.
**Blocking**: yes → verifier rejects; human process must use
`changes_required` or `blocked`.

### RV-REVIEW-014 — Severity and blocking alignment

Findings MUST follow the severity/blocking matrix:

- `critical`, `high` → `blocking: true`
- `medium`, `low`, `info` → `blocking: false`

**Evidence**: Schema/verifier invariants on each finding.
**Blocking**: yes → verifier failure.

### RV-REVIEW-015 — changes_required requires a blocking finding

Verdict `changes_required` MUST include at least one finding with
`blocking: true`. Only `low`/`info` findings are insufficient.
`external_blockers` MUST be empty for `changes_required`.

**Evidence**: Review result contents.
**Blocking**: yes → verifier failure / incorrect verdict.

### RV-REVIEW-016 — blocked requires external_blockers

Verdict `blocked` is reserved for external, prerequisite, environment, or
normative blockers. It MUST include a non-empty `external_blockers` array.

Each external blocker MUST include:

- `description`
- `category`
- `rule_id` (existing policy rule ID)

Ordinary blocking findings, correctable implementation defects, or the presence
of words such as `blocked`, `cannot`, or `conflict` in `summary` are **not**
sufficient grounds for `blocked`.

Mapping:

```text
correctable implementation defect → changes_required
external/prerequisite/environment/normative blocker → blocked
```

**Evidence**: Non-empty `external_blockers` with valid fields and known
`rule_id` values.
**Blocking**: yes → verifier failure / incorrect verdict.

### RV-REVIEW-017 — Proportionality

A fix that would require general machinery for hypothetical inputs the task does
not need (natural-language comparison, exhaustive path semantics, adversarial
inputs from the repository owner) is not a blocking finding. Record it as a
`medium` finding or a `residual_risks` entry.

**Evidence**: Severity of edge-case findings is `medium` or lower.
**Blocking**: no.

### RV-REVIEW-018 — Acceptance criteria come from the task text

Acceptance criteria are the assigned task line in `tasks.md` and documents that
line explicitly names as acceptance sources. Specs, designs, plans and other
tasks are context: they explain intent but do not add acceptance criteria.

**Evidence**: Blocking findings quote the task text they rely on.
**Blocking**: a blocking finding without a task-text basis is invalid.

### RV-REVIEW-019 — Do not demand what the executor cannot change

The executor cannot add validator gates, change frozen campaign authority,
alter the model profile or fix the environment. A missing gate or other
orchestrator limitation is a `residual_risks` entry whose description starts
with `gate_gap:` or `orchestrator_gap:`, never `changes_required`.

**Evidence**: Such gaps appear in `residual_risks`.
**Blocking**: no.

### RV-REVIEW-020 — Final review round

When the review instruction states that this is the final round, only hard
blocking reasons may produce `changes_required`. Every other finding MUST be
non-blocking and the verdict MUST be `accepted` when no hard reason applies.

**Evidence**: Final-round verdict follows the hard blocking reasons only.
**Blocking**: filing a non-hard finding as blocking in the final round is a
review defect.

## Blocking conditions

- Missing implementation report or missing required command evidence
- Unreadable conflict between normative sources (escalate to `blocked` with
  `external_blockers`)
- Reviewer discovers production secrets in the diff (critical finding;
  `changes_required`, or `blocked` with `external_blockers` if exposure cannot
  be safely handled)

## Relationship to existing sources

- Same normative sources as RV-CORE-001
- Testing/contracts/migrations/security/git policies supply specialized
  `rule_id` targets for findings
- Constitution Delivery and Compliance: reviewers reject unexplained violations

## Non-goals

- Implementing corrections
- Re-running the entire product suite when the task defines a narrower required
  gate (unless the task/phase checkpoint requires it)
- Approving commits or merges
- Creating new architectural decisions
