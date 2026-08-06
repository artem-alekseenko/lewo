# TA012 coverage matrix

Maps the 40 TA012 acceptance cases to executable tests. Items marked **deferred**
are genuinely unreachable in this phase (or covered only indirectly) — not omitted
for convenience.

| # | Scenario | Required result/invariant | Executable coverage |
| - | -------- | ------------------------- | ------------------- |
| 1 | Happy path commit | commit tree == acceptedRevision; sole parent == trusted base; target ref == commitRevision | `integration/ta012-commit.integration.test.ts` (`happy path`); also `ta012-unit` happy commit |
| 2 | Worktree changed/removed after acceptance | cannot change committed tree; snapshot is authority | `ta012-unit` (`worktree removed still commits via snapshot`) |
| 3 | Different target HEAD after acceptance | `commit_ref_conflict`; no ref mutation | `ta012-unit` (`ref conflict`) |
| 4 | Caller cannot override acceptedRevision | decode rejects forbidden field | `ta012-unit` + `integration` Workflow decoder |
| 5 | Caller cannot choose target ref | decode rejects `targetRef` | `ta012-unit` + `integration` Workflow decoder |
| 6 | Caller cannot choose baseRevision | decode rejects `baseRevision` | `ta012-unit` + `integration` Workflow decoder |
| 7 | Caller cannot choose commit message | decode rejects `commitMessage` | `ta012-unit` (forbidden overrides) |
| 8 | Caller cannot choose repository path | decode rejects `repositoryRoot` / `workspacePath` | `ta012-unit` (forbidden overrides) |
| 9 | Wrong source Workflow ID vs Ready task/scope | `orchestration_invariant_failed` | `ta012-unit` (Activity scope) |
| 10 | Wrong source firstExecutionRunId / commit Workflow identity | rejected at Activity scope | `ta012-unit` + `integration/ta012-commit` |
| 11 | Cross-scope ReadyForCommit | rejected | `ta012-unit` (Activity scope) |
| 12 | Tampered acceptedRevision | fail closed (`review_revision_mismatch`) | `ta012-unit` (provenance) |
| 13 | acceptedRevision ≠ reviewedTreeRevision | `review_revision_mismatch` | `ta012-unit` (provenance) |
| 14 | Stored ReviewSnapshot authorization digest tampered | `artifact_digest_mismatch` | `ta012-unit` (auth tamper) |
| 15 | Wrong snapshotId / digest / tree / content / workspace / base / repo | fail closed before ref mutation | `ta012-unit` (independent authorization tampers) |
| 16 | Missing retained authorization | `commit_authorization_invalid` | `ta012-unit` |
| 17 | Implementation ArtifactBinding bytes tampered | `artifact_digest_mismatch` | `ta012-unit` |
| 18 | Review ArtifactBinding bytes tampered | `artifact_digest_mismatch` | `ta012-unit` |
| 19 | Evidence item bytes/digest changed | `artifact_digest_mismatch` | `ta012-unit` |
| 20 | ReviewerEvidenceSet digest changed | `commit_authorization_invalid` | `ta012-unit` |
| 21 | Old cleanup tombstone v1 cannot authorize commit | `commit_authorization_invalid` | `ta012-unit` |
| 22 | Cleanup tombstone v2 + authorization v2 base binding | parent == `authorization.sourceBaseRevision` | `ta012-unit` (v2 happy + forged tombstone rejection) |
| 23 | Repository config mismatch | `orchestration_invariant_failed` | `ta012-unit` |
| 24 | Configured ref malformed/non-head | `git check-ref-format` + `refs/heads/*` at config load | `ta012-unit` (config) |
| 25 | Retry after commit object before update-ref | same commit OID | `ta012-unit` (crash windows) |
| 26 | Retry after ref update before Activity result | `recovered` via `afterUpdateRef` fault; no second branch commit | `ta012-unit` (crash windows) |
| 27 | Same commit idempotency key + different digest | fail closed | `ta012-unit` |
| 28 | Cached successful commit output reuses | exact same result | `ta012-unit` |
| 29 | Exact deterministic trusted message | matches `buildTrustedCommitMessage` | `ta012-unit` (happy commit) |
| 30 | Exact configured author/committer | identity lines match config | `ta012-unit` (happy commit) |
| 31 | Commit timestamp stable across Activity retries | same OID after crash-before-ref | `ta012-unit` (#25) |
| 32 | Commit has exactly one parent | `parents.length === 1` | `ta012-unit` (happy commit) |
| 33 | No Git push | `git-commit.ts` has no push; local commit only | `ta012-unit` (no push) |
| 34 | Commit Worker Activity-only on `agent-commit` | worker options assert | `ta012-unit` |
| 35 | Orchestration Worker Workflow-only | worker options assert | `ta012-unit` |
| 36 | Existing TA011 replay history still passes | unchanged fixture | `test:replay` + `REQUIRED_TA011_REPLAY_FIXTURES` |
| 37 | TA012 CommitTaskWorkflow replay fixture | `commit-task-ta012-happy.history.json` | `scripts/generate-ta012-replay-fixture.cjs` + `test:replay` |
| 38 | Cancellation racing irreversible commit | barrier after Activity entered → cancel → still `committed` | `integration/ta012-commit` |
| 39 | Stale accepted run never silently reparented | `commit_ref_conflict` when HEAD moved; forged tombstone rejected | `ta012-unit` (#3 + forged tombstone) |
| 40 | Exact accepted SnapshotObject used after workspace removed | commit succeeds with worktree gone | `ta012-unit` (#2) |

## Additional executable trust boundaries

| Scenario | Executable coverage |
| -------- | ------------------- |
| Trusted Client exact source-result lookup (`startCommitTaskWorkflow`) | `integration/ta012-commit` (`TA012 trusted Client startCommitTaskWorkflow`) |
| Workflow-level strict decoder (before Activity) | `integration/ta012-commit` (`Workflow decoder rejects…`) |
| Snapshot authorization v2 base binding | `ta012-unit` + `prepareReviewSnapshot` |
| Authorization v1 cannot commit | `ta012-unit` |
| Forged tombstone base rejection (incl. moved branch) | `ta012-unit` |
| Real crash-after-ref-before-persist (`afterUpdateRef`) | `ta012-unit` |
| Deterministic cancellation race (entered/release barrier) | `integration/ta012-commit` |
| Git-native ref validation (`git check-ref-format`) | `ta012-unit` (config) |
| Locale-stable CAS conflict classification (`LC_ALL=C` + reread) | `src/commit/git-commit.ts` + `ta012-unit` ref conflict |
| Authority freeze: same config crash-before-ref → same OID | `ta012-unit` (authority freeze) |
| Authority freeze: author / committer / targetRef / message drift → `orchestration_invariant_failed` | `ta012-unit` (authority freeze) |
| Authority freeze: afterUpdateRef + identical config → recovered | `ta012-unit` (authority freeze) |
| Commit Activity options: `startToCloseTimeout=10m`, no `heartbeatTimeout` | `ta012-unit` (schedule options) |

## Deferred

| Item | Reason |
| ---- | ------ |
| Live `git push` network denial | No push API exists; source assertion (#33) is the authoritative proof |

## Notes

- Fault-injection hooks (`afterCommitObjectCreated` / `beforeUpdateRef` / `afterUpdateRef`) cover crash windows without weakening production paths when unset.
- Parent authority is `authorization.sourceBaseRevision` (v2 digest-bound). Cleanup tombstone v2 is a mandatory second consistency check, not sole parent authority.
- Classifier: digest/auth byte mismatch → `artifact_digest_mismatch`; TreeRevision mismatch → `review_revision_mismatch`; provenance/identity → `commit_authorization_invalid` / `orchestration_invariant_failed`; stale HEAD → `commit_ref_conflict`.
- CommitTaskWorkflow execution freezes semantic commit authority through LocalIdempotencyStore canonical authority binding. Worker configuration drift during the same commit execution cannot silently change target ref or commit identity. The canonical digest binds `CommitAcceptedRevisionInput` + `CommitExecutionAuthorityV1` (`repositoryKey`, `targetRef`, author/committer identity, trusted commit message).