# TA016 Development Run Supervisor — Coverage Matrix

**Status:** TA016 accepted. Live executions after TA017 use the autonomous commit
path (`ta017-autonomous-loop-v1`). TA016 ReadyForExplicitCommit remains the
replay/compatibility behavior for histories without the patch marker.
TA017 accepted. TA018 not started.

Scope: pure functions, decoders, canonicalizers, and single-Activity
`MockActivityEnvironment` checks are unit-tested in `ta016-unit.test.ts` and
`ta016-executor-frozen.test.ts`. Full Temporal parent/child execution
(`DevelopmentRunWorkflow` ↔ `RunTaskWorkflow`), Worker restart after confirmed
`TASK_RUNNING`, parent-close `REQUEST_CANCEL`, cancel/blocked/supervisor
mapping, child terminal probes (harness), and Event History sentinel exclusion
(parent **and** child) are covered in
`ta016-development-run.integration.test.ts`. Replay lives in
`test/fixtures/replay/development-run-ta016-ready.history.json`.

| scenario | invariant | test name/file | result semantics |
|---|---|---|---|
| A | Campaign workflowId deterministic; validates repositoryKey/planDigest; no Temporal run id | `TA016 A — campaign workflow ID` (`ta016-unit.test.ts`) | `lewo:development:v1:<repositoryKey>:<planDigestHex>` |
| B | `development:start` exact argv pairs; positionals / duplicates / unknown / banned / missing rejected | `TA016 B — development:start CLI boundary` (`ta016-unit.test.ts`) | reject before Temporal start |
| C | Client binds plan from exact Git revision; WT mutation does not change planDigest | `TA016 C — trusted plan binding` (`ta016-unit.test.ts`) | trusted-side snapshot |
| D | `executionBaseRevision` from trusted tip; may differ from `planSourceRevision` | `TA016 D/R — executionBaseRevision…` (`ta016-unit.test.ts`) + integration Ready path | not caller SHA |
| E | `selectEligibleTask({completed:[]})` → lowest ordinal root only (`t001`) | unit E + integration E | no caller/agent taskKey |
| F | Compact authority only; Git prove; digest mismatch fail-closed; Activity parent context | `TA016 F — …` (`ta016-unit.test.ts`) | no full body across Activity boundary |
| G | Sentinel/full body absent from DevelopmentRun **and** RunTask child Event History | integration `K/Q/R/G` | history JSON excludes FROZEN + MUTATED |
| H | Genuine campaign child accepted; direct/forged authority rejected before Activities | unit H + integration H | `orchestration_invariant_failed` |
| I | Executor/correction use FROZEN Git definition; MUTATED WT must not substitute | **production** `ta016-executor-frozen.test.ts` (ExecutorService) + unit resolve/instruction | FROZEN_SENTINEL authoritative |
| J | Legacy RunExecutor digest preimage unchanged without authority | `TA016 J — …` (`ta016-unit.test.ts`) | byte-compatible schema field set |
| K | ReadyForCommit → `ready_for_explicit_commit`; Workflow CLOSED | integration `K/Q/R/G` | typed Ready + COMPLETED |
| L | Child blocked (`correction_limit` / `external`) → campaign `blocked` | unit L/M/N builders + integration `L — executor external block` | typed embed |
| M | Child FailedResult → campaign `failed`/`run_task` | integration FailedResult mapping (+ harness t070) | no opaque Workflow throw |
| N | Child CancelledResult → campaign `cancelled` | integration cancel suite + unit builders | typed cancelled |
| O | Supervisor failures: definition proof / child start / invalid result / identity | integration proof-fail + child conflict + harness F–I | `failed`/`supervisor`/`orchestration_invariant_failed` |
| P | Child identity (`taskKey`/`correlation`/`executionScopeKey`) must match | integration harness G/H/I (each field) | mismatch → `child_identity_mismatch` |
| Q | Exactly one RunTask child on Ready path | integration `K/Q/R/G` | childStarts === 1 |
| R | Zero CommitTask children / zero commit Activities | integration `K/Q/R/G` | CommitTaskWorkflow starts = 0 |
| S | Duplicate / closed campaign reuse rejected (`FAIL`/`REJECT_DUPLICATE`) | integration S + unit start policies | no terminate/replace |
| T | Conflicting canonical RunTask ID not adopted/replaced | integration T + `T/O — occupied RunTask…` | `child_start_failed` |
| U | Worker restart **after confirmed TASK_RUNNING** resumes same durable ids to typed Ready | integration U (pause gate) | same workflowId + firstExecutionRunId |
| V | Workflow-safe TA015 pure graph (`TextEncoder`, no Buffer) | `canonicalize.ts` + TA015 digest suite + Workflow bundle | digests unchanged |
| W | TA004–TA015 regression suites remain green | `npm run check` | full suite pass |
| X | TA016 replay fixture + Event History safety | `REQUIRED_TA016_REPLAY_FIXTURES` + `test:replay` | Ready path fixture (`REQUEST_CANCEL`) |
| A-close | ParentClosePolicy `REQUEST_CANCEL`: parent terminate → child cancel + cleanup | integration parent-close | child not left RUNNING |
| B-retry | Deterministic plan failure → non-retryable `orchestration_invariant_failed`; attempts == 1 | unit MockActivity + integration B | no Activity retry |

## Explicit invariants (acceptance)

| invariant | evidence |
|---|---|
| Definition authority bridge | prove Activity → compact authority → child → executor Activity |
| No full definition in Event History | integration G: parent **and** child histories exclude sentinels |
| Campaign parent proof | `assertCampaignTaskDefinitionAuthority` + integration H |
| Executor frozen definition | **production** `ExecutorService` path (`ta016-executor-frozen.test.ts`) |
| Exactly one child | integration Q |
| Zero commit | integration R |
| Closed-at-Ready | integration K (`COMPLETED`) |
| Parent-close containment | `REQUEST_CANCEL` + integration A-close |
| Plan failure non-retryable | unit + integration B-retry (`attempts == 1`) |
| Worker restart | integration U (TASK_RUNNING observed before shutdown) |
| Replay | `development-run-ta016-ready.history.json` |

## Architecture reminder

```text
Workflow/Activity input carries compact TrustedTaskExecutionAuthority.
Executor Activity resolves full definition internally.
Only provider/process instruction contains full frozen task body.
```
