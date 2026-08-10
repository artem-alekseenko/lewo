# TA007 coverage matrix

**Feature**: `002-agent-orchestration`  
**Phase**: TA007 — Workspace + ArtifactStore + snapshots
**Status**: **Accepted** — TA007 acceptance review complete (2026-08-04).

Executable gates against the TA007 production SUT (filesystem ArtifactStore,
execution-scoped LocalIdempotencyStore, workspace Activities, global
SnapshotObject store, run-local ReviewSnapshot authorization, canonical
`AuthorizationDigest` / `SourceBindingDigest` / activity keys).

| # | Scenario | Status | Location |
|---|----------|--------|----------|
| 1 | ArtifactRef opaque, not filesystem path | **executable** | `ta007-artifact-store.test.ts` |
| 2 | Atomic publish digest = exact persisted bytes | **executable** | `ta007-artifact-store.test.ts` |
| 3 | Mutated artifact bytes detected | **executable** | `ta007-artifact-store.test.ts` |
| 4 | Path traversal logical IDs cannot escape root | **executable** | `ta007-artifact-store.test.ts` |
| 5 | Symlink escape rejected | **executable** | `ta007-artifact-store.test.ts` |
| 6 | Raw task/repository/correlation not run dir names | **executable** | `ta007-artifact-store.test.ts` |
| R1 | Concurrent atomic publish same bytes → reuse | **executable** | `ta007-artifact-store.test.ts` |
| R2 | Concurrent atomic publish different bytes → no overwrite | **executable** | `ta007-artifact-store.test.ts` |
| R3 | Leaf symlink cannot be read/published outside root | **executable** | `ta007-artifact-store.test.ts` |
| R4 | Full-write publishes complete large buffer | **executable** | `ta007-artifact-store.test.ts` |
| R27 | Atomic final mode / same-byte safe reuse / unsafe existing mode | **executable** | `ta007-artifact-store.test.ts` |
| R27b | SnapshotObject final has no write bits | **executable** | `ta007-artifact-store.test.ts` |
| R28 | Storage-root / internal-dir permissions (`0777` reject, `0750` accept) | **executable** | `ta007-artifact-store.test.ts` |
| 7 | Same key + same digest → output reuse | **executable** | `ta007-idempotency-store.test.ts` |
| 8 | Same key + different digest → `orchestration_invariant_failed` | **executable** | `ta007-idempotency-store.test.ts` |
| 9 | Store re-instantiation reuses record | **executable** | `ta007-idempotency-store.test.ts` |
| 10 | Two ExecutionScopeKeys do not collide | **executable** | `ta007-idempotency-store.test.ts` |
| R23 | Cached Activity outputs are not authority (all 4 Activities + fail-closed) | **executable** | `ta007-idempotency-store.test.ts` |
| R23b | Cached measurement unsafe attempt / invalid UUID / invalid taskKey rejected | **executable** | `ta007-idempotency-store.test.ts` |
| R24 | Concurrent idempotency commit same identity converges; no dual authority | **executable** | `ta007-idempotency-store.test.ts` |
| 11 | prepareWorkspace opaque WorkspaceRef | **executable** | `ta007-workspace.test.ts` |
| 12 | Detached worktree at exact base revision | **executable** | `ta007-workspace.test.ts` |
| 13 | Tracked content modification independently changes tree | **executable** | `ta007-workspace.test.ts` |
| 14 | Tracked deletion independently changes tree | **executable** | `ta007-workspace.test.ts` |
| 15 | New unignored file independently changes tree | **executable** | `ta007-workspace.test.ts` |
| 16 | Ignored untracked file does not enter tree; index unchanged | **executable** | `ta007-workspace.test.ts` |
| 17 | Measurement artifact verifies against binding | **executable** | `ta007-workspace.test.ts` |
| 18–19 | Foreign scope rejected | **executable** | `ta007-workspace.test.ts` |
| 20 | Foreign logical attempt cannot reuse measurement | **executable** | `ta007-workspace.test.ts` |
| R5 | prepareWorkspace crash after worktree before registry | **executable** | `ta007-workspace.test.ts` |
| R6 | Corrupt workspace registry is not interpreted as missing | **executable** | `ta007-workspace.test.ts` |
| R7–R8 | Foreign cleanup ref rejects; does not poison correct cleanup | **executable** | `ta007-workspace.test.ts` |
| R9 | Cleanup retry after worktree removed, registry present | **executable** | `ta007-workspace.test.ts` |
| R10 | Cleanup retry after registry cleared, idempotency missing | **executable** | `ta007-workspace.test.ts` |
| R12–R13 | Commit SHA rejected as TreeRevision; real tree SHA accepted | **executable** | `ta007-workspace.test.ts` |
| R25 | Cross-scope workspace symlink rejected on cleanup | **executable** | `ta007-workspace.test.ts` |
| R26 | Orphan cross-scope symlink rejected on prepareWorkspace | **executable** | `ta007-workspace.test.ts` |
| R26b | Cleanup succeeds for valid own dirty non-symlink worktree | **executable** | `ta007-workspace.test.ts` |
| R32 | Cleanup rejects registry pointing at foreign worktree path | **executable** | `ta007-workspace.test.ts` |
| R33 | Registry/tombstone unknown fields fail closed | **executable** | `ta007-workspace.test.ts` |
| 21–22 | Snapshot from measured tree; later edits ignored (byte-identical) | **executable** | `ta007-snapshot-authorization.test.ts` |
| 23 | Global SnapshotObject reuse for same content | **executable** | `ta007-snapshot-authorization.test.ts` |
| 24 | Snapshot Activity retry → same ReviewSnapshotRef | **executable** | `ta007-snapshot-authorization.test.ts` |
| 25 | New logical review attempt → new auth handle | **executable** | `ta007-snapshot-authorization.test.ts` |
| 26–27 / R19–R20 | Scope A/B identical measured trees reuse object; distinct ReviewSnapshotRef | **executable** | `ta007-snapshot-authorization.test.ts` |
| 28–29 | Snapshot byte mutation → `artifact_digest_mismatch`; nominal digest | **executable** | `ta007-snapshot-authorization.test.ts` |
| R14 | SnapshotObject objectId/contentDigest mismatch rejected | **executable** | `ta007-snapshot-authorization.test.ts` |
| 30–32 / R21 | Authorization canonicalization / every field sensitivity / no self-ref / exact field set | **executable** | `ta007-snapshot-authorization.test.ts` |
| 33–35 | Persisted auth rehash; digest/payload tamper → digest mismatch | **executable** | `ta007-snapshot-authorization.test.ts` |
| 36 | Cross-scope ReviewSnapshotRef → `orchestration_invariant_failed` | **executable** | `ta007-snapshot-authorization.test.ts` |
| 37–39 / R22 | SourceBindingDigest deterministic / complete field sensitivity | **executable** | `ta007-source-binding-keys.test.ts` |
| 40 | validate-impl key uses SourceBindingDigest (no artifact read) | **executable** | `ta007-source-binding-keys.test.ts` |
| 41–42 | EvidenceSetDigest changes reviewer identity | **executable** | `ta007-source-binding-keys.test.ts` |
| 43–44 | Temporal Activity context scope accept / forge reject | **executable** | `ta007-temporal-activity.test.ts` |
| R11 | Malformed each Activity input rejected before side effects | **executable** | `ta007-temporal-activity.test.ts` |
| 45 | Workspace Worker on `agent-workspace` | **executable** | `ta007-temporal-activity.test.ts` |
| 46 | Orchestration Worker Workflow-only | **executable** | `ta007-temporal-activity.test.ts` |
| 47 | Other role workers remain fail-fast | **executable** | `ta007-temporal-activity.test.ts` |

## Deferred (not TA007)

| Item | Owner |
|------|-------|
| Codex / executor Activity | TA008 (implemented; see `TA008-coverage.md`) |
| Deterministic validation Worker | TA009 (see `TA009-coverage.md`) |
| Reviewer / model + pre-model wrapper | TA010 |
| Correction loop | TA011 |
| CommitTaskWorkflow | TA012 |
| Ansible / TLS / mTLS / retention | TA013 |
| `authorizeRerun` Client path | **TA014** — see `TA014-coverage.md` |
| Full Workflow cleanup wiring (FR-ORCH-022) | pipeline phase |
| ReadyForCommit pipeline | later |

## Storage replay (core-level)

Persist → fresh store instantiation → exact reuse/verify is covered by tests
7–10, 24, 33, and R23 (idempotency + authorization + snapshot retry + cached-output decode).
Event History fixtures are **not** regenerated for TA007; production `RunTaskWorkflow`
remains the TA004 stub.
