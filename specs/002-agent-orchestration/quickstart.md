# Quickstart: Agent Orchestration

**Feature**: `002-agent-orchestration`
**Status**: operational guide for the implemented TA004–TA030 runtime

For architecture and task history, see the adjacent design documents. For the
current implementation and operator commands, see
[`agent-orchestration/README.md`](../../agent-orchestration/README.md).

## Current state

Available now:

- Architecture package under `specs/002-agent-orchestration/`.
- `.agent/` policy package `1.0.0` and `python3 scripts/verify-agent-policies.py`
  (package/examples verification only).
- `agent-orchestration/` TypeScript package with TA004–TA030 capabilities.
- Runtime `validateImplementationReport` / `validateReviewResult` core (TA006)
- Filesystem ArtifactStore + execution-scoped LocalIdempotencyStore (TA007)
- Global content-addressed SnapshotObject store + run-local ReviewSnapshot
  authorization records (TA007)
- Real `worker:workspace` on `agent-workspace` with:
  `prepareWorkspace`, `measureWorkspaceRevision`, `prepareReviewSnapshot`,
  `cleanupWorkspace`
- Real `worker:executor` on `agent-executor` with `runExecutor` (TA008):
  closed backends `codex` | `cursor`, one child process per physical attempt,
  provider-neutral `ExecutionStageResult` (no `TreeRevision`)
- Opaque `WorkspaceRef` / `ArtifactRef`; payload-only `AuthorizationDigest`;
  canonical `SourceBindingDigest` + activity key builders
- Local CLI: `npm --prefix agent-orchestration run report:validate -- …`
- Pinned Temporal TypeScript SDK (`@temporalio/*` exact `1.21.1`, including
  `@temporalio/testing`); `ajv@8.20.0` for Draft 2020-12 `.agent` schemas
- `npm ci --prefix agent-orchestration`
- Distinguishable suites:
  - `npm --prefix agent-orchestration run test:unit`
  - `npm --prefix agent-orchestration run test:integration`
  - `npm --prefix agent-orchestration run test:replay`
  - `npm --prefix agent-orchestration test` (all three)
  - `npm --prefix agent-orchestration run check` (pins + typecheck + all suites + build)
- Local Temporal Server + UI via `agent-orchestration/compose.yaml`.
- Lifecycle: `temporal:up` / `temporal:down` / `temporal:reset` / `temporal:status` /
  `temporal:verify`.
- Workflow-only Worker: `worker:orchestration` hosting `RunTaskWorkflow`,
  `CommitTaskWorkflow`, and `DevelopmentRunWorkflow`.
- Operator CLI: `workflow:start` / `workflow:query` / `workflow:cancel` /
  `workflow:commit` / `workflow:rerun`, plus `development:*` campaign commands.
- Replay fixtures: `agent-orchestration/test/fixtures/replay/` (gate Workflow
  definition changes; regeneration is explicit only).
- Coverage matrices: `agent-orchestration/test/TA*-coverage.md` (through TA030).
- Explicit commit (TA012): `worker:commit` on `agent-commit`; `workflow:commit` CLI.
  `RunTaskWorkflow` stops at `ReadyForCommitResult`; commit is a separate explicit
  `CommitTaskWorkflow` (exact accepted TreeRevision; no auto-commit on RunTask).
- Authorized rerun (TA014): `workflow:rerun` / `authorizeRerun`; ordinary start
  must not substitute.
- Development campaign (TA015 onward): trusted plan scheduling, task advancement,
  explicit commit, phase windows, and continuation scope after interrupted work.

Outside automatic local task acceptance:

- `git push` / PR creation uses the separate optional TA018 publication path;
  it is not part of local task acceptance.

TA013 containment / Ansible / lifecycle is **accepted as implementation**
(optional secondary VPS profile). Live VPS apply has not been performed.
Primary operating model is local-first.

## Static + Temporal test validation

From the repository root (Node `>=26.5.0 <27` / npm `>=11.17.0 <12`; see
`agent-orchestration/.nvmrc`):

```bash
npm ci --prefix agent-orchestration
npm --prefix agent-orchestration run check
```

`check` runs SDK pin verification, typechecks, unit/integration/replay suites,
and build. Integration/replay use the Temporal TypeScript test server and do
**not** require the Compose stack.

Compose Temporal Server is **not** required for `check`.

## Local topology

```text
Temporal Service (samples-server based Compose; SQLite file persistence)
Temporal UI (127.0.0.1:8233 only)
TypeScript Workers:
  agent-orchestration          (Workflow only; Temporal only; no artifact FS)
  agent-workspace              (runnable TA007; prepare/measure/snapshot/cleanup)
  agent-executor               (runnable TA008; runExecutor; codex|cursor)
  agent-validation             (runnable TA009; runValidation + assembleImplementationReport)
  agent-report-validator       (runnable TA010; validateImplementationReport + validateReviewResult)
  agent-reviewer               (runReviewer; backend-aware Codex/Cursor support;
                                OS containment TA013)
  agent-commit                 (commitAcceptedRevision; local commit)
Filesystem artifact store scoped by ExecutionScopeKey   (TA007)
+ global content-addressed SnapshotObject store         (TA007)
+ run-local ReviewSnapshotRef auth records              (TA007)
+ executor atomic spawn claim under runs/<scope>/       (TA008)
```

Workspace / Executor Worker env (fail-closed):

```bash
export LEWO_STORAGE_ROOT=/abs/path/to/storage
export LEWO_REPOSITORY_KEY=demo-repo
export LEWO_REPOSITORY_ROOT=/abs/path/to/git/repo
npm --prefix agent-orchestration run worker:workspace

export LEWO_EXECUTOR_BACKEND=codex   # or cursor
# optional: LEWO_EXECUTOR_CODEX_MODEL / LEWO_EXECUTOR_CURSOR_MODEL
# optional: LEWO_EXECUTOR_TIMEOUT_MS / LEWO_EXECUTOR_MAX_STDOUT_BYTES
npm --prefix agent-orchestration run worker:executor
```

Commit Worker env (TA012; fail-closed; same storage/repo roots plus):

```bash
export LEWO_COMMIT_TARGET_REF=refs/heads/main
export LEWO_COMMIT_AUTHOR_NAME="Lewo Agent"
export LEWO_COMMIT_AUTHOR_EMAIL="agent@example.invalid"
# optional: LEWO_COMMIT_COMMITTER_NAME / LEWO_COMMIT_COMMITTER_EMAIL
npm --prefix agent-orchestration run worker:commit
```

Authority for committed Compose: official
[`temporalio/samples-server`](https://github.com/temporalio/samples-server) `compose/`
development pattern (`docker-compose-dev.yml`). Do **not** copy commands from the
archived `temporalio/docker-compose` repository.

`temporal server start-dev` is an allowed individual convenience, not the
repository-canonical topology and not a production template.

## Local flow

For a normal development campaign, start the managed runtime and use the
`development:preflight`, `development:start`, `development:query`,
`development:pause`, and `development:resume` commands from the
[operator guide](../../agent-orchestration/README.md). The managed runtime
starts the required Workers and ensures the namespace exists:

```bash
npm --prefix agent-orchestration run development:runtime
```

The steps below show the lower-level, manual `RunTaskWorkflow` route. They are
useful for diagnostics but do not automatically schedule or commit campaign
tasks.

### 1. Start Temporal

```bash
npm --prefix agent-orchestration run temporal:up
npm --prefix agent-orchestration run temporal:verify
```

Endpoints:

- Frontend: `localhost:7233` (`127.0.0.1:7233` only)
- UI: `http://localhost:8233` (`127.0.0.1:8233` only)

### 1b. Create local namespace for manual Workers (required once)

Workers/CLI default to `lewo-agent-dev`. Create it explicitly when using the
manual route (the managed runtime does this for you). Do not fall back to
`default`; namespace participates in `ExecutionScopeKey`:

```bash
docker exec lewo-agent-orchestration-temporal-1 \
  temporal operator namespace create --namespace lewo-agent-dev --address 127.0.0.1:7233
```

Status / shutdown:

```bash
npm --prefix agent-orchestration run temporal:status
npm --prefix agent-orchestration run temporal:down
```

### 2. Start orchestration Worker

```bash
npm --prefix agent-orchestration run build
npm --prefix agent-orchestration run worker:orchestration
```

Role Workers:

```bash
npm --prefix agent-orchestration run worker:workspace   # TA007 real
npm --prefix agent-orchestration run worker:executor    # TA008 real
npm --prefix agent-orchestration run worker:validation  # TA009 real
npm --prefix agent-orchestration run worker:report-validator  # TA010 real
npm --prefix agent-orchestration run worker:reviewer          # TA010 real
npm --prefix agent-orchestration run worker:commit            # TA012 Activity-only
```

### 3. Start RunTaskWorkflow

```bash
npm --prefix agent-orchestration run workflow:start -- \
  --repository-key <canonical-key> --task-key <canonical-key> \
  --base-revision <sha> \
  --request-correlation-id <uuid-v4> \
  --orchestration-policy-version 1.4.0 \
  --policy-version 1.0.0
```

Trusted Client computes `workflowId = lewo:v1:<repositoryKey>:<taskKey>`.
Trusted start boundary / Workflow derives nominal `ExecutionScopeKey` from namespace +
workflowId + requestCorrelationId (not a caller-controlled input field).
Numeric budgets are **not** CLI flags; they come from `OrchestrationPolicyV1`.

`RunTaskWorkflow` pipeline (TA011) stops at ReadyForCommit — no auto-commit:

```text
RunTaskWorkflow
→ loadTaskContext → workspace → executor / correction → validation
→ implementation validate → review snapshot → reviewer → review validate
→ ReadyForCommitResult | ExternalBlockedResult | CorrectionLimitBlockedResult
  | FailedResult | CancelledResult
```

Explicit commit is a separate Workflow (TA012):

```text
workflow:commit --source-workflow-id … --source-first-execution-run-id …
→ CommitTaskWorkflow (agent-orchestration)
→ commitAcceptedRevision (agent-commit)
→ CommittedResult | CommitFailedResult
  (exact accepted TreeRevision; local commit only; no push)
```

```bash
npm --prefix agent-orchestration run workflow:commit -- \
  --source-workflow-id lewo:v1:<repositoryKey>:<taskKey> \
  --source-first-execution-run-id <source-first-execution-run-id>
```

Workflow obtains digests from Activity result `ArtifactBinding`s and never reads artifacts.
`getArtifactRefs` Query results are observational only and must not drive transitions.

### 4. Inspect UI

Confirm the execution is visible for Workflow ID
`lewo:v1:<repositoryKey>:<taskKey>`.

### 5. Query result

```bash
npm --prefix agent-orchestration run workflow:query -- <workflow-id> getRunStatus
npm --prefix agent-orchestration run workflow:query -- <workflow-id> getCurrentStage
npm --prefix agent-orchestration run workflow:query -- <workflow-id> getArtifactRefs
npm --prefix agent-orchestration run workflow:query -- <workflow-id> getAttemptSummary
```

Open-run Signal/Update on `RunTaskWorkflow`: `requestCancellation` only.
`CommitTaskWorkflow` exposes no `requestCancellation` (short irreversible commit).

CommitTaskWorkflow execution freezes semantic commit authority through
LocalIdempotencyStore canonical authority binding. Worker configuration drift
during the same commit execution cannot silently change target ref or commit
identity.

### 6. Cancel execution

```bash
npm --prefix agent-orchestration run workflow:cancel -- <workflow-id>
```

Returns a typed cancellation result when cancellation completes.

### 7. Authorized rerun after terminal

```bash
npm --prefix agent-orchestration run workflow:rerun -- \
  --repository-key <key> --task-key <key> \
  --orchestration-policy-version 1.4.0 \
  --policy-version 1.0.0
```

Trusted code generates a fresh UUIDv4 correlation ID and binds the base revision
to the configured commit target ref. The caller must not provide
`--request-correlation-id`, `--base-revision`, or `--target-ref`. New correlation
⇒ new ExecutionScopeKey ⇒ no reuse of prior run-local idempotency records.
Same local key with a different `canonicalInputDigest` fails closed.

### 8. Run tests

```bash
npm --prefix agent-orchestration run test:unit
npm --prefix agent-orchestration run test:integration
npm --prefix agent-orchestration run test:replay
npm --prefix agent-orchestration test
npm --prefix agent-orchestration run typecheck:types
```

Replay fixtures gate Workflow definition changes:

- location: `agent-orchestration/test/fixtures/replay/`
- normal `test:replay` only loads fixtures (never regenerates)
- explicit regeneration:

```bash
npm --prefix agent-orchestration run replay:fixtures:generate -- --force
```

### 9. Reset local Temporal state

```bash
# Destructive: removes Temporal containers AND the Temporal SQLite volume, then
# starts a fresh healthy instance. Does not touch product PostgreSQL volumes.
npm --prefix agent-orchestration run temporal:reset
```

Artifact-store / snapshot cleanup remains separate from Temporal reset: delete
`LEWO_STORAGE_ROOT` explicitly when you intend to wipe local TA007 storage.
Global SnapshotObjects are not removed by ordinary workspace cleanup.

## Validation available today

From repository root:

```bash
# TA005 TypeScript package gates (integration/replay use Temporal test server)
npm ci --prefix agent-orchestration
npm --prefix agent-orchestration run check

# TA003 local Temporal runtime gate
npm --prefix agent-orchestration run temporal:config
npm --prefix agent-orchestration run temporal:up
npm --prefix agent-orchestration run temporal:verify

# Existing .agent policy package gates
python3 scripts/verify-agent-policies.py
git status --short
git diff --check
```

`check` does **not** start the Compose Temporal stack.
`temporal:verify` proves local Frontend health and UI reachability only.
Manual Worker/CLI smoke is optional after namespace creation.

## Safety reminders

- Never expose Temporal UI/Frontend to the public Internet.
- Never invent a validation-result binding for executor-blocked paths.
- Never use bare Workflow ID as the local idempotency namespace.
- Never treat SnapshotObject reuse as ReviewSnapshotRef authorization reuse.
- Never accept TreeRevision from `agent-executor`.
- Never fully disable Worker network; Temporal endpoint must remain reachable.
- Never accept caller-supplied numeric correction/render budgets.
- Never treat agent-policy version mismatch as `ReviewVerdict.blocked`.
- Never claim single-VPS topology as HA.
- Never register fake/no-op Activities to pretend future queues are implemented.
- Never silently overwrite committed replay histories during normal test runs.
