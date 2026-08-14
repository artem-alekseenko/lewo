# TA019 Existing Product Plan Adoption + Resumable Development Campaign — Coverage Matrix

TA014–TA019 are **accepted**.

## Authority rules

| Rule | Enforcement |
|------|-------------|
| Markdown `[ ]`/`[x]`/`[X]` is NOT completion authority | Canonicalization excludes checkbox; baseline bind ignores checkbox; optional diagnostic only |
| No fabricated `TrustedTaskCompletion` for T001–T096 | Separate `TrustedDevelopmentCompletionBaselineV1` / `BaselineTaskCompletion` |
| Baseline digests from bound plan only | `bindTrustedDevelopmentCompletionBaseline` |
| Same exact `planSourceRevision` for plan + baseline | Client adopt path + trusted Git seam |
| Resume cannot inject authority | Signal has no payload; CLI only `--workflow-id` |
| CommitTask settlement non-cancellable | Existing TA017 `CancellationScope.nonCancellable` |

## Product plan proof

| Check | Expected |
|-------|----------|
| Plan task count | 332 |
| Baseline count | 96 (T001–T096) |
| First selected | `t097` only |
| Execution authority | `taskKey=t097` + one `definitionDigest` (not Phase 12, not T097–T118) |
| T098–T118 in bound plan | context / future eligibility only |
| Baseline children started | none |

## Single-task atomicity (FR-DCP-009 clarification)

| Rule | Enforcement |
|------|-------------|
| One selected task per RunTask / CommitTask / TrustedTaskCompletion | `DevelopmentRunWorkflow` + eligibility selector |
| Context ≠ execution authority | production executor/reviewer/correction instructions |
| Prior accepted code may change when justified | executor instruction + reviewer scope rules |
| Broad regression gates ≠ multi-task completion | executor validation evidence wording |
| Multiple eligible roots stay serial | unit selector + integration I10 |

## Retry-safe vs terminal (resume classification)

### Retry-safe → application PAUSED (`resumeAllowed=true`)

- RunTask `blocked` (`correction_limit`, `external`)
- RunTask `failed` with:
  - `implementation_report_invalid`
  - `review_result_invalid`
  - `execution_draft_invalid`
  - `review_revision_mismatch`
  - `agent_policy_unavailable`
  - `agent_policy_version_mismatch`

### Terminal (not resumable in-place)

- RunTask `failed` with:
  - `orchestration_invariant_failed`
  - `correlation_id_reused`
  - `artifact_digest_mismatch`
- All supervisor failure kinds (`definition_proof_failed`, identity mismatch,
  campaign invariant, capacity exceeded, …)
- Ambiguous/conflicting commit authority
- Open/conflicting prior RunTask child on resume start

## Pause safe-boundary matrix

| Situation | Behavior |
|-----------|----------|
| Pause, no child active | Enter PAUSED immediately |
| Pause while RunTask active | Settle child; if ReadyForCommit → CommitTask; pause before next |
| Pause during CommitTask | Complete settlement; retain TrustedTaskCompletion; pause before next |
| Worker restart while PAUSED | Replay to same PAUSED (`condition` wait) |

## Unit / integration mapping

| ID | Invariant | Test |
|----|-----------|------|
| U1 | Bind T001–T003 → select t004 | `ta019-unit.test.ts` |
| U2 | Unknown/duplicate/missing-dep/malformed fail closed | unit |
| U3 | Product 332 / baseline 96 / next t097 only (T098+ context, not authority) | unit |
| U4 | CLI adopt/pause/resume allowlists | unit |
| U5 | Classification matrix | unit |
| U6 | Checkpoint v2 + prefix with baseline | unit |
| U7 | Status decode old+new shapes | unit |
| U8 | Ordinary start carries `completionBaseline: null`; adopt carries the bound baseline; foreign-plan baseline and `completed[]` injection rejected | unit |
| U9 | Checkbox diagnostic fails on an unchecked/absent baseline id, while bind itself is checkbox-independent (identical definition digests) | unit |
| U10 | Executor/reviewer/correction instructions encode single-task + context-only + justified prior-code rules | unit |
| U11 | Three independent eligible roots: selector returns exactly one at a time | unit |
| I1 | Adopt binds T001+T002 baseline; only t003's RunTaskWorkflow ever starts; no `TrustedTaskCompletion` synthesized for baseline tasks; `completionBaseline` provenance retained on `completed` result | `ta019-development-run.integration.test.ts` — describe `TA019 adopt — baseline eligibility skips completed roots` |
| I2 | Pause requested before first task selection lands `PAUSED` (`operator_requested` or the immediately-following `after_commit_before_next` boundary, depending on signal timing) with `resumeAllowed=true`; resume proceeds to `completed`; resume is a no-op when not paused | `ta019-development-run.integration.test.ts` — describe `TA019 pause/resume — before first task selection` |
| I3 | Pause signalled mid-`TASK_RUNNING` never abandons the in-flight RunTask/CommitTask; settles first, then lands `after_commit_before_next`; resume runs the remaining task to completion | `ta019-development-run.integration.test.ts` — describe `TA019 pause/resume — during TASK_RUNNING lands at after_commit_before_next` |
| I4 | Blocked RunTask → `PAUSED(run_task_blocked)`; resume starts a genuinely new RunTaskWorkflow attempt (fresh executor Activity invocation, not a cached/synthesized result) for the same `taskKey`; campaign never closes | `ta019-development-run.integration.test.ts` — describe `TA019 pause/resume — retry-safe blocked task resumes with a fresh RunTask attempt`; also `ta016-development-run.integration.test.ts` L (`executor_external_block` → `run_task_blocked`) |
| I5 | Retry-safe failed RunTask → `PAUSED(run_task_failed_retryable)` | `ta016-development-run.integration.test.ts` E / E-harness (updated for TA019 pause, not terminal close) |
| I6 | Definition proof failure is a terminal supervisor failure — Workflow `COMPLETED` (closed), never `PAUSED` | `ta019-development-run.integration.test.ts` — describe `TA019 terminal — definition proof failure never pauses`; also `ta016-development-run.integration.test.ts` O |
| I7 | A `PAUSED` campaign's query state survives an orchestration Worker shutdown+recreate (no Continue-As-New, same `runId`); resume after restart still completes | `ta019-development-run.integration.test.ts` — describe `TA019 worker restart while paused` |
| I8 | Pause signalled while `COMMIT_RUNNING` lets the commit settle, retains that `TrustedTaskCompletion` (`completedCount=1`), then pauses at `after_commit_before_next`; resume runs the dependent task | `ta019-development-run.integration.test.ts` — describe `TA019 pause/resume — during COMMIT_RUNNING retains the settled completion` |
| I9 | Resume carries no authority: the signal takes no arguments and the CLI accepts only `--workflow-id` | unit `TA019 G` + signal API assertions |
| I10 | Three simultaneously eligible independent tasks: one RunTask + one CommitTask + one TrustedTaskCompletion per Workflow Run; next task only after commit/CAN | `ta019-development-run.integration.test.ts` — describe `TA019 single-task atomicity — three eligible roots stay serial` |
| R1 | TA016/TA017/TA018 replay fixtures green | `test:replay` |

## Patch / schema

- Patch: `ta019-resumable-campaign-v1`
- Checkpoint: `development-run-checkpoint/2` (+ v1 retained for replay)
- Baseline source: `development-completion-baseline/1`
- Trusted baseline: `trusted-development-completion-baseline/1`
