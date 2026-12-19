# TA009 coverage matrix

**Feature**: `002-agent-orchestration`  
**Phase**: TA009 — Deterministic validation Worker  
**Status**: Final acceptance correction pass (2026-08-04) — TA009→TA006 e2e,
nested evidence graph, porcelain rename, exit-127 domain, path containment,
execution-draft/2 production path, assemble source equality, worktree mutation

Executable gates against the TA009 production SUT (`runValidation` /
`assembleImplementationReport` on `agent-validation`, trusted WorkspaceRef /
ArtifactBinding re-verification, trusted TreeRevision measurement, execution-scoped
idempotency, discriminated `ValidationStageResult` /
`ImplementationReportCandidateEnvelope`).

| # | Scenario | Status | Location | FR / AC |
|---|----------|--------|----------|---------|
| 1 | `validation` Worker is real and Activity-only | **executable** | `ta009-validation.test.ts` | FR-011, AC-056 |
| 2 | Registers `runValidation`, `importContinuationValidation`, and `assembleImplementationReport` | **executable** | `ta009-validation.test.ts` | FR-011 |
| 3 | Validation Activity rejects malformed Temporal input | **executable** | `ta009-validation.test.ts` | FR-005 |
| 4 | Claimed scope ≠ trusted Temporal Activity scope fails closed | **executable** | `ta009-validation.test.ts` | FR-088,095 |
| 5 | Cross-scope WorkspaceRef rejected | **executable** | `ta009-validation.test.ts` | FR-080,088 |
| 6 | Raw filesystem path smuggling rejected | **executable** | `ta009-validation.test.ts` | FR-019 |
| 7 | Altered executor ArtifactBinding → `artifact_digest_mismatch` | **executable** | `ta009-validation.test.ts` | FR-093,095; AC-119 |
| 8 | Successful deterministic gates → `ValidationStageResult.passed` | **executable** | `ta009-validation.test.ts` | FR-016,094 |
| 9 | `passed.validationResult` ArtifactBinding over published bytes | **executable** | `ta009-validation.test.ts` | FR-093; AC-117 |
| 10 | Passed TreeRevision is trusted current Git revision | **executable** | `ta009-validation.test.ts` | FR-061 |
| 11 | Fake revision in command stdout cannot forge TreeRevision | **executable** | `ta009-validation.test.ts` | FR-061 |
| 12 | Required gate non-zero (implementation) → `failed_domain` | **executable** | `ta009-validation.test.ts` | FR-016; AC-006 |
| 13 | `failed_domain` → validation evidence; no impl source/report | **executable** | `ta009-validation.test.ts` | FR-016,054; AC-006 |
| 14 | Trusted spawn inability → `blocked_external` | **executable** | `ta009-validation.test.ts` | FR-066; AC-047 |
| 15 | `blocked_external` codes closed/canonical/sorted/non-empty (multi-code) | **executable** | `ta009-validation.test.ts` (`classifyValidationOutcome` + `decodeNonEmptyExternalBlockCodes`) | FR-068 |
| 16 | `blocked_external.measuredTreeRevision` trusted Git measurement | **executable** | `ta009-validation.test.ts` | FR-061; AC-087 |
| 17 | `failed_technical` explicit mapping (unexpected signal) | **executable** | `ta009-validation.test.ts` | FR-094 |
| 18 | Passed validation source → completed candidate | **executable** | `ta009-validation.test.ts` | FR-078,086 |
| 19 | Validation-blocked source → blocked candidate | **executable** | `ta009-validation.test.ts` | FR-078; AC-047 |
| 20 | Executor-blocked source → blocked candidate; no validationResult | **executable** | `ta009-validation.test.ts` | FR-074,086 |
| 21 | Completed cannot be assembled from executor-blocked | **executable** | decoder + tests | FR-064 |
| 22 | Completed cannot be assembled from blocked_external (typed) | **executable** | decoder + tests | FR-064 |
| 23 | Blocked cannot be assembled from validation/passed | **executable** | `ta009-validation.test.ts` | FR-064 |
| 24 | External codes survive stage/source/candidate/artifact exactly | **executable** | `ta009-validation.test.ts` | FR-098 |
| 25 | Raw report cannot inject trusted ExecutionScopeKey | **executable** | `ta009-validation.test.ts` | FR-075,078 |
| 26 | Raw report cannot inject TreeRevision | **executable** | `ta009-validation.test.ts` | FR-061,078 |
| 27 | Raw report cannot inject ArtifactBinding digest | **executable** | `ta009-validation.test.ts` | FR-093 |
| 28 | Raw report cannot select candidate source branch | **executable** | `ta009-validation.test.ts` | FR-078,086 |
| 29 | Raw report is not AgentPolicyVersion authority | **executable** | `ta009-validation.test.ts` | FR-075 |
| 30 | Candidate policyVersion structurally decodable (TA006 mismatch reachable) | **executable** | `ta009-validation.test.ts` | FR-075 |
| 31 | Validation result bytes ≠ binding.digest → mismatch | **executable** | `ta009-validation.test.ts` | AC-119 |
| 32 | Same validation key + same input digest reuses result | **executable** | `ta009-validation.test.ts` | FR-018,110 |
| 33 | Same validation key + different digest → `orchestration_invariant_failed` | **executable** | `ta009-validation.test.ts` | FR-095,110 |
| 34 | Same assemble key + same input digest reuses result | **executable** | `ta009-validation.test.ts` | FR-018,110 |
| 35 | Same assemble key + different digest fails closed | **executable** | `ta009-validation.test.ts` | FR-110 |
| 36 | Different ExecutionScopeKey does not reuse TA009 records | **executable** | `ta009-validation.test.ts` | FR-088; AC-116 |
| 37 | Corrupted persisted cached output rejected (validation + assemble) | **executable** | `ta009-validation.test.ts` | FR-110 |
| 38 | Large command output bounded; out of Temporal Activity result | **executable** | `ta009-validation.test.ts` | FR-019 |
| 39 | Validation evidence does not persist credential values | **executable** | `ta009-validation.test.ts` | FR-035; AC-065 |
| 40 | Timeout removes same-process-group stubborn descendant | **executable** | `ta009-validation.test.ts` | FR-022 |
| 40b | Deliberate setsid/new-process-group escape is TA013 deployment boundary | **documented** | `ta009-validation.test.ts` + Notes | TA013 |
| 41 | Existing TA006 validation tests remain green | **executable** | `npm run test:unit` | TA006 |
| 42 | Existing TA007 storage/workspace tests remain green | **executable** | `npm run test:unit` | TA007 |
| 43 | Existing TA008 executor tests remain green | **executable** | `npm run test:unit` | TA008 |
| 44 | `git diff --check` passes | **executable** | CI / local gate | RV-TEST-005 |

### Correction-pass regressions (must fail against prior TA009)

| Scenario | Status | Location |
|----------|--------|----------|
| stderr "docker…; normative conflict" + exit 1 → `failed_domain` | **executable** | `ta009-validation.test.ts` |
| Gate `log` is real ArtifactBinding; report `output_ref` equals `log.ref` | **executable** | `ta009-validation.test.ts` |
| `not_run` has `output_ref: null` / no log binding | **executable** | `ta009-validation.test.ts` |
| Gate-log byte tamper → `artifact_digest_mismatch` | **executable** | `ta009-validation.test.ts` |
| Unsupported required command cannot yield `passed` | **executable** | `ta009-validation.test.ts` |
| Hostile `NODE_OPTIONS` not forwarded | **executable** | `ta009-validation.test.ts` |
| passed artifact + blocked_external source rejected | **executable** | `ta009-validation.test.ts` |
| blocked artifact + passed source rejected | **executable** | `ta009-validation.test.ts` |
| Differing externalBlockCodes / TreeRevision rejected | **executable** | `ta009-validation.test.ts` |
| Workspace measurement field mismatches rejected | **executable** | `ta009-validation.test.ts` |
| Stale cached TreeRevision after worktree dirty rejected | **executable** | `ta009-validation.test.ts` |
| Trusted `initial_git_state.clean === true` (TA007) | **executable** | `ta009-validation.test.ts` |
| Blocker category mapping from trusted codes | **executable** | `ta009-validation.test.ts` |
| Orchestration taskKey rejects `T009`/`POLICY-*`; AgentReportTaskId accepts them | **executable** | `ta009-acceptance.test.ts` |
| TA009→TA006 e2e split identity (`taskKey=demo-task`, `reportTaskId=T009`) | **executable** | `ta009-acceptance.test.ts` |
| Hostile executor `required:false`/`output_ref` cannot enter trusted commands | **executable** | `ta009-acceptance.test.ts` |
| Gate-log logMeta stream metadata corruption fails closed | **executable** | `ta009-acceptance.test.ts` |
| Non-empty `generated_artifacts` + `unsatisfied` survive TA006 | **executable** | `ta009-acceptance.test.ts` |
| Nested gate-log tamper → cache reuse `artifact_digest_mismatch` | **executable** | `ta009-acceptance.test.ts` |
| Nested gate-log tamper → assemble `artifact_digest_mismatch` | **executable** | `ta009-acceptance.test.ts` |
| Real Git rename into/out of family selects gates | **executable** | `ta009-acceptance.test.ts` |
| Spawned exit 127 → `failed_domain` (not blocked_external) | **executable** | `ta009-acceptance.test.ts` |
| Path traversal / symlink-escape command grammars rejected | **executable** | `ta009-acceptance.test.ts` |
| TA008 structured outcome → draft/2 → assemble → TA006 | **executable** | `ta009-acceptance.test.ts` |
| Assemble cache source field mutations → `orchestration_invariant_failed` | **executable** | `ta009-acceptance.test.ts` |
| Validation-mutated worktree cannot return `passed` | **executable** | `ta009-acceptance.test.ts` |

## Acceptance scenario mapping

| AC | Coverage |
|----|----------|
| AC-ORCH-006 | #12–13 `failed_domain` → no implementation report |
| AC-ORCH-047 | #14–16, #19 blocked_external → blocked implementation |
| AC-ORCH-056 | #1–2, role separation; assemble not on report-validator |
| AC-ORCH-065 | #39 child env strips model credentials; no model invocation |
| AC-ORCH-087 | #16 trusted measured revision on blocked_external |
| AC-ORCH-117 | #9 validationResult digest via ArtifactBinding |
| AC-ORCH-119 | #7, #31 artifact_digest_mismatch |

## Deferred (not TA009)

| Item | Owner |
|------|-------|
| `runReviewer` / pre-model evidence equality | TA010 |
| Correction loop / `runCorrection` | TA011 |
| CommitTaskWorkflow / automatic commits | TA012 |
| Ansible / TLS / mTLS / container egress / cgroup process containment | TA013 |
| Full `RunTaskWorkflow` validation wiring | later |
| Network/mount RO enforcement for validation worktree | TA013 deployment |

## Notes

- Required gates are the union of trusted task-named / checkpoint / quickstart
  command identities (safe argv grammars) + edited-path family rules from
  **live** `git status -z --porcelain` on the owned worktree
  (`.agent/policies/testing.md`). Unsupported required identities fail closed
  (`failed_technical`) and are never silently dropped.
- stderr/stdout are evidence only. `ExternalWorkflowBlockCode` comes from trusted
  wrapper conditions (spawn_error, trusted preflight) — never subprocess text or
  post-spawn exit 127. Nested `gate.log` ArtifactBindings are re-verified on every
  trusted validation-result consumer.
- TreeRevision is measured by `measureTrustedTreeRevision` after gates; command
  stdout cannot supply the returned revision.
- Gate logs bind through actual `ArtifactStore` ArtifactBindings inside
  `validation-result/1`; report `output_ref` uses those opaque refs.
- `observedPolicyVersion` on assemble is trusted assembly-owned SemVer; closed
  equality remains in TA006 `validateImplementationReport`.
- Idempotency keys: `<scope>:validation:<attempt>` and `<scope>:assemble:<attempt>`.
- Cache hits re-decode artifacts and remeasure TreeRevision / reverify source
  bindings against the **current** input.
- #40 covers timeout + same-process-group cleanup only. A subprocess that
  deliberately creates a new session/process group is outside POSIX
  process-group kill and is a TA013 container/cgroup deployment control — not
  claimed as TA009 cancellation coverage.
- Orchestration toolchain baseline: Node `>=26 <27` (exact version in the root `.nvmrc`), npm not constrained.
