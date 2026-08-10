# TA014 coverage matrix

Maps Auditable Authorized Rerun (`authorizeRerun` / `workflow:rerun`) acceptance
scenarios to executable tests. Globally content-addressed `SnapshotObject` reuse
remains legal under existing TA007–TA013 contracts and is not re-proven here.

**Status:** implementation complete; awaiting human acceptance.

| # | Scenario class | Required result/invariant | Executable coverage |
| - | -------------- | ------------------------- | ------------------- |
| A1 | Ordinary start policies unchanged | `REJECT_DUPLICATE` + `FAIL` | `ta014-unit` (A) + `start-boundary` + `integration/workflow-start-identity` |
| A2 | Ordinary start still uses REJECT_DUPLICATE at Temporal call | captured start options | `ta014-unit` (A) |
| A3 | Ordinary start after closed execution rejected | fail-closed; not authorizeRerun | `integration/ta014-authorize-rerun` (A) + `workflow-start-identity` |
| B | Authorized rerun happy path | same workflowId; new Run ID; fresh UUIDv4 correlation; new ExecutionScopeKey; baseRevision = configured tip | `ta014-unit` (B) + `integration/ta014-authorize-rerun` (B) |
| C | Open execution rejection | typed `execution_open`; no replace/terminate/Signal/second start | `ta014-unit` (C RUNNING/PAUSED) + `integration/ta014-authorize-rerun` (C) |
| C2 | Start-race open convergence | describe closed → `WorkflowExecutionAlreadyStartedError` → same typed `execution_open` | `ta014-unit` (start-race) |
| D | Caller authority rejection (decoder) | forbidden `requestCorrelationId` / `baseRevision` / `targetRef` / unknown keys | `ta014-unit` (D) |
| D2 | CLI exact flag boundary | unknown `--foo` and authority flags rejected by `parseAuthorizeRerunCliArgv` | `ta014-unit` (CLI exact flag boundary) |
| E1 | Tip unchanged without commit | baseRevision = A | `ta014-unit` (E tip A) + integration happy path |
| E2 | Tip advances A→B after trusted commit | baseRevision = B (no stale prior-input fallback) | `ta014-unit` (E tip B) |
| F1 | Unknown repository / invalid binding | fail-closed | `ta014-unit` (F) |
| F2 | Missing target ref / non-git root | fail-closed | `ta014-unit` (F) |
| F3 | Second authorizeRerun while open | typed `execution_open` | `integration/ta014-authorize-rerun` (F) |
| G | Execution-scope isolation | new correlation ⇒ new scope; prior LocalIdempotencyStore not reused | `ta014-unit` (G) + integration scope inequality |
| H | Audit linkage | structured operator audit record in authorizeRerun JSON response; Run IDs observational | `ta014-unit` (H) + `integration/ta014-authorize-rerun` (H) |
| S1 | Terminal-status positive allowlist | COMPLETED/FAILED/CANCELLED/TERMINATED/CONTINUED_AS_NEW/TIMED_OUT eligible | `ta014-unit` (status allowlist + per-status start) |
| S2 | Open statuses | RUNNING/PAUSED → typed `execution_open`, no start | `ta014-unit` |
| S3 | Unclassifiable statuses | UNKNOWN / UNSPECIFIED / synthetic future → `orchestration_invariant_failed`, no start | `ta014-unit` |

## Prior-execution status model (fail-closed)

```text
known-terminal  → closed (authorizeRerun eligible)
known-open      → AuthorizeRerunRejectionError code=execution_open
anything-else   → orchestration_invariant_failed
```

Not implemented: `not-open ⇒ closed`.

## Typed open-execution rejection

`AuthorizeRerunRejectionError` / `AuthorizeRerunRejectionCode = "execution_open"`.

Both paths converge to the same code:

1. describe observes RUNNING/PAUSED
2. describe closed → start races → `WorkflowExecutionAlreadyStartedError`

CLI renders `{ authorizeRerunRejectionCode, message }`. Temporal exception classes
are not the public operator contract.

## CLI input boundary

`parseFlags` permits arbitrary keys. `workflow:rerun` enforces an exact allowed set
via `parseAuthorizeRerunCliArgv`:

```text
repository-key
task-key
orchestration-policy-version
policy-version
```

Unknown flags (including `--request-correlation-id`, `--base-revision`,
`--target-ref`, `--workflow-id`, `--run-id`, `--repository-root`, `--foo`) fail
before Temporal start.

## Audit semantics

TA014 emits a structured operator audit record as part of the authorizeRerun /
`workflow:rerun` JSON response. Temporal Run IDs are observational. No separate
durable audit database is introduced (no stronger 365-day audit subsystem claimed
by this phase).

## Non-goals (not covered as product features)

| Item | Reason |
| ---- | ------ |
| TA015 / TrustedPlanSnapshot / DevelopmentRunWorkflow | capability `003` |
| Automatic commit / next-task / push / PR | out of TA014 |
| Signal-on-closed-Workflow rerun | explicitly forbidden |
| Broad Client Git mutation | tip resolution reuses read-only `readRefCommit` only |

## Trusted Git seam (implementation)

`authorizeRerun` resolves `baseRevision` via:

1. `loadAuthorizedRerunBaseAuthority` — `LEWO_REPOSITORY_KEY` + `LEWO_REPOSITORY_ROOT` + `LEWO_COMMIT_TARGET_REF` (same binding surface as TA012 commit; no artifact/author capability load)
2. `ConfigRepositoryRegistry.resolve(repositoryKey)` — unknown key fails closed
3. `readRefCommit(repositoryRoot, configuredTargetRef)` — existing TA012 read-only helper

No new database, generic Git service, or Client mutation API.
