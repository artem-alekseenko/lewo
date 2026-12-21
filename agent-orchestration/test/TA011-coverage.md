# TA011 coverage matrix

Maps TA011 acceptance criteria to executable tests. Items marked **deferred** are
genuinely future-phase (TA012+) — not omitted for convenience.

| Scenario | Required result/invariant | Executable coverage |
| -------- | ------------------------- | ------------------- |
| Initial happy path | validation passes → implementation validated → review accepted → `ReadyForCommit` | `integration/ta011-pipeline.integration.test.ts` (`happy`) |
| One `changes_required` | fresh correction → validation → fresh logical review snapshot → accepted | `ta011-pipeline` (`one_changes_required`) |
| `failed_domain` | no implementation report for failed iteration; correction path entered | `ta011-pipeline` (`failed_domain_then_accept`; `assembleCalls === 1`) |
| Three corrections used | exactly three correction executions allowed under historical 1.0.0 | `ta011-unit` admission; `ta030-unit` PASS-7; committed replay |
| Correction trigger at policy limit | 1.0.0 replay keeps its historical bound; current 1.4.0 permits 10 complete passes, then blocks without another spawn | `ta011-pipeline` (`corrections_to_current_limit`); `ta030-unit` PASS-7 |
| Executor invalid render then valid | render `0 → 1`; no correction/logical-attempt increment | `ta011-pipeline` (`executor_invalid_then_valid`) |
| Executor invalid through current render limit | terminal `execution_draft_invalid` | `ta011-pipeline` (`executor_invalid_to_current_limit`) |
| Reviewer invalid then valid | same logical review and same snapshot | `ta011-pipeline` (`reviewer_invalid_then_valid`) |
| Reviewer invalid through current render limit | terminal `review_result_invalid` | `ta011-pipeline` (`reviewer_invalid_to_current_limit`) |
| Executor external block | measure workspace revision before blocked implementation assembly; ExternalBlocked terminal | `ta011-pipeline` (`executor_external_block`; `measureCalls === 1`, `assembleCalls === 1`, `validationCalls === 0`) |
| Validation external block | blocked source → impl validate → snapshot → reviewer → review validate → ExternalBlocked | `ta011-pipeline` (`validation_external_block`) |
| Blocked implementation + impossible accepted review | rejected, never `ReadyForCommit` | `ta011-pipeline` (`blocked_impl_impossible_accepted`) |
| Infrastructure retry | same idempotency identity; no logical/correction/render counters changed | `ta011-pipeline` (`infra_retry_then_success`: retryable `assembleImplementationReport` failure; assembleCalls=2, counters stay 0; `runValidation` is single-attempt); also `ta011-correction-service` reuse |
| Infrastructure retry after physical claim | no duplicate model spawn | `ta011-correction-service` spawn count |
| Correction trigger artifact digest mutation | fail before correction model invocation → `artifact_digest_mismatch` | `ta011-correction-service` |
| Same correction key + same digest | reuse | `ta011-correction-service` |
| Same correction key + different canonical input digest | fail closed | `ta011-correction-service` |
| Correction reviewer snapshot | new logical correction review receives fresh `ReviewSnapshotRef` | `ta011-pipeline` (`one_changes_required`; `snapshotPrepares === 2`) |
| Reviewer render retry | does not create a fresh snapshot | `ta011-pipeline` (`reviewer_invalid_then_valid`; `snapshotPrepares === 1`) |
| Stale implementation binding metadata | `orchestration_invariant_failed` (not digest) | `ta011-unit` terminal provenance |
| Different evidence-set metadata digest | `orchestration_invariant_failed` | `ta011-unit` |
| TreeRevision mismatch | `review_revision_mismatch` | `ta011-unit` |
| Stale/different review snapshot | cannot form `ReadyForCommit` → `orchestration_invariant_failed` | `ta011-unit` |
| Artifact byte digest mismatch | `artifact_digest_mismatch` via ArtifactStore.verify | `ta011-correction-service` |
| Cancellation during executor | process/workspace cleanup + cancellation auth cleanup, no ready result | `ta011-pipeline` (`cancel_during_executor`) |
| Cancellation during validation | CancelledResult + cleanup | `ta011-pipeline` (`cancel_during_validation`) |
| Live queries while Workflow open | `getRunStatus` / `getCurrentStage` / `getAttemptSummary` / `getArtifactRefs` asserted before completion | `ta011-pipeline` (`live_queries_during_validation`) |
| Cleanup failure after ReadyForCommit | still exact `ReadyForCommitResult`; cleanup attempted | `ta011-pipeline` (`cleanup_fails_after_ready`) |
| Cleanup failure after Cancelled | still exact `CancelledResult`; workspace cleanup attempted; independent cancellation authorization cleanup also attempted (`cancellationAuthCleanupCalls === 1`) despite workspace cleanup failure | `ta011-pipeline` (`cleanup_fails_after_cancel`) |
| Cancellation auth cleanup failure | still exact `CancelledResult`; cancellation auth cleanup attempted | `ta011-pipeline` (`cancellation_auth_cleanup_fails`) |
| ReadyForCommit retains snapshot auth after workspace cleanup | authorization openable; SnapshotObject untouched | `ta011-correction-service` cleanup separation |
| Cancellation auth cleanup | removes run-local authorization; SnapshotObject untouched | `ta011-correction-service` cleanup separation |
| Correction evidence secret/path sanitization | Bearer/JSON/api-key/exact credential/absolute paths redacted | `ta011-unit` sanitization |
| Malformed TaskContextProvider commands | fail on first load via `decodeTrustedTaskContext` | `ta011-correction-service` |
| Old TA005 histories | replay successfully under TA011 code | `replay/run-task-workflow.replay.test.ts` + patch `ta011-full-pipeline-v1` |
| New TA011 history | replay successfully | `run-task-ta011-happy.history.json` via `scripts/generate-ta011-replay-fixture.cjs`; `test:replay` |
| Malicious/raw model output | cannot choose Workflow transition | typed Activity outcomes + report-validator rejection path; TA010/TA006 |
| Orchestration worker | remains Workflow-only | `ta011-pipeline` + `run-task-workflow.integration` + worker options asserts |
| Workflow bundle | no forbidden filesystem/process/model dependencies | workflowsPath bundle + typecheck; Activity proxies use `import type` |
| `loadTaskContext` trusted metadata | not from caller/LLM/taskKey guess | `ta011-correction-service` MapTaskContextProvider |
| Correction identity includes render | `<scope>:correction:<n>:render:<r>` | `ta011-unit` + docs sync (`plan.md` / `data-model.md`) |

## Deferred (future phase)

| Item | Phase |
| ---- | ----- |
| Automatic `git commit` / push / next-task | TA012 |
| `authorizeRerun` Client path | **TA014** — see `TA014-coverage.md` |
| Production Ansible / TLS / cgroups / container isolation | TA013 |

## Notes

- Pre-TA011 cancellation histories remain authoritative for replay compatibility.
- Domain outcomes (`failed_domain`, `render_invalid`, report-validation rejection) are
  typed successful Activity results (or whitelisted non-retryable ApplicationFailure),
  not Temporal infrastructure retries.
- Classifier table (Workflow terminal builders vs Activity/storage):
  - actual byte/digest mismatch (ArtifactStore.verify / auth payload rehash) → `artifact_digest_mismatch`
  - TreeRevision mismatch → `review_revision_mismatch`
  - cross-object metadata/provenance mismatch → `orchestration_invariant_failed`
