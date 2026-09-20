# TA030 — Campaign Token & Model-Invocation Budget

**Status:** accepted.

This matrix records the TA030 introduction and later regression coverage. Its
`1.0.0` → `1.1.0` pass counts are historical; the current new-start authority
is orchestration policy `1.4.0` (10 complete passes, 7 executor/reviewer render
attempts). Older versions are replay-only. The product acceptance instructions
below describe the TA030 acceptance boundary, not the present product frontier.

TA028 remains **accepted**. TA029 remains **accepted**.
At TA030 acceptance, the instruction was: do **not** accept product T100 or
advance the baseline, and do **not** mutate or resume the then-paused
T100–T104 campaign. This is not a current product-frontier instruction.

Intended mixed runtime profile (capability analysis):

- executor = Cursor / grok-4.6 / high
- reviewer = Codex / gpt-5.6-terra / high

Complete executor/reviewer passes: **before = 4** (`1.0.0`, 1+3 corrections);
**after = 5** (`1.1.0`, 1+4 corrections). Exactly +1.

## Extra-pass map (PASS-1 … PASS-8)

| # | Invariant | Test |
| --- | --- | --- |
| PASS-1 | Old max complete passes = 4; new = 5 from canonical policy | `ta030-unit` PASS-1 |
| PASS-2 | Scenario that exhausted 1.0.0 now gets one extra complete round | `ta011-pipeline` PASS-2 four_corrections_then_accept |
| PASS-3 | After the current final pass, one more correction is still bounded | `ta011-pipeline` PASS-3/PASS-4 `corrections_to_current_limit` |
| PASS-4 | No second additional round | same |
| PASS-5 | Extra round physical invocations counted | `ta011-pipeline` PASS-5/PASS-8 |
| PASS-6 | Token aggregation includes the extra round when trusted | `ta011-pipeline` PASS-6 |
| PASS-7 | Replay/idempotent 1.0.0 does not admit a fourth correction | `ta030-unit` PASS-7 |
| PASS-8 | Correction-limit terminal shape compatible except +1 threshold; historical 1.0.0 four-pass is replay/unit only | `ta011-pipeline` PASS-5; `ta030-unit` PASS-7; `ta030-replay` L1 |

## Numbered invariant map (1–82)

| # | Invariant | Test |
| --- | --- | --- |
| 1 | Invocation-only policy exact decode | `ta030-unit` 1 |
| 2 | Token-only policy exact decode | `ta030-unit` 2 |
| 3 | Combined policy | `ta030-unit` 3 |
| 4 | Empty policy reject | `ta030-unit` 4 |
| 5 | Zero cap reject | `ta030-unit` 5 |
| 6 | Negative reject | `ta030-unit` 6 |
| 7 | Float reject | `ta030-unit` 7 |
| 8 | Unsafe integer reject | `ta030-unit` 8 |
| 9 | Unknown field reject | `ta030-unit` 9 |
| 10 | Upper-bound pass/fail | `ta030-unit` 10 |
| 11 | Initial input cannot inject consumed usage | `ta030-unit` 11 |
| 12 | Checkpoint may carry trusted cumulative state | `ta030-unit` 12 |
| 13 | Pre-TA030 input/checkpoint decodes with budget disabled | `ta030-unit` 13 |
| 14 | Cap policy does not alter planDigest | `ta030-unit` 14 |
| 15 | Cap policy does not alter TA026 runtime identity | `ta030-unit` 15 |
| 16 | One Cursor executor invocation → attempts=1 | `ta030-unit` 16 |
| 17 | Cursor correction invocations counted | `ta030-unit` 17/18/28a/28b |
| 18 | Codex reviewer invocation counted | same |
| 19 | Failed provider invocation counted | `ta030-unit` 19-22 |
| 20 | Timeout counted | same |
| 21 | Cancelled physical invocation counted | same |
| 22 | spawn_error counted per TA029 (1 attempt) | same |
| 23 | Same physical attempt not double-counted | `ta030-unit` 23 |
| 24 | Model text cannot affect counter | `ta030-unit` 24 |
| 25 | Unavailable tokens never become zero | `ta030-unit` 25 |
| 26 | Checked-sum overflow fails closed | `ta030-unit` 26 |
| 27 | Trusted multi-invocation totals aggregate exactly | `ta030-unit` 27 |
| 28 | One untrusted invocation makes RunTask unavailable | `ta030-unit` 28 |
| 28a | Extra Cursor executor pass counted | `ta030-unit` 17/18/28a/28b; `ta011-pipeline` PASS-5 |
| 28b | Extra Codex reviewer pass counted | same |
| 29 | Both backends trusted → token cap allowed | `ta030-unit` 29/30 (intended profile is **not** trusted; fail closed) |
| 30 | Cursor unsupported + token cap rejected before Temporal start | `ta030-unit` 29/30 |
| 31 | Unsupported tokens + invocation-only cap allowed | `ta030-unit` 31 |
| 32 | No budget → existing start compatible | `ta030-unit` 32; `ta030-development-run` 32/34 |
| 33 | No model inference during capability proof | `ta030-unit` 33 |
| 34 | Same-phase continuation below budget | `ta030-development-run` 32/34 |
| 35 | Same-phase threshold exhausted → pause before next RunTask | `ta030-development-run` 35/36/37/40 |
| 36 | Zero next RunTask while resource pause | same |
| 37 | Exact threshold consumed == max → exhausted | `ta030-unit` exact threshold; integration 35/36/37/40 |
| 38 | Overshoot current task; next does not start | integration 35/36/37/40 (2 invocations vs cap 2 after first task) |
| 39 | No-next-task final completion despite exhausted threshold | `ta030-development-run` 39 |
| 40 | Provider-invocation budget exhaustion | `ta030-development-run` 35/36/37/40 |
| 41 | Token budget exhaustion | `ta030-unit` continuation; token cap currently unproven at mixed profile |
| 42 | Both dimensions exhausted | `ta030-unit` exhaustedDimensionsFor via continuation tests |
| 43 | Accounting unavailable with token cap → unproven | `ta030-development-run` 43/44/45 |
| 44 | resource_accounting_unproven resumeAllowed=false | same |
| 45 | Raw resume cannot bypass unproven | same |
| 46 | resource_budget_exhausted resumeAllowed=false before cap raise | `ta030-development-run` 35/36/37/40 |
| 47 | Raw resume cannot bypass exhausted cap | same |
| 48 | Absolute cap increase accepted | `ta030-unit` 48/49; `ta030-development-run` 48/54/55/56 |
| 49 | Equal caps idempotent no-op | `ta030-unit` 48/49 |
| 50 | Cap decrease rejected | `ta030-unit` 50 |
| 51 | Disabling dimension rejected | `ta030-unit` 51/52 |
| 52 | Adding token dimension mid-campaign rejected | same |
| 53 | Usage counters cannot be modified by update | `ta030-unit` 53/58 |
| 54 | Insufficient cap increase leaves paused/resumeAllowed=false | `ta030-unit` 54; integration 48/54/55/56 |
| 55 | Sufficient increase → resumeAllowed=true, no task start | integration 48/54/55/56 |
| 56 | Explicit resume after sufficient cap → next task once | same |
| 57 | Duplicate same absolute update does not double | `ta030-unit` 48/49 noop |
| 58 | Update cannot inject task/phase/model/runtime authority | `ta030-unit` 53/58 |
| 59 | Operator pause wins before resource pause | `ta030-development-run` 59/60 |
| 60 | After operator resume, resource pause before next task | same |
| 61 | Checkout sync wins before resource pause | `ta030-development-run` 61/62 |
| 62 | After checkout proof, resource pause before next task | same |
| 63 | Blocked/retry-safe failed reason wins | `ta030-development-run` 63/64 |
| 64 | Usage from blocked/failed attempt remains cumulative | same |
| 65 | Resource budget wins over phase_boundary | `ta030-unit` resource vs phase; integration 65/66/67 |
| 66 | After budget increase + resume → phase_boundary, zero next-phase RunTask | integration 65/66/67 |
| 67 | After phase resume → frozen next-phase task starts once | same |
| 68 | Cumulative invocation count survives CAN | integration 48/54/55/56 (multi-task after resume) |
| 69 | Cumulative trusted tokens survive CAN | `ta030-unit` 12 checkpoint usage |
| 70 | Policy survives CAN | `ta030-unit` 12 |
| 71 | Extended cap survives CAN | integration 48/54/55/56 |
| 72 | Replay preserves resource-budget pause | `test/replay/run-task-workflow.replay.test.ts` + new patched() false on old histories; integration pause query |
| 73 | Replay preserves accounting-unproven pause | integration 43/44/45 |
| 74 | Old committed pre-TA030 history replays | `test/replay/run-task-workflow.replay.test.ts` |
| 75 | Pre-TA030 history does not manufacture budget | `ta030-unit` 13; replay fixtures |
| 76 | Replay/resume does not recount prior RunTask usage | `ta030-unit` 12 lastCountedChild / 23 |
| 76a | Extra permitted round is deterministic under replay | `ta030-unit` PASS-7 vs PASS-3 |
| 76b | Old histories are not reinterpreted as having the extra round | `ta030-unit` PASS-7; TA011 `three_corrections_then_limit` still 3 |
| 77 | Provenance v1 remains readable | `ta030-unit` 77 |
| 78 | Provenance v2 trusted usage readable | `ta030-unit` 78 |
| 79 | Provenance v2 unavailable usage readable | `ta030-unit` 79/81 |
| 80 | development:models audit shows trusted token usage when present | `ta030-unit` 78 + audit row mapping in `model-runtime-audit.ts` |
| 81 | Historical v1 does not invent usage | `ta030-unit` 79/81 |
| 82 | Resource usage metadata contains no prompts/responses/secrets | `ta030-unit` 82 |

## Correction pass #1 (A1–A9, B1–B9, C1–C8)

Current-policy start authority vs replay/historical decode. Missing
budget-enabled `resourceUsage` fails closed. Cap-update `resumeAllowed`
matches Workflow eligibility (`accountingStatus === "ok"` AND no exhausted
dimensions).

`1.0.0` remains replay-compatible/historical authority for already-recorded
Workflow histories and checkpoints. Official new-start clients **and** native
Temporal Workflow histories require current `1.4.0`. A fresh direct
`workflow.start` is not replay and cannot select `1.0.0`.

| # | Invariant | Test |
| --- | --- | --- |
| A1 | `development:start` `orchestrationPolicyVersion=1.0.0` rejected; Workflow starts = 0 | `ta030-unit` A1; `ta030-development-run` A1 |
| A2 | `development:adopt` `1.0.0` rejected; Workflow starts = 0 | `ta030-unit` A2; `ta030-development-run` A2 |
| A3 | `development:start` `1.4.0` accepted subject to other gates | `ta030-unit` A3; existing startCampaign uses current policy |
| A4 | `development:adopt` `1.4.0` accepted subject to other gates | `ta030-unit` A4 |
| A5 | Committed/pre-TA030 RunTask history frozen at `1.0.0` still replays | `ta030-replay` 76b; `test/replay` corpus |
| A6 | Committed/pre-TA030 DevelopmentRun history/checkpoint 1.0.0 remains replay-compatible. Structural `classify(..., continuedFrom=null)` with 1.0.0 is INITIAL, not current authority. | `ta030-unit` A6; `ta030-replay` L2 |
| A7 | Legacy RunTask `1.0.0` → `maxCorrectionAttempts=3` → max complete passes 4 | `ta030-unit` A7/A8 / PASS-1 / PASS-7 |
| A8 | TA030-introduction `1.1.0` → `maxCorrectionAttempts=4` → max complete passes 5; current `1.4.0` → 9 → 10 | `ta030-unit` A7/A8 / PASS-1 / PASS-3; current-policy integration |
| A9 | No new external operator path silently downgrades a fresh campaign to `1.0.0` | `ta030-unit` A9 (start/adopt/workflow:start/authorize-rerun) |
| A-rerun | authorize-rerun is new physical RunTask under current authority → `1.4.0` required | `ta030-unit` A9 + authorize-rerun current policy; TA014: new Run ID / correlation / scope |
| B1 | Budget enabled, settled RunTask has no `resourceUsage` → fail closed; next RunTask = 0 | `ta030-unit` B1/B2/B8; `ta030-development-run` B1/B2 |
| B2 | Same missing usage with a large invocation cap still fail closed (absence ≠ zero) | `ta030-unit` B2; `ta030-development-run` B1/B2 |
| B3 | Present `resourceUsage` with `providerInvocationAttempts=0` is trusted zero, not missing | `ta030-unit` B3 |
| B4 | No-budget campaign + legacy result without `resourceUsage` remains compatible | `ta030-unit` B4 / 13 / 32 |
| B5 | Old committed replay history without `resourceUsage` still replays | `ta030-replay` B5; `test/replay` corpus |
| B6 | Blocked RunTask with proper `resourceUsage` folded before `run_task_blocked` pause | `ta030-development-run` 63/64 |
| B7 | Failed retry-safe RunTask with proper `resourceUsage` folded before `run_task_failed_retryable` | `ta030-development-run` B7 |
| B8 | Missing `resourceUsage` does not advance `lastCountedChild` | `ta030-unit` B1/B2/B8 |
| B9 | No budget-enabled path `childResult.resourceUsage ?? { attempts: 0 … }` | `ta030-unit` B9 |
| C1 | Token accounting unavailable + `maxTotalTokens` configured → cap update `resumeAllowed=false` | `ta030-unit` C1 |
| C2 | Same state, equal/no-op cap → `noop=true`, `resumeAllowed=false` | `ta030-unit` C2 |
| C3 | Increase `maxTotalTokens` applied; `resumeAllowed=false` (telemetry still unproven) | `ta030-unit` C3 |
| C4 | Combined policy, tokens unproven, invocation cap clear → `resumeAllowed=false` | `ta030-unit` C4 |
| C5 | `resource_budget_exhausted` trusted accounting, insufficient cap → false | `ta030-unit` C5 |
| C6 | `resource_budget_exhausted` trusted accounting, sufficient cap → true | `ta030-unit` C6 |
| C7 | Temporal Update result and subsequent query share `resumeAllowed` for accounting-unproven | `ta030-unit` C7; `ta030-development-run` C7/C8 |
| C8 | Raw `development:resume` after accounting-unproven cap update still starts zero next RunTask | `ta030-development-run` C7/C8 |

## Correction pass #2 (P2-1–P2-15)

Workflow-enforced current policy. Native histories record
`ta030-current-orchestration-policy-v1` at Workflow entry and require `1.4.0`.
Histories lacking the marker keep frozen `1.0.0` on replay. A fresh Temporal
`workflow.start` is not replay.

| # | Invariant | Test |
| --- | --- | --- |
| P2-1 | Official RunTask start with 1.0.0 rejects before Temporal start | `start-boundary`; `ta030-unit` A9 |
| P2-2 | Raw direct new RunTask Temporal start with 1.0.0 fails inside Workflow | `ta011-pipeline` R1 |
| P2-3 | Raw direct new RunTask 1.0.0 causes zero executor/reviewer/provider/workspace Activity | `ta011-pipeline` R1 |
| P2-4 | Raw direct new DevelopmentRun Temporal start with 1.0.0 fails inside Workflow | `ta030-development-run` D1 |
| P2-5 | Raw DevelopmentRun 1.0.0 starts zero RunTask and zero CommitTask children | `ta030-development-run` D1 |
| P2-6 | Fresh RunTask 1.4.0 passes current-policy Workflow gate | `ta011-pipeline` R2 |
| P2-7 | Fresh DevelopmentRun 1.4.0 passes current-policy Workflow gate | `ta030-development-run` D2 |
| P2-8 | Committed RunTask 1.0.0 history replays | `ta030-replay` L1; `test/replay` corpus |
| P2-9 | Committed DevelopmentRun 1.0.0 history replays | `ta030-replay` L2; `test/replay` corpus |
| P2-10 | Legacy 1.0.0 still resolves to four complete passes during replay | `ta030-unit` PASS-7 / A7; replay L1 |
| P2-11 | TA030-introduction 1.1.0 resolves to five passes; current 1.4.0 resolves to ten | `ta030-unit` PASS-1 / A8; `ta011-pipeline` PASS-2/3 |
| P2-12 | Genuine TA030 Continue-As-New carries frozen policy authority (current new starts use 1.4.0) | `ta030-development-run` D4 |
| P2-13 | Brand-new forged checkpoint remains rejected | `ta030-development-run` D3; `ta017` T |
| P2-14 | No test creates a fresh 1.0.0 Workflow merely to simulate replay | `ta030-unit` P2-14 |
| P2-15 | Correction pass #1 A/B/C regressions remain green | `ta030-unit` A/B/C; `ta030-development-run` A1/A2/B1/B7/C7/C8 |

## Correction pass #3 — configurable continuation safety threshold

Default `stopThresholdBasisPoints=8000` (80%) from
`src/config/development-budget-defaults.ts`. Frozen into campaign policy
before Temporal start. Workflow never reads the constant.

| # | Invariant | Test |
| --- | --- | --- |
| T1 | default config = 8000 bps | `ta030-threshold-unit` T1 |
| T2 | 8000 bps exact decode | `ta030-threshold-unit` T2 |
| T3 | 1 bps accepted | `ta030-threshold-unit` T3 |
| T4 | 10000 bps accepted | `ta030-threshold-unit` T4 |
| T5 | 0 rejected | `ta030-threshold-unit` T5 |
| T6 | 10001 rejected | `ta030-threshold-unit` T6 |
| T7 | float rejected | `ta030-threshold-unit` T7 |
| T8 | numeric string rejected | `ta030-threshold-unit` T8 |
| T9 | threshold participates in policy digest | `ta030-threshold-unit` T9 |
| T10 | threshold does not participate in planDigest | `ta030-threshold-unit` T10 |
| T11 | threshold does not participate in TA026 identity | `ta030-threshold-unit` T11 |
| T12 | cap=100, 8000, consumed=79 → continue | `ta030-threshold-unit` T12 |
| T13 | consumed=80 → threshold pause | `ta030-threshold-unit` T13 |
| T14 | consumed=99 → threshold pause | `ta030-threshold-unit` T14 |
| T15 | consumed=100 → exhausted not threshold | `ta030-threshold-unit` T15 |
| T16 | consumed=120 → exhausted | `ta030-threshold-unit` T16 |
| T17 | cap=120 @80% absolute=96 | `ta030-threshold-unit` T17 |
| T18 | cap=101 @80% absolute=81 | `ta030-threshold-unit` T18 |
| T19 | remainingToThreshold floors at zero | `ta030-threshold-unit` T19 |
| T20 | remainingToHardCap floors at zero | `ta030-threshold-unit` T20 |
| T21 | checked multiplication overflow fail-closed | `ta030-threshold-unit` T21 |
| T22 | unproven tokens win before threshold/hard-cap | `ta030-threshold-unit` T22 |
| T23 | hard exhaustion wins over threshold | `ta030-threshold-unit` T23 |
| T24 | resource threshold wins over phase_boundary | `ta030-threshold-unit` T24 |
| T25 | start with invocation cap freezes 8000 | `ta030-threshold-unit` T25/T28 |
| T26 | adopt with invocation cap freezes 8000 | `ta030-threshold-unit` T26 |
| T27 | no resource cap → no budget/threshold policy | `ta030-threshold-unit` T27 |
| T28 | Node/client resolves default before Temporal start | `ta030-threshold-unit` T25/T28 |
| T29 | Workflow does not import/read dynamic config | `ta030-threshold-unit` T29 |
| T30 | frozen 8000 survives a later default of 7500 | `ta030-threshold-unit` T30 |
| T31 | same-phase 80% pause after T101; T102 starts=0 (`every_task_one_changes_required`, 4 invocations/task, cap=10) | `ta030-development-run` T31 |
| T32 | status exposes thresholdReachedDimensions | `ta030-development-run` T31 |
| T33 | status exposes continuationThreshold | `ta030-development-run` T31 |
| T34 | remainingToThreshold vs remainingToHardCap | `ta030-development-run` T31 |
| T35 | hard overshoot → exhausted not threshold | `ta030-development-run` T35 |
| T36 | cap 10→12 clears threshold; no auto-resume | `ta030-development-run` T36 |
| T37 | threshold 8000→9000 clears eligibility; remains paused | `ta030-development-run` T37 |
| T38 | lowering threshold makes policy stricter | `ta030-threshold-unit` T38; `ta030-development-run` T38 |
| T39 | same-value threshold update is noop | `ta030-threshold-unit` T39; `ta030-development-run` T38/T39 |
| T40 | sync-defaults imports current config | `ta030-threshold-unit` T40; `ta030-development-run` T40 |
| T41 | Workflow receives only numeric threshold | `ta030-threshold-unit` T29/T41 |
| T42 | same-value sync is idempotent | `ta030-development-run` T40; CLI T42 |
| T43 | changed default increments policyRevision | `ta030-development-run` T40 (7500 override) |
| T44 | sync never auto-resumes | `ta030-development-run` T40 |
| T45 | sync invokes no model/provider | control-plane Update only |
| T46 | sync mutates only threshold | `ta030-threshold-unit` T40/T46 |
| T47 | raw resume cannot bypass threshold | `ta030-development-run` T47 |
| T48 | threshold then phase_boundary two-gate | `ta030-development-run` T48 |
| T49 | operator pause wins before threshold | `ta030-development-run` T49/T50 |
| T50 | after operator resume, threshold before next task | `ta030-development-run` T49/T50 |
| T51 | checkout sync wins before threshold | `ta030-development-run` T51/T52 |
| T52 | after checkout proof, threshold pause | `ta030-development-run` T51/T52 |
| T53 | run_task_blocked wins before threshold | `ta030-development-run` 63/64; `ta030-threshold-unit` T49-T55 |
| T54 | run_task_failed_retryable wins before threshold | `ta030-development-run` failed_retryable; T49-T55 |
| T55 | blocked/failed usage remains cumulative | `ta030-development-run` 63/64; T49-T55 |
| T56 | threshold pause status valid decode | `ta030-threshold-unit` T56 |
| T57 | threshold pause requires activeTaskKey=null | `ta030-threshold-unit` T57/T58 |
| T58 | resumeAllowed=true valid after sufficient Update | `ta030-threshold-unit` T57/T58 |
| T59 | unknown thresholdReachedDimensions rejects | `ta030-threshold-unit` T56 |
| T60 | malformed stopThresholdBasisPoints rejects | `ta030-threshold-unit` T56 |
| T61 | remaining fields cannot be negative | `ta030-threshold-unit` T56 |
| T62 | unknown status keys reject | `ta030-threshold-unit` T56 |

## Accounting chain

```text
physical Cursor/Codex process
  → backend-owned structured metadata (none proven at accepted interface)
  → TA029 provenance v2 resourceUsage + Activity resourceUsage
  → RunTask aggregate (checked add)
  → RunTask terminal resourceUsage
  → DevelopmentRun foldSettledRunTaskUsage (budget-enabled; missing = fail closed)
  → campaign cumulative usage
  → evaluateCampaignContinuationPolicy
```

No model-controlled text is in this chain.
