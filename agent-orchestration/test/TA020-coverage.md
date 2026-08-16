# TA020 — Real Product Campaign Runtime Readiness — Coverage Matrix

TA014–TA020 are **accepted**. TA020 closed real-runtime gaps discovered by the
first Learning Words DevelopmentRun campaign and defines the normal local
operating model.

## First real campaign incident (acceptance evidence)

| Field | Value |
|-------|-------|
| DevelopmentRun workflowId | `lewo:development:v1:lewo:54ca3f9d186a10c09be5a9032a6f8491fe448336a9f15360be7175c379f6f69a` |
| Selected task | `t097` |
| RunTask workflowId | `lewo:v1:lewo:t097` |
| First failed Activity | `loadTaskContext` (`agent-workspace`) |
| Failure | `orchestration_invariant_failed` / `task context provider unavailable` |
| Executor attempts | `0` |
| CommitTask | none |
| TrustedTaskCompletion(t097) | none |
| Git mutation | no (`HEAD` unchanged; clean status) |

Root causes closed by TA020:

1. Production workspace Worker had no `TaskContextProvider` → fail-closed `UnavailableTaskContextProvider`.
2. Reviewer Codex capability probe placed the positive readable view under OS `/tmp` while the sealed profile denies `:tmpdir` / `:slash_tmp`.
3. Failed RunTask occupied legacy `lewo:v1:lewo:t097` under `REJECT_DUPLICATE`, blocking a corrected campaign at a new revision.
4. Manual multi-tab Worker startup is not an acceptable normal local operating model → single `development:runtime` supervisor.
5. Preflight must use adopt plan+baseline eligibility (not `completed=[]`) so the task-context probe exercises frozen T097 authority.

## A — GitBound task context

| Rule | Enforcement |
|------|-------------|
| Production wires `GitBoundTaskContextProvider` | `run-activity-role.ts` workspace Worker |
| Default remains fail-closed Unavailable | `WorkspaceService` when no provider injected |
| `reportTaskId` from proven `canonical.sourceTaskId` | never `taskKey` uppercasing |
| Authority = compact `TrustedTaskExecutionAuthority` | LoadTaskContextInput + re-proof against Git |
| `taskNamedCommands` | `task-named-commands/lewo-sparse-v1` (TA027; empty for ordinary tasks; sparse exact gates for t100; backend Rust family gates selected by path) |

## B — Reviewer Codex probe

| Rule | Enforcement |
|------|-------------|
| Probe view under `providerStateRoot/reviewer-runtime/...` | not OS `/tmp` |
| Provider state root rejected under `/tmp`/`/var/tmp` | fail-closed before probe |
| Real Codex semantic probe | `assertCodexExactReadableRootPolicy` + TA020 unit (skips if Codex absent) |
| Fake Codex unit coverage retained | does not alone authorize real PASS |

## C — Campaign-scoped RunTask child ID

| Rule | Enforcement |
|------|-------------|
| Standalone ID unchanged | `lewo:v1:<repo>:<task>` + `REJECT_DUPLICATE` |
| Campaign child ID | `lewo:development-task:v1:<repo>:<planDigestHex>:<task>` |
| Replay patch | `ta020-campaign-run-task-id-v1` |
| Same-campaign retry | same campaign ID + TA019 resume classification |
| Exact campaign ID collision | still `child_start_failed` |
| Legacy occupied ID | does **not** block a new campaign |

## D — Baseline-aware adopt preflight

| Rule | Enforcement |
|------|-------------|
| Same bind as `development:adopt` | `bindAdoptedCampaignAuthority` |
| Eligibility | `projectBaselineForEligibility` + `selectEligibleTask` (never `completed=[]`) |
| CLI flags | plan/baseline identity only; bans task-key/completed/digests/correlation |
| Core role config | orchestration (Temporal only) + workspace/executor/validation/report-validator/reviewer/commit |
| Publisher | `not_required` unless separate publication preflight |
| Model inference | `not_invoked` |
| Worker liveness | `not_claimed` (config ≠ pollers) |

## E — Local runtime supervisor

| Rule | Enforcement |
|------|-------------|
| Normal start | `development:runtime` |
| Status / down | `development:runtime:status` / `development:runtime:down` |
| Core roles | explicit `DEVELOPMENT_CAMPAIGN_RUNTIME_ROLES` manifest |
| Publisher | optional `--with-publisher` |
| Readiness | structured `LEWO_WORKER_READY role=… taskQueue=…` |
| Fail-stop | mandatory child exit → stop siblings → non-zero |
| Ctrl+C | stops Workers; Temporal left running by default |
| `runtime:down` | stops Workers + Temporal stack; volume preserved |
| Process ownership | PID + `/proc/<pid>/stat` starttime ticks (schema `development-runtime-supervisor/2`) |
| PID reuse / stale state | never authorizes signals; status reports `identityStatus` |
| State read boundary | `absent` ≠ `unreadable` (malformed / unsupported schema / I/O) |
| Unreadable ownership state | fail closed: no overwrite, no PID signal, `runtime:down` does not stop Temporal |
| No `shell:true` | argv arrays only |

## Product invariants

| Check | Expected |
|-------|----------|
| Plan tasks | 332 |
| Baseline | 96 (T001–T096) |
| Next | `t097` / reportTaskId `T097` |
| T097 definition | unchanged |
| No product task executed in TA020 | yes |

## Commands

```bash
# Terminal 1 — normal local runtime
npm --prefix agent-orchestration run development:runtime

# Terminal 2 — adopt preflight (no campaign start)
npm --prefix agent-orchestration run development:preflight -- \
  --repository-key lewo \
  --plan-source-revision <FULL_SHA> \
  --source-plan-locator specs/001-language-profile-onboarding/tasks.generated.md \
  --baseline-source-locator specs/001-language-profile-onboarding/development-baseline.json
```

Expected preflight fields for the current product:

- `planTaskCount = 332`
- `baselineCompletedCount = 96`
- `nextEligibleTask.taskKey = t097`
- `nextEligibleTask.reportTaskId = T097`
- `reviewer.capabilityProbe = passed`
- `modelInference = not_invoked`
