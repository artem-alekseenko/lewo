# TA026 — Development Runtime Identity & Freshness Gate

**Status:** accepted.

TA014–TA025 remain **accepted**. TA026 is a control-plane correction discovered
after the T099 autonomous product commit: `development:preflight` returned
`ok: true` with `workerLiveness = "not_claimed"` while a **stale** live
`development:runtime` (built before TA025) consumed the campaign. The T099
product commit itself succeeded; checkout settlement used pre-TA025 behavior.

## Live incident (forensics)

| Item | Value |
| --- | --- |
| Campaign (T099) | `lewo:development:v1:lewo:380df16390bbbd96fed9fecdf4079a3bb1fa7a05629c784b19046efdb3564988` |
| Historical stage (immediately after T099) | `PAUSED` / `after_commit_before_next` |
| T099 product commit | `6d5417241ebc57906c9cf8821528bc329c5764ab` |
| Parent | `9233a9a5126b50e4d3b500cba435103832121b0c` |
| Stale runtime originally built at | `376b63a1d5c00bfbf4c4b12ba10349b906266a27` |
| Preflight | `ok: true`, `nextEligibleTask: t099`, `workerLiveness: not_claimed` |
| Defect | Files/config on disk were current; polling Workers were not |
| Product disposition | T099 commit retained; checkout repaired with proven `read-tree -u -m` |
| Current campaign disposition | **retired/terminated** after forensic export (not resumable) |

### Pre-TA026 campaign retirement (operator disposition)

After forensic export, the operator intentionally terminated both remaining
pre-TA026 DevelopmentRun executions with reason
`retire_pre_ta026_campaign_after_forensic_export`. Histories remain retained.
These campaigns must **not** be resumed or reused; future product work must
use a **new TA026-protected** campaign.

| workflowId | runId | Prior application state |
| --- | --- | --- |
| `lewo:development:v1:lewo:318e5297416a1c20361ed48b267e9ef220e418cf05999482d3522defcf4ab506` | `7e15a93a-1ec0-492b-a420-cdd2996957ab` | PAUSED / `after_commit_before_next`; completedCount=2; baseline=96; autonomous=2 |
| `lewo:development:v1:lewo:380df16390bbbd96fed9fecdf4079a3bb1fa7a05629c784b19046efdb3564988` | `01a00993-0155-7167-8342-87f74588df79` | PAUSED / `after_commit_before_next`; completedCount=1; baseline=98; autonomous=1; executionBaseRevision=`6d54172…` |

Before termination both had zero pending Activities / Child Workflows / Nexus
operations. Temporal Server remains available; no Running executions after
retirement. The stale `development:runtime` was shut down (`freshness =
not_running`; supervisor state absent; Temporal left running).

Do **not**: resume/reuse the retired campaigns; mark T099 product-complete in
plan sources; start T100 from those histories; push. Operator must restart
`development:runtime` before any new TA026-protected adopt.

## Root cause

Preflight validated static role configuration and Temporal reachability, then
explicitly refused to claim Worker liveness (`workerLiveness = "not_claimed"`).
A successful preflight therefore did not prove that the polling live Workers
were built from the current control-plane implementation. The long-lived
supervisor kept pre-TA025 Node Workers alive across later control-plane commits.

## Protocol

1. **Deterministic runtime identity** (`development-runtime-identity/1`)
   Canonical wire: `development-runtime-identity/1:sha256:<64 lowercase hex>`
   (Workflow-safe contract in `contracts/development-runtime-identity.ts`).
2. **Build snapshot fence** — `development:runtime` computes identity before
   production build, rebuilds, recomputes, requires exact match, then injects
   the post-build identity into Workers. Identity change during build refuses
   to spawn Workers / READY.
3. **Live binding** — supervisor state `development-runtime-supervisor/3` with
   PID+starttime fences; READY only when required children ready; revoke on
   required child loss / shutdown.
4. **Shared freshness gate** — `proveLiveDevelopmentRuntimeFreshness` for
   preflight; start/adopt keep an early fast-fail then **re-prove late**
   immediately before `workflow.start` (late identity is frozen).
5. **Typed fail-closed codes** — `not_running` | `stale` | `incomplete` |
   `configuration_mismatch` | `unreadable` | `identity_unverifiable`.
6. **TOCTOU** — frozen identity in DevelopmentRun input/memo/checkpoint v3;
   Activity assert under `ta026-runtime-identity-v1`.

## Identity boundary

**Bound (change identity) — final preimage:**

- `agent-orchestration/package.json` (**complete raw file bytes** — not semantic
  JSON canonicalization)
- `agent-orchestration/package-lock.json`
- `agent-orchestration/tsconfig.json` (production `tsc -p tsconfig.json`)
- all regular files under `agent-orchestration/src/` (fail-closed walk)
- core campaign role/task-queue manifest
- Node `process.versions.node`
- `repositoryKey` + realpath(`repositoryRoot`) + realpath(packageRoot)

**Not bound:** backend/product HEAD, plans/baseline, tests/docs, test tsconfigs,
`dist/` alone.

**Liveness for positive `live_current`:**

- supervisor PID+starttime matched
- supervisor heartbeat fresh: `0 <= age <= DEFAULT_HEARTBEAT_FRESH_MS` (30s);
  future timestamps fail closed
- READY true + all required children matched+ready
- identity + repository bindings match

`runtimeInstanceId` is correlational / diagnostic only.

**Continue-As-New:** checkpoint `development-run-checkpoint/3` carries the exact
canonical frozen identity. Legacy v1/v2 omit the field (replay).

## Coverage matrix

| # | Case | Coverage |
| --- | --- | --- |
| 1 | matching identity → preflight / start / adopt PASS | `ta026-unit` |
| 2 | start/adopt all freshness codes → zero Workflow starts | `ta026-unit` |
| 3 | late TOCTOU: early A late B → reject; early A late A → start===1 | `ta026-unit` |
| 4 | dead / PID reuse / incomplete / config mismatch | `ta026-unit` |
| 5 | product / plan / baseline exclusion; src/tsconfig/package change | `ta026-unit` (temp fixture) |
| 6 | symlink / unexpected / missing authority fail closed | `ta026-unit` |
| 6b | readdir / lstat / read I/O failure → identity_source_unreadable | `ta026-unit` |
| 6c | identity_source_unreadable → development_runtime_identity_unverifiable | `ta026-unit` |
| 7 | build snapshot fence A→A allow; A→B / build fail / identity fail → zero Workers | `ta026-unit` |
| 8 | heartbeat edges incl. future timestamps | `ta026-unit` |
| 9 | wire contract canonical digest validation | `ta026-unit` |
| 10 | Continue-As-New pure multi-hop + legacy v1/v2 + malformed v3 | `ta026-unit` |
| 11 | Continue-As-New Temporal integration (A success; B rejects; zero 2nd RunTask) | `ta026-development-run.integration` |
| 12 | identity_authority_missing → identity_unverifiable | `ta026-unit` |
| 13 | typed FreshnessError `.code` (no message-regex authority) | `ta026-unit` |
| 14 | temp-fixture safety: no real-repo probe leftovers | `ta026-unit` |
| 15 | replay suites remain PASS | `npm run test:replay` |

## Operator notes

```bash
npm --prefix agent-orchestration run development:runtime
# prints runtimeIdentity=… and runtimeInstanceId=…

npm --prefix agent-orchestration run development:runtime:status
# freshness: running_current | running_stale | not_running | incomplete | …

npm --prefix agent-orchestration run development:preflight -- …
# ok:true ⇒ workerLiveness:"live_current" (never not_claimed on success)
```

Restart `development:runtime` before any new campaign adopt (runtime is
currently stopped / `not_running`). Do not resume or reuse the retired
pre-TA026 campaigns; adopt a new TA026-protected campaign for future product
work. T099 product acceptance and baseline advancement past T098 remain
separate operator steps.
