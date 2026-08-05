# TA010 coverage matrix

| Requirement | Status | Evidence |
|-------------|--------|----------|
| Lowercase orchestration `taskKey` + uppercase `.agent reportTaskId` coexist | **executable** | `ta010-acceptance.test.ts` |
| `assertValidTaskKey` rejects `T010`; `AgentReportTaskId` rejects `demo-task` | **executable** | `ta010-acceptance.test.ts` + `ta010-boundary.test.ts` |
| Exact evidence equality allows model progress | **executable** | `ta010-acceptance.test.ts` (invocationCount=1) |
| Reordered/different-but-valid evidence set → invariant before model | **executable** | `ta010-acceptance.test.ts` + `ta010-boundary.test.ts` |
| Stale evidence digest → `artifact_digest_mismatch` | **executable** | `ta010-acceptance.test.ts` |
| Mutated evidence bytes → `artifact_digest_mismatch` before view/model | **executable** | `ta010-acceptance.test.ts` + `ta010-boundary.test.ts` |
| Duplicate/bare evidence rejected | **executable** | `ta010-acceptance.test.ts` |
| Exact `RunReviewerInput` decoder rejects unknown/`cwd`/`env`/non-v4 UUID | **executable** | `ta010-boundary.test.ts` |
| Cross-scope snapshot authorization rejected before model | **executable** | `ta010-acceptance.test.ts` |
| Stale attempt + altered auth payload → `artifact_digest_mismatch` | **executable** | `ta010-acceptance.test.ts` |
| Altered snapshot bytes → `artifact_digest_mismatch` | **executable** | `ta010-acceptance.test.ts` |
| Genuine observed snapshot tree mismatch → `review_revision_mismatch` | **executable** | `ta010-acceptance.test.ts` + `ta010-boundary.test.ts` |
| Git-faithful observation: 100644 / 100755 / 120000 / nested | **executable** | `ta010-boundary.test.ts` |
| Relative/absolute/deep symlink escapes + root-loop symlink rejected | **executable** | `ta010-boundary.test.ts` |
| Seal does not chmod through symlinks; `tool.sh` stays 100755; link untouched | **executable** | `ta010-boundary.test.ts` |
| Fresh sealed reviewer view delivers exact verified evidence bytes | **executable** | `ta010-boundary.test.ts` |
| Stale/pre-created materialization never exposed to reviewer | **executable** | `ta010-boundary.test.ts` |
| Post-spawn claim retention; no second spawn | **executable** | `ta010-boundary.test.ts` (controllable + ProcessReviewerModel) |
| Real ChildProcess `spawn` event semantics; ENOENT pre-spawn clears claim | **executable** | `ta010-boundary.test.ts` (`runAgentProcess` + ProcessReviewerModel) |
| Real non-zero exit retains claim; retry cannot spawn again | **executable** | `ta010-boundary.test.ts` |
| Collision-free host output identity per reviewerActivityKey | **executable** | `ta010-boundary.test.ts` |
| Codex exact readable-root policy (view ok; ArtifactStore/workspace denied) | **executable** | `ta010-boundary.test.ts` (fake `codex sandbox` + bwrap `--unshare-net`) |
| Sealed `lewo-reviewer` network disabled + `web_search = "disabled"` | **executable** | `ta010-acceptance.test.ts` + `ta010-boundary.test.ts` |
| Cursor backend production-disabled (Ask+`--print` not sufficient) | **executable** | `ta010-acceptance.test.ts` + `ta010-boundary.test.ts` |
| Wrong task/correlation → `orchestration_invariant_failed` | **executable** | `ta010-acceptance.test.ts` |
| Combined failures obey digest > revision > invariant | **executable** | `ta010-acceptance.test.ts` |
| Atomic publish returns `ArtifactBinding`; model cannot override provenance | **executable** | `ta010-acceptance.test.ts` |
| Same key/input → model once; exact same binding | **executable** | `ta010-acceptance.test.ts` + `ta010-boundary.test.ts` |
| Cache reuse revalidates current evidence/snapshot/provenance | **executable** | `ta010-boundary.test.ts` |
| report-validator Worker: only validator Activities; no Workflow | **executable** | `ta010-acceptance.test.ts` |
| report-validator does not create missing `LEWO_STORAGE_ROOT` | **executable** | `ta010-boundary.test.ts` |
| reviewer Worker: only `runReviewer`; no Workflow | **executable** | `ta010-acceptance.test.ts` |

## Deferred (not TA010)

| Item | Owner |
|------|-------|
| Correction / rework loops, ReadyForCommit | TA011+ |
| Full `RunTaskWorkflow` orchestration | TA011+ |
| OS/cgroup/container containment | TA013 |
