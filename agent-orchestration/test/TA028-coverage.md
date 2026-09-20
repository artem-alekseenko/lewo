# TA028 — Phase-Bounded Campaign Execution & Stop Policy

**Status:** accepted.

This is the TA028 acceptance snapshot. The present campaign additionally has
TA030 resource budgets, optional task/phase windows, and checkpoint v6; see
the [operator guide](../README.md). T100 references below are historical.

TA014–TA027 remain **accepted**. TA029 remains **accepted**.
At TA028 acceptance, product T100 was not accepted and the then-paused
T100–T104 campaign was not to be resumed. Token/resource-budget stop policy
was outside TA028 itself and was subsequently implemented by TA030.

## Concepts

| Concept | Meaning |
| --- | --- |
| `phaseKey` | Frozen source-plan phase identity `phase-{n}` from enclosing ATX H2 `## Phase N: Title` |
| `task-plan/v2` | Compact plan schema; every task carries `phaseKey`; binds `planDigest` |
| `task-plan/v1` | Pre-TA028 compact rows without `phaseKey` (replay/legacy only) |
| `phase_boundary` | Pause reason after settlement when next eligible task is a different phase |
| continuation policy | Pure post-settlement decide: continue / pause / (caller completes) |

One `RunTaskWorkflow` remains exactly one selected product task. TA028 changes
only campaign continuation between already-settled tasks.

Phase membership is the enclosing valid ATX H2 `## Phase N: Title`. A peer
non-phase H2 or H1 terminates membership. Nested H3+ headings remain inside
the Phase. Phase-like malformed H2 headings (`## PHASE 2: …`, `## phase 2: …`)
fail closed and cannot inherit the previous phase.

## Invariant map

| # | Invariant | Test |
| --- | --- | --- |
| 1 | Phase extracted from trusted source `## Phase N: Title` | `ta028-unit` 1/2 |
| 2 | phaseKey exact decode (`phase-{n}`, no leading zeros, no path chars) | `ta028-unit` 1/2 |
| 3 | phaseKey included in `task-plan/v2` canonicalization | `ta028-unit` 3/4 |
| 4 | Changing phase membership changes `planDigest` | `ta028-unit` 3/4, A, 26 |
| 5 | Missing phase membership fails closed | `ta028-unit` 5, B |
| 6 | Duplicate/ambiguous phase identity fails closed | `ta028-unit` 6, mixed presence |
| 7 | Malformed phase heading/identity fails closed | `ta028-unit` 7, 33, 34 |
| 8 | Same-phase next task continues (no pause) | `ta028-unit` 8; integration same-phase |
| 9 | Different-phase next task → PAUSED `phase_boundary` | `ta028-unit` 9; integration 9/10/11/21 |
| 10 | Zero next-phase RunTask before resume | integration 9/10/11/21 |
| 11 | Resume starts frozen next task exactly once | integration 9/10/11/21 |
| 12 | Repeated phase-boundary after resume | integration 12 |
| 13 | Final plan task completes (not `phase_boundary`) | integration 8/13 |
| 14 | Operator pause precedence retained | integration 14 |
| 15 | Checkout synchronization pause wins first | integration 15 |
| 16 | Blocked/failure pause wins; phase boundary irrelevant | integration 16 |
| 17 | Boundary uses actual `selectEligibleTask`, not ordinal+1 | `ta028-unit` 17 |
| 18 | Mid-phase adoption starts selected next task | `ta028-unit` 18; integration 18 |
| 19 | Adoption at a phase edge starts the first next-phase task | `ta028-unit` 19; integration 19 |
| 20 | Continue-As-New checkpoint preserves phase mapping | `ta028-unit` F/20 |
| 21 | Replay preserves phase-boundary pause | integration 9/10/11/21 |
| 22 | Old history / v1 snapshot remains replayable | `ta028-unit` 22/23; committed replay corpus |
| 23 | Pre-TA028 checkpoint cannot manufacture phase proof | `ta028-unit` 23, 22/23 |
| 24 | Working-tree phase mutation after bind is irrelevant | `ta028-unit` 24 |
| 25 | Resume/start cannot inject phase or next task | `ta028-unit` G/25 |
| 26 | Real product plan `001` phase fixture + digest bind | `ta028-unit` 26 |
| 27 | Query exposes bounded `phaseBoundary` only at the edge | `ta028-unit` 27; integration 9 |
| 28 | Existing TA017/TA019/TA025/TA026/TA029 invariants remain green | `test:unit` / `test:integration` / `test:replay` |
| 29 | Non-phase H2 terminates active phase | `ta028-unit` 29 |
| 30 | H1 terminates active phase | `ta028-unit` 30 |
| 31 | H3 does not terminate active phase | `ta028-unit` 31 |
| 32 | H4/H5/H6 do not terminate active phase | `ta028-unit` 32 |
| 33 | Uppercase `PHASE` candidate fails malformed | `ta028-unit` 33 |
| 34 | Mixed-case `pHaSe` candidate fails malformed | `ta028-unit` 34 |
| 35 | Malformed phase H2 after a valid phase cannot inherit it | `ta028-unit` 35 |
| 36 | Ordinary H2 mentioning "phase" is not phase authority | `ta028-unit` 36 |
| 37 | Tasks before the first valid Phase fail closed | `ta028-unit` 37 |
| A | Tampered phaseKey after snapshot construction → digest mismatch | `ta028-unit` A |
| B | Missing phase on one TA028-native task → reject | `ta028-unit` B |
| E | Source phase P vs supplied Q → resolve fail-closed | `ta028-unit` E |
| F | Checkpoint phase metadata conflicting with frozen plan → reject | `ta028-unit` F/20 |
| G | Resume cannot inject nextPhaseKey/nextTaskKey | `ta028-unit` G/25 |

## Precedence (post-settlement)

Evaluated only after CommitTask success, TrustedTaskCompletion, and TA025
checkout synchronization proof (when required):

1. hard terminal / cancel-after-commit / orchestration invariant
2. existing blocked / retry-safe failed pause
3. `checkout_synchronization_required`
4. latched operator pause (`after_commit_before_next` / `operator_requested`)
5. `phase_boundary` (TA028)
6. same-phase Continue-As-New
7. campaign completed when no next eligible task exists

Do not rewrite a stronger reason as `phase_boundary`. After operator or
checkout resume, phase-boundary policy still applies before the next RunTask.

## Compatibility

- New binds produce `task-plan/v2` with required `phaseKey`.
- Pre-TA028 `task-plan/v1` snapshots remain decodable and Continue-As-New
  compatible. Continuation policy returns `continue` (no manufactured
  TA028 phase-boundary guarantee).
- Checkpoint schema stays `development-run-checkpoint/1|2|3`. Phase lives on
  the frozen plan snapshot. No new checkpoint version.
- No Temporal `patched()` marker for TA028: extra pause is skipped when the
  frozen snapshot has no phase authority, so old histories keep the same
  command stream.
- The live paused T100–T104 campaign MUST NOT be claimed to have TA028
  protection merely because this code is deployed.

## Out of scope

Token-budget, dollar-cost, wall-clock, provider-quota, context-window,
task-count, and daily-limit stop policies. They SHOULD layer later at
`evaluateCampaignContinuationPolicy` without changing RunTask atomicity.
