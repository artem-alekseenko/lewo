# TA017 Autonomous Commit + TrustedTaskCompletion — Coverage Matrix

**Status:** TA017 accepted.
TA014–TA016 remain accepted. TA018 not started.

Scope: canonical `TrustedTaskCompletion` causal proof, supervisor-owned
`CommitTaskWorkflow`, irreversible commit settlement, Continue-As-New
checkpoint, eligibility on trusted completions only, and Event History /
replay safety (CAN source + continuation).

| scenario | invariant | test name/file | result semantics |
|---|---|---|---|
| A | TA016 Ready replay without patch marker stays `ready_for_explicit_commit` | `REQUIRED_TA016_REPLAY_FIXTURES` + `test:replay` | no CommitTask on old history |
| B | Single-task happy: RunTask → Ready → Commit → completion → campaign completed | integration B | `outcome: completed` |
| C | Two independent tasks; t002 base = t001 committedRevision; CAN | integration C/R/S/Y | 2 RunTask + 2 Commit; 2 completions |
| D | Dependency: t002(depends:t001) only after t001 completion | integration D | ordered completions |
| E | ReadyForCommit alone does not complete | unit E | builder requires CommittedResult |
| F | Markdown / executor / reviewer claims are non-authority | unit F | rejected / omitted |
| G | Commit failed → no completion, no next task, no CAN | integration G | `failed`/`commit` |
| H | Malformed CommitTask result → fail closed | integration H | `commit_result_invalid` |
| I–O | Commit identity mismatches fail closed | unit I–O + integration I–O | `commit_identity_mismatch` |
| P | `commitWorkflowId` from `sourceFirstExecutionRunId` only | unit P | `buildCommitWorkflowId` |
| Q | `commitRunId` / `completedAtUtc` absent from equality | unit Q | shape / equality |
| R | Next task receives committedRevision, never acceptedRevision | integration C/R | base chain |
| S | `planSourceRevision` frozen across commits | integration S | unchanged |
| T | Forged continuation on brand-new start rejected | integration T + unit classifier | fail closed before child |
| U | Initial/continuation discrimination (production classifier) | unit `classifyDevelopmentRunInvocation` | fail closed |
| V | Forged / duplicate / wrong-digest checkpoint rejected | unit V | checkpoint invalid |
| W | Invalid deterministic completion order rejected | unit W | prefix assert |
| X | `executionBaseRevision` ≠ last committedRevision rejected | unit X | checkpoint invalid |
| Y | CAN only after both children terminal | integration Y | history order |
| Z | No full task/report bodies in DevelopmentRun history | integration Z + fixture | sentinel absent |
| AA | Continued-task `uuid4()` correlation passes RunTask decoder | integration AA | UUID v4 |
| AB | All-completed → typed completed, no extra child | integration AB | `completed` |
| AC | Partial impossible `none_eligible` → invariant | unit eligibility + workflow | `none_eligible_partial` |
| AD | RunTask child conflict fail closed | integration AD | `child_start_failed` |
| AE | CommitTask child conflict fail closed; no adopt | integration AE | `commit_child_start_failed` |
| AF | Worker restart during TASK_RUNNING resumes | integration AF | one completion |
| AG | Worker restart during COMMIT_RUNNING → one completion | integration AG | same commit child |
| AH | `development:result` follows CAN chain | integration AH | final completed |
| AI | `development:query` without Run ID → current continued exec | integration AI | live status |
| AJ | TA004–TA016 regression green | `npm run check` | pass |
| AK | TA017 CAN source + continuation fixtures; TA016 retained | `REQUIRED_TA017_*` + discovery | both required |
| AL–AP | Failed CommitTask provenance mismatches | unit + integration AL–AP | `commit_identity_mismatch` (not kind=commit) |
| AQ | Valid failed CommitTask (required source IDs only) | integration AQ | `failed`/`commit` |
| AR | Valid failed CommitTask (all matching optionals) | integration AR | `failed`/`commit` |
| AS | Cancel during COMMIT_RUNNING → settle then cancelled-after-commit | integration AS | `cancelled`/`after_commit`; no CAN; no next task |
| AT | Cancel during COMMIT_RUNNING + typed commit failure | integration AT | `failed`/`commit`; no completion; no CAN |

## Explicit invariants

| invariant | evidence |
|---|---|
| Patch `ta017-autonomous-loop-v1` | Workflow Ready fork; TA016 replay marker-absent |
| Canonical completion fields only | `TrustedTaskCompletion` + decoder exact keys |
| Supervisor-owned commit | `startChild(CommitTaskWorkflow)` after Ready |
| Commit settlement is irreversible | `CancellationScope.nonCancellable` around start+await; parent cannot close before CommitTask terminal |
| Cancel after successful settlement | `DevelopmentRunCancelledAfterCommitResult`; retains TrustedTaskCompletion; no CAN |
| Cancel before settlement begins | Closes via RunTask await path without starting CommitTask |
| Checkpoint Continue-As-New | `DevelopmentRunCheckpoint` + derived size bound (`DEVELOPMENT_RUN_CHECKPOINT_MAX_BYTES`) |
| Capacity before side effects | `proveDevelopmentRunCampaignPayloadCapacity` on initial start; `campaign_payload_capacity_exceeded` |
| No completion injection on start | `classifyDevelopmentRunInvocation` |
| CommitFailedResult provenance | `assertCommitTaskResultProvenance` before committed/failed branch |
| TA017 replay covers both CAN sides | `development-run-ta017-can-source` + `…-can-continuation` |

## Architecture reminder

```text
TrustedPlanSnapshot
  → select eligible (TrustedTaskCompletion projection)
  → prove definition
  → RunTaskWorkflow
  → ReadyForCommit
  → [patched] irreversible CommitTask settlement scope
  → TrustedTaskCompletion
  → Continue-As-New | CAMPAIGN_COMPLETE | cancelled-after-commit
```
