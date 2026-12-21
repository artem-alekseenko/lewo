# `@lewo/agent-orchestration`

Developer-platform Temporal orchestration package for the Learning Words agent
workflow. This is **not** a product backend module and must stay outside the Rust
product domain and feature `001-language-profile-onboarding`.

## Current status (local-first task execution and campaign control plane)

TA001–TA030 are accepted as repository implementation, including autonomous
DevelopmentRun campaigns and the optional publication path. **No live VPS apply
has been performed.** Live/operator
deployment-readiness evidence remains separate. **`RTO <= 4h` remains a target**
until a real Temporal+mTLS recovery drill PASSes.

**Primary operating model is local-first** (developer workstation → local CLI →
local Temporal → local Workers → local repository). Optional Ansible/VPS
production remains a supported secondary profile and is not deleted.

- Explicit `LEWO_RUNTIME_MODE=development|production` (development remains default)
- Production filesystem authority is per-capability `LEWO_CAP_*` roots (not
  `LEWO_STORAGE_ROOT`)
- Ansible validates the **complete** capability-root map globally before
  install/restart (`deploy/ansible/.../capability_map_validate.py`)
- Independent systemd Worker identities + BindPaths/ReadWritePaths matrix
- Custom Temporal Server wrapper (`agent-orchestration/temporal-server`) pins
  `go.temporal.io/server@v1.32.2` with ClaimMapper + Authorizer (stock
  `noopAuthorizer` forbidden)
- Production Compose: dedicated Temporal PostgreSQL, localhost frontend,
  explicit admin-tools schema (no auto-setup), UI disabled by default
- Provider child bubblewrap sandbox in production (executor/reviewer); Cursor
  reviewer also sandboxed in development
- TA013.3: restic `0.18.1` encrypted off-host backup (RPO≤24h; RTO≤4h is a
  target until Temporal+mTLS recovery drill PASSes), transactional
  `releases/<sha>` + replay gate before `current`, retention 30d/37d +
  SnapshotObject GC, loopback Prometheus + dead-man heartbeat
- Coverage: `test/TA013-coverage.md` — **TA013 implementation accepted**; live
  VPS apply / empirical RTO evidence remain separate

### Git filesystem authority (enforced in TA013.2 units)

Do not collapse these into “.git access”:

| Authority | Who |
| --- | --- |
| Common Git object DB mutation | `agent-commit` only (accepted tree import/commit); never validation/workspace measurement |
| Git worktree metadata mutation | `agent-workspace` only (`git worktree add --detach` / `remove`; `.git/worktrees/**`; `.git/config` when Git requires it for registration) |
| Mutable worktree files | workspace create; executor mutate; validation controlled write where gates require |
| Target-ref leaf + CAS | layered — see below |

**Layered commit Git authority** (do **not** claim “OS target-ref-only write”):

```text
OS authority:
  common object DB write
  configured target ref LEAF write required by Git lock/rename
  sticky-bit protection for pre-existing foreign sibling refs

Application authority (agent-commit is TCB):
  exact targetRef is bound into CommitExecutionAuthorityV1
  config drift is rejected
  performCommit uses only that trusted targetRef
  update-ref uses CAS
  post-CAS checkout sync (TA025): target-ref tip proof via show-ref
  --verify --hash, then worktree list porcelain + read-tree -u -m
```

`agent-commit` has no model subprocess, no model credentials, no Git push
credentials, and no mutable implementation workspace. Sticky bit protects
existing root-owned sibling directory entries but cannot prevent creation of a
new sibling (including `<ref>.lock`) inside a writable leaf — that POSIX-DAC
residual is covered by the trusted TA012 `targetRef` binding, not by filename-
level OS isolation. Deploy never invents an empty loose target ref; packed-only
targets are accepted as-is; missing targets fail closed.

`agent-workspace` / `agent-validation` may use private temporary index/object
storage for measurement. They must not need generic write to repository refs,
packed-refs, or the common object DB for measurement. See
`specs/002-agent-orchestration/research.md` (TA013.1 Git/worktree authority).

### Temporal authorization (TA013.2)

```text
mTLS authenticates transport/client certificate
+
ClaimMapper derives trusted identity/claims from certificate DN
+
Authorizer restricts API calls
```

Distinct mTLS certificates alone are **not** Temporal authorization.

Still available from TA013.1:

TA013.1 makes the orchestration runtime structurally capable of production OS
containment:

- Role-scoped ArtifactStore: one optional writable producer root + authorized
  read roots; opaque `ArtifactBinding { ref, digest }` unchanged; multi-root
  read preserves TA007 missing-vs-corrupt semantics (unsafe root state never
  falls through to another root)
- Trusted TreeRevision measurement uses a private temporary Git index + object
  DB with the common repository objects as read-only alternates (no measurement
  writes into `<repo>/.git/objects`)
- Shared Temporal mTLS connection factory for every Worker + operator client
  (private key exactly `0400`/`0600`; TLS secrets opened with `O_NOFOLLOW`)

Still available from TA012:

TA012 adds explicit `CommitTaskWorkflow` on top of TA004–TA011:

- Workflow-only orchestration hosts both `RunTaskWorkflow` and `CommitTaskWorkflow`
  (task queue `agent-orchestration`; no Activities)
- Activity-only commit Worker on `agent-commit` (`worker:commit`) with
  `commitAcceptedRevision` — local Git commit of the exact accepted TreeRevision
- Operator CLI `workflow:commit` loads the completed source `ReadyForCommitResult`
  by Workflow identity; caller MUST NOT override `acceptedRevision` / ref / message /
  author
- `RunTaskWorkflow` still stops at `ReadyForCommitResult` and does **not** auto-commit
- Pipeline: `RunTaskWorkflow` → `ReadyForCommit` → explicit `CommitTaskWorkflow` →
  exact accepted tree commit (no push)
- Commit Worker env (fail-closed): `LEWO_STORAGE_ROOT`, `LEWO_REPOSITORY_KEY`,
  `LEWO_REPOSITORY_ROOT`, `LEWO_COMMIT_TARGET_REF` (`refs/heads/…`),
  `LEWO_COMMIT_AUTHOR_NAME` / `LEWO_COMMIT_AUTHOR_EMAIL`
  (optional `LEWO_COMMIT_COMMITTER_*`, defaulting to author)
- CommitTaskWorkflow execution freezes semantic commit authority through
  LocalIdempotencyStore canonical authority binding. Worker configuration drift
  during the same commit execution cannot silently change target ref or commit
  identity.
- coverage: `test/TA012-coverage.md`

Still available from TA009:

TA009 makes `agent-validation` production-runnable on top of TA004–TA008:

- real `runValidation` + `assembleImplementationReport` on task queue
  `agent-validation` (Activity-only; no Workflow definitions; no model invocation)
- deterministic required-gate selection from trusted task-named catalog identities
  and edited-path family rules (`.agent/policies/testing.md`)
- `ValidationStageResult` bindings with trusted TreeRevision for `passed` /
  `blocked_external`; domain failures do not create implementation reports
- `ImplementationReportCandidateEnvelope` assembled by trusted code; raw `.agent`
  JSON is not authority for scope / TreeRevision / digests / source branch /
  policy equality
- execution-scoped idempotency keys
  `<scope>:validation:<attempt>` and `<scope>:assemble:<attempt>`
- coverage: `test/TA009-coverage.md`

Still available from TA008:

- provider-neutral `AgentExecutor` (`codex` | `cursor`) and `runExecutor`
- coverage: `test/TA008-coverage.md`

Still available from TA007:

- filesystem `ArtifactStore`, execution-scoped `LocalIdempotencyStore`
- real `agent-workspace` Activities
- trusted `TreeRevision` measurement / SnapshotObject / ReviewSnapshotRef
- coverage: `test/TA007-coverage.md`

Conceptual storage layout (development derivation under `LEWO_STORAGE_ROOT`):

```text
<LEWO_STORAGE_ROOT>/cap/
  artifacts/{workspace,executor,validation,reviewer}/
    runs/<ExecutionScopeKey>/artifacts/
  idempotency/{workspace,executor,validation,reviewer,commit}/
    runs/<ExecutionScopeKey>/idempotency/
  workspaces/runs/<ExecutionScopeKey>/workspaces/
  workspace-registry/runs/<ExecutionScopeKey>/workspace-registry/
  workspace-cleanup/runs/<ExecutionScopeKey>/workspace-cleanup/
  snapshot-authorizations/runs/<ExecutionScopeKey>/snapshot-authorizations/
  snapshot-objects/snapshots/objects/
  executor-attempts/ / reviewer-attempts/ / reviewer-protocol-diagnostics/ /
  reviewer-views/ / reviewer-provider-state/
```

Production supplies each capability via absolute `LEWO_CAP_*` paths that Ansible
creates (Workers must not create production capability roots). `LEWO_STORAGE_ROOT`
is development-only and MUST NOT silently become production authority.

`WorkspaceRef` / `ArtifactRef` are opaque tokens (not filesystem paths).
`RunTaskWorkflow` implements the TA011 deterministic correction/rework pipeline
through typed terminal `ReadyForCommitResult` / blocked / failed / cancelled
outcomes (Temporal patch `ta011-full-pipeline-v1`; pre-TA011 histories replay the
legacy cancellation stub).
Temporal reset does **not** delete ArtifactStore / snapshot storage.

Boundaries of the ordinary task/campaign path:

- automatic `git push` / PR creation — optional **TA018** remote publication is a
  separate explicit `development:publish` step after campaign completion; never
  required for local autonomous development
- Plan scheduling / next-task advancement belongs to the implemented
  `DevelopmentRunWorkflow` (`003-agent-development-control-plane`), not to an
  individual `RunTaskWorkflow` or `CommitTaskWorkflow`.

`authorizeRerun` / `workflow:rerun` — **TA014 accepted** (ordinary start must
not substitute; see `test/TA014-coverage.md`).

Production lifecycle code exists under `deploy/ansible/` + `src/lifecycle/`
(TA013.3 accepted as implementation). Live production VPS apply requires a
separate explicit operator action after review.

## Requirements

| Tool | Baseline |
|------|----------|
| Node.js | `>=26 <27` (exact version: root `.nvmrc`; update with `scripts/node-update.sh`) |
| npm | not constrained |
| TypeScript | `6.0.3` (local `devDependency`) |
| Docker Engine + Compose v2 | required for the local Temporal stack |
| Temporal CLI (`temporal`) | required to regenerate replay fixtures |

Supported Node/npm are enforced by the combination of:

- `package.json` `engines` — compatibility metadata for the supported ranges
- project-local `.npmrc` `engine-strict=true` — npm `install`/`ci` fail-fast when
  the current runtime/package manager does not satisfy `engines`
- npm `devEngines` runtime (`onFail: "error"`) — Node enforcement before
  npm `install`/`ci`/`run`

`engines` alone is not a hard gate. Node 26 is the intentionally selected
orchestration workspace runtime (not Node 24).

## Setup

From the repository root:

```bash
npm ci --prefix agent-orchestration
```

## Validation commands

```bash
# Full gate (SDK pins, typecheck, unit, integration, replay, build)
npm --prefix agent-orchestration run check

# Suites (distinguishable)
npm --prefix agent-orchestration run test:unit
npm --prefix agent-orchestration run test:integration
npm --prefix agent-orchestration run test:replay

# Aggregate alias used by quickstart
npm --prefix agent-orchestration test
```

`check` / `test:integration` / `test:replay` exercise the Temporal TypeScript
test server (`TestWorkflowEnvironment.createLocal`). They do **not** require the
Compose stack on `localhost:7233`.

Replay fixtures live in `test/fixtures/replay/` and gate Workflow-definition
changes via `Worker.runReplayHistory`. `test:replay` enumerates every committed
`*.history.json` (fail-closed; no omit-via-allowlist), validates Event History
safety (including Base64-decoded Temporal payloads), and never overwrites
fixtures. Regeneration is explicit only:

```bash
npm --prefix agent-orchestration run replay:fixtures:generate -- --force
```

## Local Temporal stack (TA003)

Canonical Compose file: `agent-orchestration/compose.yaml`
Compose project name: `lewo-agent-orchestration`

Upstream Compose pattern:
[`temporalio/samples-server`](https://github.com/temporalio/samples-server)
`compose/docker-compose-dev.yml` (dev-server + SQLite file persistence + bundled
UI + named volume). This repository does **not** vendor upstream `latest`.

| Component | Pin |
|-----------|-----|
| Image | `temporalio/temporal:1.10.1@sha256:b228dadf9cdb6c7c02a1394b89dd76f827aac9760e458fce42f0899a10141225` |
| Temporal CLI (in image) | `1.10.1` |
| Temporal Server | `1.32.2` |
| Temporal UI (bundled) | `2.56.4` |

### Endpoints (loopback only)

| Surface | URL / address |
|---------|----------------|
| Temporal Frontend (gRPC) | `localhost:7233` (`127.0.0.1:7233`) |
| Temporal UI | `http://localhost:8233` |

Both published ports bind **only** to `127.0.0.1` on the host. Do not expose them
to the public Internet. This topology is **not** suitable for production (see TA013).

### Persistence semantics

- SQLite state lives in the dedicated Docker named volume
  `lewo-agent-orchestration_temporal-persistence`.
- That volume is Temporal-only and must never reuse product PostgreSQL / product
  database volumes.
- `temporal:down` stops/removes containers and **preserves** Temporal state.
- `temporal:reset` stops containers, then deletes **only** the Compose-owned
  volume `lewo-agent-orchestration_temporal-persistence` (never
  `docker compose down -v`), then starts a fresh healthy instance (destructive).
- Same-name volumes without Compose ownership labels
  (`com.docker.compose.project=lewo-agent-orchestration`,
  `com.docker.compose.volume=temporal-persistence`) are rejected fail-closed by
  `temporal:up` / `temporal:reset` (not mounted, not deleted, not relabelled).

### Namespace precondition (required for Workers / CLI)

Defaults to namespace `lewo-agent-dev`. Create it once against the local
Frontend (do not silently fall back to `default` — namespace is part of
`ExecutionScopeKey`):

```bash
docker exec lewo-agent-orchestration-temporal-1 \
  temporal operator namespace create --namespace lewo-agent-dev --address 127.0.0.1:7233
```

If the namespace already exists, the command reports that fact; that is fine.

Environment overrides:

| Variable | Default | Notes |
|----------|---------|-------|
| `LEWO_RUNTIME_MODE` | `development` | `production` requires explicit Temporal address/namespace + mTLS; never inferred from non-loopback alone |
| `TEMPORAL_ADDRESS` | `127.0.0.1:7233` (dev) | production: required; development loopback unless `TEMPORAL_ALLOW_NON_LOOPBACK=1` (dev only — not production authority) |
| `TEMPORAL_NAMESPACE` | `lewo-agent-dev` (dev) | production: required; changes ExecutionScopeKey derivation |
| `TEMPORAL_TLS_CA_PATH` / `TEMPORAL_TLS_CERT_PATH` / `TEMPORAL_TLS_KEY_PATH` | — | required in production; reject symlink/empty/unsafe key mode |
| `TEMPORAL_TLS_SERVER_NAME` | — | optional SDK `serverNameOverride` |
| `LEWO_STORAGE_ROOT` | — | **development only** — derives `LEWO_CAP_*` under `<root>/cap/…`; rejected as sole production authority |
| `LEWO_CAP_*` | — | production capability roots (see README storage layout) |

### Lifecycle commands

From the repository root:

```bash
# Validate Compose config (image pin, loopback ports, volume, healthcheck, command)
npm --prefix agent-orchestration run temporal:config

# Start detached and wait until healthy (fails if readiness times out)
npm --prefix agent-orchestration run temporal:up

# Verify WorkflowService health + UI HTTP + loopback bindings
npm --prefix agent-orchestration run temporal:verify

# Show Compose service status
npm --prefix agent-orchestration run temporal:status

# Stop containers; preserve Temporal SQLite volume
npm --prefix agent-orchestration run temporal:down

# Destroy local Temporal state, then start a fresh healthy instance
npm --prefix agent-orchestration run temporal:reset
```

If host ports `7233` or `8233` are already occupied by a non-Compose process, the
lifecycle commands fail closed instead of silently changing the canonical ports.

Host convenience `temporal server start-dev` remains allowed for individuals, but
the committed Compose file is the repository-canonical local topology.

## Runnable Worker / workflow commands

Build first (`npm --prefix agent-orchestration run build` or `check`).

### Normal local runtime (TA020–TA024)

Ordinary local DevelopmentRun operation uses **one runtime terminal** plus
**one operator/client terminal**. Do not start eight Worker tabs by default.
Operator CLIs (`development:preflight|start|adopt|pause|resume|query|result|models`)
apply the same non-secret local defaults when `LEWO_RUNTIME_MODE` is absent or
`development`; explicit env always wins. Production mode stays fail-closed
(no synthesized repository/storage/backend defaults). No giant `LEWO_*`
export block is required for normal local mode.

TA022 (accepted): executor/correction instructions share one canonical
outcome-protocol description; `render_invalid` carries bounded protocol
diagnostics. Cursor executor also accepts its successful JSON CLI final text
when the required outcome file is absent, provided the inner outcome passes
the same strict decoder; the worktree file remains authoritative when present.

TA023 (accepted): reviewer instructions share one canonical review-result
protocol (accepted/changes_required/blocked examples); `review_result_invalid`
carries bounded protocol diagnostics persisted under dedicated
`reviewer-protocol-diagnostics` (not `reviewer-attempts`).

TA024 (accepted, after correction pass #1): implementation-report assembler
retains only known `RV-*` draft deviation `rule_id`s; cross-field diagnostic
categories are branch-typed (not message-parsed); `implementation_report_invalid`
carries bounded Activity `protocolDiagnostic` (no second raw-payload CAP).
Start a **new** product campaign from the post-TA024 HEAD — do not resume paused
`5d651568…`, `ea0563b4…`, or `aaecdefe…` campaigns. T097 from those campaigns
was never product-accepted.

TA025 (accepted): after autonomous
`commit-tree` + `update-ref` CAS, CommitTask proves `targetRef == NEW` via
`git show-ref --verify --hash`, then synchronizes any unique checked-out
target worktree with fail-closed `read-tree -u -m` (or returns typed sync /
target-ref failure). Zero matching worktrees alone never grants
`not_required` / `coherent: true` when the ref drifted or is absent.
Resume prove freezes CommitTask `targetRef` + plan `sourceRepositoryKey`
(Worker config drift → `checkout_configuration_mismatch`). Successful commit +
sync/ref failure / ABSENT checkoutSynchronization → campaign PAUSED
(`checkout_synchronization_required`); next task must not start until
coherence is re-proven. First real autonomous product commits T097/T098 are
retained. Historically the `318e5297…` campaign was intentionally paused after
those commits; after TA026 forensic export that campaign (and the later
`380df163…` T099 campaign) were **retired/terminated** and must not be
resumed/reused — adopt a new TA026-protected campaign for future product work.
That T099/T100 incident is historical, not the current product frontier.
For a new campaign, derive the accepted set from the reviewed
`specs/001-language-profile-onboarding/development-baseline.json` at the same
`planSourceRevision` as the plan; never infer it from this incident narrative.

```bash
# Terminal 1 — Temporal + core campaign Workers (foreground supervisor)
npm --prefix agent-orchestration run development:runtime

# Optional publication Worker (TA018) — not required for DevelopmentRun
npm --prefix agent-orchestration run development:runtime -- --with-publisher

# Status / clean stop (Workers + Temporal; persistence volume preserved)
npm --prefix agent-orchestration run development:runtime:status
npm --prefix agent-orchestration run development:runtime:down
```

Core campaign roles (explicit; publisher excluded):

| Role | Task queue |
|------|------------|
| orchestration | `agent-orchestration` |
| workspace | `agent-workspace` |
| executor | `agent-executor` |
| validation | `agent-validation` |
| report-validator | `agent-report-validator` |
| reviewer | `agent-reviewer` |
| commit | `agent-commit` |

Temporal ownership: Ctrl+C stops Workers and leaves repository Temporal running
for fast restart. Use `development:runtime:down` to stop Workers/runtime state
and Temporal (does not delete the Temporal persistence volume).

Process ownership fencing: PIDs in the supervisor state file are diagnostic
only. Ownership and external signaling require PID plus the Linux
`/proc/<pid>/stat` starttime (field 22). Stale or PID-reused state never
authorizes `SIGTERM`/`SIGKILL`. Prefer signaling a verified supervisor and
letting it stop its owned `ChildProcess` handles; orphan Workers are signaled
only when their saved identity still matches. Unprovable identity fails closed.

Supervisor state absence is not the same as an unreadable state file:
missing state permits start / idempotent down; malformed JSON, unsupported
schema (including legacy v1/v2 without identity), invalid shape, or permission/I/O errors fail
closed — no overwrite, no process signaling, and `runtime:down` does not stop
Temporal until ownership ambiguity is resolved.

**TA026 runtime identity / freshness:** after READY the supervisor prints
`runtimeIdentity` and `runtimeInstanceId` (`runtimeInstanceId` is diagnostic /
correlational only — execution authority is `runtimeIdentity` plus live
fencing). Supervisor state schema `development-runtime-supervisor/3` persists
the deterministic control-plane identity loaded by that live generation after a
build-snapshot fence (identity before production build must equal identity
after). Canonical wire form is
`development-runtime-identity/1:sha256:<64 lowercase hex>`.
`development:preflight`, `development:adopt`, and `development:start` share
`proveLiveDevelopmentRuntimeFreshness` — start/adopt re-prove immediately before
`workflow.start` and freeze that late identity. A successful executable
preflight reports `workerLiveness: "live_current"` (never `not_claimed`).
Positive freshness requires matched supervisor/children PID+starttime, fresh
supervisor heartbeat (30s; future timestamps fail closed), READY, and
identity/config match. Stale, absent, incomplete, or misconfigured live
runtimes fail closed with typed codes before any Workflow start. TA026 campaigns
freeze identity into DevelopmentRun input and carry it exactly across
Continue-As-New (checkpoint v3 or later).
Campaigns that enable `--max-tasks-per-run` use checkpoint v5 so the execution
window is carried with the existing frozen identity and resource-budget state.
Campaigns with `--max-phases-per-run` use checkpoint v6 to carry the frozen
phase window through Continue-As-New.
`development:runtime:status` includes a freshness classification
(`running_current` / `running_stale` / `not_running` / …) and non-secret
`models.executor` / `models.reviewer` (`backend`, `model`, `reasoningEffort`).

**TA029 model runtime profiles (accepted):**
role, backend, model, and reasoning effort are distinct. Codex and Cursor are
peer backends. Grok 4.6 reviewer is **Cursor-routed** (`grok-4.6` / `high` →
CLI `--model cursor-grok-4.6-high`). `--mode ask` is documented read-only
exploration, not the filesystem security proof. Reviewer confinement is the
LEWO bubblewrap sandbox (required in development too). Cursor permission deny
owns model-tool denial; project Cursor config is inert in the sealed reviewer
view. There is no direct xAI path. The versioned profile
`model-runtime-profile/1` contains no credentials. Its digest participates in
TA026 runtime identity, so campaigns freeze backend+model+effort per role.
First-time setup is explicit `init` (all six role fields). Role-specific `set`
updates an existing complete profile only. Changing models requires runtime
stopped → `development:models init|set` → new runtime → preflight → campaign.

When the installed `agent` is Grok Build CLI, the same `cursor` backend uses
its native `--model` and `--reasoning-effort` options. The reviewer runs in a
separate bubblewrap filesystem with a fresh Grok state directory, a read-only
credential mount, read-only tool selection and explicit private-home denial.
Both selected models must be present in `grok models`; the model profile must
be initialized before starting the runtime. CLI discovery does not invoke a
model or prove that a particular model actually applies a reasoning effort.
`audit --task-key` reads durable provenance for any canonical task; T100–T104
are only the no-argument forensic default.
Each new provider invocation records token usage from the Codex JSONL terminal
event or the Cursor or Claude headless JSON terminal result when available. Missing
terminal usage is recorded as `unavailable`.

**Claude Code backend (`claude`):** both roles run the `claude` CLI directly
(`-p --output-format json --model <pin> --effort <effort>`, prompt after `--`).
There is no model-list command, so a pin is proved against the closed
allowlist `claude-opus-5-5`, `claude-sonnet-5-5`, `claude-haiku-5-5`,
`claude-fable-5-2` plus the flags and `--effort` levels documented by
`claude --help`. Unknown ids fail closed; nothing is substituted. Efforts:
`low|medium|high|xhigh|max`.

- Executor: `--permission-mode acceptEdits --permission-prompts none`;
  Edit/Write are approved only inside the worktree. Bash runs only inside
  Claude Code's own sandbox (`--settings` with `sandbox.enabled`,
  `failIfUnavailable`, `allowUnsandboxedCommands: false`): read-only
  filesystem except the worktree, no network hosts. Linux needs `bwrap` and
  `socat` on PATH (`sudo apt install bubblewrap socat`); the executor Worker
  refuses to start without them. User settings, plugins, MCP servers and
  web tools are not loaded. The outcome file protocol is unchanged; the JSON
  `result` is a second outcome channel, as for Cursor.
- Reviewer: `--restricted --tools Read,Glob,Grep --permission-mode dontAsk
  --permission-prompts none --strict-mcp-config`, plus an explicit deny of
  write, shell, web and subagent tools. File tools are confined to the
  reviewer view; the review is the JSON `result`.
- Auth: the subscription login in the Claude config directory (`~/.claude`
  via HOME), or `ANTHROPIC_API_KEY` / `CLAUDE_CODE_OAUTH_TOKEN` when set.
  The CLI refreshes the short-lived login token by atomic rename under its
  own lock, so the config directory is used in place: copying it or
  mounting it read-only would rotate the owner's refresh token away. There
  is therefore no LEWO bubblewrap layer around Claude in development, and in
  production (bubblewrap without HOME) only the API-key or OAuth-token env
  works.
- Provenance: tokens, observed model (`modelUsage`) and session id come from
  the CLI-written JSON. Cost and duration are parsed but have no field in
  `model-invocation-resource-usage/1`; observed effort stays unproven.
- Live smoke (billed): `npm run build && node scripts/claude-backend-smoke.cjs`.

The trusted workspace worker checks Docker before Docker-backed gates and
verifies the Rust workspace lockfile resolves offline before Rust compilation
and test gates. For dependency upgrades, a frozen task can add
`(cargo-prefetch: quinn-proto@0.11.19 rustls@0.23.46)` to prefetch exact registry
releases and check their offline resolution before the first provider call.

**TA030 campaign resource budget (accepted):**
continuation caps for trusted provider invocation attempts and (when proven)
token totals. Not a mid-task kill switch. Intended future campaign profile
for capability analysis:

- executor = Cursor / grok-4.6 / high
- reviewer = Codex / gpt-5.6-terra / high

Invocation-only budgets are usable. `maxTotalTokens` still fails closed for
these backends because interrupted calls may not return terminal usage.
Hard cap and continuation safety threshold are different things. Default
continuation threshold is 80% (`DEFAULT_CAMPAIGN_RESOURCE_BUDGET_STOP_THRESHOLD_BPS
= 8000`). The current task is never killed because the threshold was crossed;
the threshold is evaluated only before starting another product task. Pause
reasons: `resource_accounting_unproven`, `resource_budget_exhausted`,
`resource_budget_threshold_reached`. Hard-cap exhaustion wins over threshold;
resource pauses win over the task-count limit and `phase_boundary`; the
task-count limit wins over `phase_boundary`. Editing
`DEFAULT_CAMPAIGN_RESOURCE_BUDGET_STOP_THRESHOLD_BPS` is not hot reload: rebuild
the current Node/client (and re-prove TA026 runtime freshness) before new
campaigns observe it. Existing campaigns stay frozen until `set-policy` /
`sync-defaults` against that updated client. Workflow never reads the constants
file. Policy Update never auto-resumes.
Current orchestration policy `2.0.0` permits four complete executor/reviewer
passes (one initial pass plus three corrections) and up to three executor and
review render attempts. Reviews block only for hard reasons
(`.agent/policies/review.md`); each re-review receives the prior round's
findings, and the review after the last admitted correction is a final round
in which only hard reasons may block. Official new-start clients require
`2.0.0`; historical `1.0.0` through `1.4.0` remain only replay-compatible. A fresh direct Temporal `workflow.start` is not replay and
cannot select a historical policy. Caps and threshold do not change TA026
identity; a control-plane source change does.

```bash
npm --prefix agent-orchestration run development:start -- \
  ...existing authority flags... \
  --max-provider-invocations 120 \
  --budget-stop-threshold-percent 80
npm --prefix agent-orchestration run development:budget -- show \
  --workflow-id <id>
npm --prefix agent-orchestration run development:budget -- set-policy \
  --workflow-id <id> \
  --max-provider-invocations 200 \
  --stop-threshold-percent 75
npm --prefix agent-orchestration run development:budget -- sync-defaults \
  --workflow-id <id>
```

```bash
npm --prefix agent-orchestration run development:models -- show
npm --prefix agent-orchestration run development:models -- init \
  --executor-backend codex \
  --executor-model gpt-5.6-terra \
  --executor-reasoning-effort high \
  --reviewer-backend cursor \
  --reviewer-model grok-4.6 \
  --reviewer-reasoning-effort high
npm --prefix agent-orchestration run development:models -- set \
  --role reviewer --backend cursor --model grok-4.6 --reasoning-effort xhigh
npm --prefix agent-orchestration run development:models -- audit
```

Non-secret local defaults (env always wins when set): `TEMPORAL_ADDRESS`,
`TEMPORAL_NAMESPACE=lewo-agent-dev`, `LEWO_REPOSITORY_KEY=lewo`,
`LEWO_REPOSITORY_ROOT` (git top-level), `LEWO_STORAGE_ROOT`, Codex backends,
`LEWO_COMMIT_TARGET_REF=refs/heads/main`, local commit author identity. Secrets
are never written into committed config. The shared operator boundary is
`applyDevelopmentOperatorEnvironment` (TA021) — used by preflight and
campaign-plane CLIs so they resolve identical local defaults.

### Debugging: individual Worker commands

Individual `worker:*` commands remain for debugging. If documenting manual tabs,
use these names: `LEWO orchestration`, `LEWO workspace`, `LEWO executor`,
`LEWO validation`, `LEWO report-validator`, `LEWO reviewer`, `LEWO commit`,
`LEWO publisher`. Manual tabs are **not** the primary operating procedure.

### Orchestration Worker (Workflow-only)

```bash
npm --prefix agent-orchestration run worker:orchestration
```

- task queue: `agent-orchestration`
- hosts `RunTaskWorkflow`, `CommitTaskWorkflow`, `DevelopmentRunWorkflow`, and
  `RemotePublicationWorkflow`
- registers **no** Activities
- graceful SIGINT/SIGTERM shutdown
- emits structured `LEWO_WORKER_READY role=orchestration taskQueue=agent-orchestration`

### Commit Worker (TA012 — Activity-only)

```bash
# Required env (fail-closed if missing/invalid):
#   LEWO_STORAGE_ROOT / LEWO_REPOSITORY_KEY / LEWO_REPOSITORY_ROOT
#   LEWO_COMMIT_TARGET_REF     fully-qualified refs/heads/… CAS target
#   LEWO_COMMIT_AUTHOR_NAME / LEWO_COMMIT_AUTHOR_EMAIL
# Optional:
#   LEWO_COMMIT_COMMITTER_NAME / LEWO_COMMIT_COMMITTER_EMAIL (default: author)
# Plus Temporal:
#   TEMPORAL_ADDRESS / TEMPORAL_NAMESPACE

npm --prefix agent-orchestration run worker:commit
```

- task queue: `agent-commit`
- registers exactly `commitAcceptedRevision` (Activity-only; no Workflow definitions)
- local Git commit of exact `acceptedRevision` from trusted `ReadyForCommitResult`
- no `git push`; no PR / next-task advancement (optional TA018 is a separate Worker)

### Publisher Worker (TA018 — Activity-only)

```bash
# Required env (fail-closed):
#   LEWO_STORAGE_ROOT / LEWO_REPOSITORY_KEY / LEWO_REPOSITORY_ROOT
#   LEWO_PUBLICATION_MODE          push | github_pr
#   LEWO_PUBLICATION_LOCAL_REF     refs/heads/…
#   LEWO_PUBLICATION_REMOTE_URL    credential-free remote URL
#   LEWO_PUBLICATION_REMOTE_REF    refs/heads/…
#   LEWO_PUBLICATION_SSH_PRIVATE_KEY_PATH / LEWO_PUBLICATION_SSH_KNOWN_HOSTS_PATH
# github_pr also requires:
#   LEWO_PUBLICATION_GITHUB_OWNER / REPO / BASE_REF / TOKEN_PATH
# Plus Temporal:
#   TEMPORAL_ADDRESS / TEMPORAL_NAMESPACE

npm --prefix agent-orchestration run worker:publisher
```

- task queue: `agent-publisher`
- registers exactly `publishRemoteRevision` (Activity-only)
- private bare Git push of exact completed DevelopmentRun revision; optional GitHub PR
- no executor/reviewer/commit model credentials; no authoritative local repo mutation
- not started by DevelopmentRunWorkflow — explicit `development:publish` only

### Report validation CLI (TA006)

Thin adapter around the same production validation core. Opaque `ArtifactRef`
values are resolved only through an explicit local mapping under a configured
root (not ArtifactStore; not path-from-ref).

```bash
npm --prefix agent-orchestration run build

# Validate an implementation candidate
npm --prefix agent-orchestration run report:validate -- implementation \
  --input /path/to/validate-implementation-input.json \
  --artifact-map /path/to/artifact-map.json

# Validate a review candidate
npm --prefix agent-orchestration run report:validate -- review \
  --input /path/to/validate-review-input.json \
  --artifact-map /path/to/artifact-map.json
```

Artifact map shape (array entries preserve duplicates for fail-closed detection):

```json
{
  "rootDirectory": "/abs/or/relative/to/map/file",
  "mappings": [
    {
      "ref": "opaque-ref-token",
      "path": "relative/path/under/root.bin"
    }
  ]
}
```

Duplicate exact entries and same-ref/different-path conflicts are rejected at
decode time (exit code `2`). Absolute paths, `..` escapes, symlink escapes, and
missing/unreadable targets also fail closed at the CLI adapter.

Exit codes: `0` valid, `1` typed validation rejection (`WorkflowFailureCode`),
`2` CLI/config/decode error. Outputs are bounded JSON and never dump artifact
bytes.

### Workspace Worker (TA007 — real)

```bash
# Required env (fail-closed if missing/invalid):
#   LEWO_STORAGE_ROOT      absolute storage root
#   LEWO_REPOSITORY_KEY    configured repositoryKey (trusted registry entry)
#   LEWO_REPOSITORY_ROOT   absolute Git repository root for that key
# Plus Temporal:
#   TEMPORAL_ADDRESS / TEMPORAL_NAMESPACE (same as orchestration Worker)

npm --prefix agent-orchestration run worker:workspace
```

- task queue: `agent-workspace`
- registers only workspace-owned Activities listed above
- graceful SIGINT/SIGTERM shutdown
- no public network requirements beyond Temporal

### Executor Worker (TA008 — real)

```bash
# Required env (fail-closed if missing/invalid):
#   LEWO_STORAGE_ROOT / LEWO_REPOSITORY_KEY / LEWO_REPOSITORY_ROOT
#   LEWO_EXECUTOR_BACKEND          codex | cursor | claude
# Optional:
#   LEWO_EXECUTOR_CODEX_MODEL      Codex `-m` model
#   LEWO_EXECUTOR_CURSOR_MODEL     Cursor `agent --model`
#   LEWO_EXECUTOR_CLAUDE_MODEL     Claude `--model` (set by the model profile)
#   LEWO_EXECUTOR_TIMEOUT_MS       child wall-clock timeout (default 30m)
#   LEWO_EXECUTOR_MAX_STDOUT_BYTES / LEWO_EXECUTOR_MAX_STDERR_BYTES
#   LEWO_EXECUTOR_CODEX_EXECUTABLE (default: codex)
#   LEWO_EXECUTOR_CURSOR_EXECUTABLE (default: agent)
#   LEWO_EXECUTOR_CLAUDE_EXECUTABLE (default: claude)
# Plus Temporal:
#   TEMPORAL_ADDRESS / TEMPORAL_NAMESPACE

npm --prefix agent-orchestration run worker:executor
```

- task queue: `agent-executor`
- registers `runExecutor`, `runCorrection`, and `importContinuationDraft`
  (Activity-only; no Workflow definitions)
- discovered non-interactive CLIs (host versions at implementation time):
  - Codex (`codex-cli 0.146.0`):
    `codex exec --color never --sandbox workspace-write [-m MODEL] -C <workspace> -- <prompt>`
  - Cursor Agent (`agent`, not the IDE `cursor` binary):
    `agent --print --output-format text --trust --force [--model MODEL] --workspace <workspace> -- <prompt>`
- spawn uses executable + argv array (no shell); one child process per physical attempt
- provider/model selection is Worker configuration, not Workflow input

### Validation Worker (TA009)

```bash
# Same storage/repo roots as workspace/executor:
#   LEWO_STORAGE_ROOT / LEWO_REPOSITORY_KEY / LEWO_REPOSITORY_ROOT
# Optional:
#   LEWO_VALIDATION_TIMEOUT_MS
#   LEWO_VALIDATION_MAX_STDOUT_BYTES / LEWO_VALIDATION_MAX_STDERR_BYTES

npm --prefix agent-orchestration run worker:validation
```

- task queue: `agent-validation`
- registers `runValidation`, `importContinuationValidation`, and
  `assembleImplementationReport`
  (Activity-only; no Workflow definitions; no model credentials/invocation)
- worktree access is owned-WorkspaceRef only (never a path from Activity input)
- TreeRevision for `passed` / `blocked_external` is trusted Git measurement after gates
- large gate stdout/stderr stay in ArtifactStore; Activity results carry bindings only

### Report-validator Worker (TA010)

```bash
# Required env:
#   TEMPORAL_ADDRESS / TEMPORAL_NAMESPACE (optional; defaults apply)
#   LEWO_STORAGE_ROOT

npm --prefix agent-orchestration run worker:report-validator
```

- task queue: `agent-report-validator`
- registers exactly `validateImplementationReport` + `validateReviewResult`
  (Activity-only; no Workflow, workspace/snapshot services, or model providers)
- Artifact reads are scoped to the trusted ExecutionScopeKey

### Reviewer Worker (TA010)

```bash
# Required env:
#   TEMPORAL_ADDRESS / TEMPORAL_NAMESPACE (optional; defaults apply)
#   LEWO_STORAGE_ROOT
#   LEWO_REVIEWER_BACKEND=codex|cursor|claude
# Optional:
#   LEWO_REVIEWER_CODEX_MODEL / LEWO_REVIEWER_CURSOR_MODEL / LEWO_REVIEWER_CLAUDE_MODEL
#   LEWO_REVIEWER_CLAUDE_EXECUTABLE (default: claude)
#   LEWO_REVIEWER_TIMEOUT_MS
#   LEWO_REVIEWER_MAX_STDOUT_BYTES / LEWO_REVIEWER_MAX_STDERR_BYTES

npm --prefix agent-orchestration run worker:reviewer
```

- task queue: `agent-reviewer`
- registers exactly `runReviewer` (Activity-only; no Workflow definitions)
- pre-model evidence/snapshot boundary; never mounts the executor mutable worktree
- Codex (production-enabled): sealed `lewo-reviewer` permission profile —
  exact reviewer-view filesystem reads (`subject-index.json`,
  `subject-data/**`, `evidence/manifest.json`, verified evidence items);
  arbitrary sandbox network disabled; `web_search = "disabled"`
- Cursor: recognized backend; TA029 enables it only with an explicit catalog
  pin **and** the LEWO bubblewrap reviewer sandbox (development included).
  The reviewer workspace is a trusted passive projection so nested product
  AGENTS/rules/skills/MCP files cannot be auto-discovered. Ask-mode/`--print`
  help text is not the filesystem security proof. Worker startup fails closed
  if bubblewrap is unavailable or the catalog pin is missing.
- application-level separation only — OS/container/cgroup containment is TA013

### Local storage cleanup (explicit)

Temporal `temporal:reset` does **not** remove ArtifactStore / snapshot objects.
For local tests, delete the configured `LEWO_STORAGE_ROOT` directory explicitly
when you intend to wipe run-local artifacts and global snapshot objects.

### Start / query / cancel stub workflow

```bash
npm --prefix agent-orchestration run workflow:start -- \
  --repository-key demo-repo \
  --task-key demo-task \
  --base-revision aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa \
  --request-correlation-id 01234567-89ab-4cde-8901-23456789abcd \
  --orchestration-policy-version 2.0.0 \
  --policy-version 1.0.0

npm --prefix agent-orchestration run workflow:query -- \
  lewo:v1:demo-repo:demo-task getRunStatus

npm --prefix agent-orchestration run workflow:cancel -- \
  lewo:v1:demo-repo:demo-task
```

Trusted Client computes `workflowId = lewo:v1:<repositoryKey>:<taskKey>`.
`ExecutionScopeKey` is derived from namespace + workflowId + requestCorrelationId
and is **not** a start input field. Numeric budgets are not CLI flags.

### Development campaign plane (TA016 / TA017 / TA018 / TA019)

For a new feature, first follow the repository's Temporal-first rule in
`AGENTS.md`. Bind that feature's committed plan and explicitly set
`LEWO_COMMIT_TARGET_REF` for **both** the runtime and operator commands. Do not
reuse the feature 001 examples or baseline as a default task queue.

Normal path for a feature branch (`specs/<branch>/tasks.md` plus optional
`development-baseline.json`), run from that branch with a clean tree:

```bash
npm --prefix agent-orchestration run -s development:go -- 006-isolated-test-stand
npm --prefix agent-orchestration run -s development:watch -- <workflowId>
```

`development:go` sets `LEWO_COMMIT_TARGET_REF=refs/heads/<branch>`, warns about
oversized task lines, restarts a stale runtime in the background (log under
`$LEWO_STORAGE_ROOT/runtime/`), runs preflight, adopts or starts the campaign
with policy `2.0.0` and cancels it if `executionBaseRevision` is not the branch
tip. `development:watch` prints one line per stage change and a summary of each
review, appends non-blocking findings of accepted reviews to
`$LEWO_STORAGE_ROOT/followups/<branch>.md`, and on a task stop exports the
continuation snapshot as branch `wip/<branch>/<task>-<scope>`. It exits 0 when
the campaign closes and 2 when it pauses.

New campaigns carry Git-proven task authority into workspace completion
projection. A single-file `specs/<number>-<slug>/tasks.md` uses only its sibling
`development-baseline.json`; provide an empty baseline for an unaccepted plan.
Identical T-numbers in another feature do not identify the same work. Only the
exact legacy `001-language-profile-onboarding/tasks.generated.md` binding uses
the old fragment/generator projection. Old recorded activity inputs remain
replay-compatible. Provisional worktree marks are not accepted completions until
review and commit settlement succeed. Do not rename `repositoryKey` to avoid
legacy projection: LEWO-specific validation gates are repository-bound.

For trusted focused Cargo checks, a frozen task may declare, for example,
`(validation: cargo-package-test:account_policy:isolated_document_origin; cargo-package-filter:api_runtime:isolated_document_origin)`.
The package allowlist is `account_policy`, `api_runtime`, and `lewo_tests`;
test targets and filters are constrained identifiers, not shell commands. The
legacy `cargo-test:<target>[:<filter>]` still selects the `lewo_tests` package.
An executor's own test history alone is not trusted validation evidence.
The fixed declaration `ao-test-unit` selects the existing orchestrator unit
suite gate; arbitrary npm script names remain unauthorized by task text.

```bash
# Ordinary fresh-plan start (baseline-empty)
npm --prefix agent-orchestration run development:start -- \
  --repository-key lewo \
  --plan-source-revision <FULL_COMMIT_SHA> \
  --source-plan-locator specs/001-language-profile-onboarding/tasks.generated.md \
  --orchestration-policy-version 2.0.0 \
  --policy-version 1.0.0

# Adopt existing product plan with human-reviewed legacy baseline (TA019)
# Terminal 1 must already be running: development:runtime
# No giant LEWO_* export block required for normal local mode (TA021).
HEAD="$(git rev-parse HEAD)"
npm --prefix agent-orchestration run development:preflight -- \
  --repository-key lewo \
  --plan-source-revision "$HEAD" \
  --source-plan-locator specs/001-language-profile-onboarding/tasks.generated.md \
  --baseline-source-locator specs/001-language-profile-onboarding/development-baseline.json
# Baseline-aware readiness: same trusted plan+baseline bind as adopt, core role
# config validation, GitBound task-context probe on the next eligible task,
# backend-aware reviewer capability probe. Does not invoke model inference or
# prove Temporal poller liveness; it does prove live runtime identity/freshness.
# Does not start a campaign.

npm --prefix agent-orchestration run development:adopt -- \
  --repository-key lewo \
  --plan-source-revision "$HEAD" \
  --source-plan-locator specs/001-language-profile-onboarding/tasks.generated.md \
  --baseline-source-locator specs/001-language-profile-onboarding/development-baseline.json \
  --orchestration-policy-version 2.0.0 \
  --policy-version 1.0.0

# Optional bounded execution window: stop after 10 successful autonomous
# commits, or earlier at a phase boundary unless a phase window is configured.
# Pass the same flag to development:preflight to validate it before start;
# preflight validates but never persists or starts a campaign.
npm --prefix agent-orchestration run development:adopt -- \
  --repository-key lewo \
  --plan-source-revision "$HEAD" \
  --source-plan-locator specs/001-language-profile-onboarding/tasks.generated.md \
  --baseline-source-locator specs/001-language-profile-onboarding/development-baseline.json \
  --orchestration-policy-version 2.0.0 \
  --policy-version 1.0.0 \
  --max-tasks-per-run 10

# Optional phase window: allow up to three phases in one run window. The
# supervisor still selects, validates, and commits exactly one task at a time.
# Pass the same flag to development:preflight to validate it before start.
npm --prefix agent-orchestration run development:adopt -- \
  --repository-key lewo \
  --plan-source-revision "$HEAD" \
  --source-plan-locator specs/001-language-profile-onboarding/tasks.generated.md \
  --baseline-source-locator specs/001-language-profile-onboarding/development-baseline.json \
  --orchestration-policy-version 2.0.0 \
  --policy-version 1.0.0 \
  --max-phases-per-run 3

npm --prefix agent-orchestration run development:pause -- \
  --workflow-id lewo:development:v1:<repositoryKey>:<planDigestHex>

npm --prefix agent-orchestration run development:resume -- \
  --workflow-id lewo:development:v1:<repositoryKey>:<planDigestHex>

npm --prefix agent-orchestration run development:query -- \
  lewo:development:v1:<repositoryKey>:<planDigestHex>

npm --prefix agent-orchestration run development:result -- \
  lewo:development:v1:<repositoryKey>:<planDigestHex>

# Optional TA018 — after campaign outcome === completed only
npm --prefix agent-orchestration run development:publish -- \
  --source-workflow-id lewo:development:v1:<repositoryKey>:<planDigestHex>
```

For the current LEWO product campaign, the full parseable Speckit plan is
`specs/001-language-profile-onboarding/tasks.generated.md` (332 tasks). The
compact index `tasks.md` is **not** the full plan source. Pre-control-plane
completions T001–T096 are adopted only via the reviewed
`development-baseline.json` artifact — Markdown checkboxes are never completion
authority, and baseline entries are never fabricated `TrustedTaskCompletion`
records.

`development:start` binds `TrustedPlanSnapshot` from the exact Git revision,
derives `executionBaseRevision` from configured `LEWO_COMMIT_TARGET_REF` tip
(not a caller SHA), and starts `DevelopmentRunWorkflow` with an empty baseline.
`development:preflight` (adopt mode) and `development:adopt` bind the same plan
plus a trusted completion baseline from the **same** `planSourceRevision`.
Preflight also fail-closed proves the live `development:runtime` matches the
current control-plane identity (TA026) before Temporal campaign start.
Preflight selects the next eligible task under the baseline projection and
probes that frozen authority — it must not silently use `completed=[]`. The
supervisor selects the eligible task (union of baseline + TA017 completions),
proves the frozen definition, and starts `RunTaskWorkflow`. Operator `pause` /
`resume` use only `--workflow-id`; resume cannot inject
task/plan/completion/base-revision/phase/next-task authority.

On a retry-safe task stop, the child now persists a content-addressed
continuation snapshot before cleaning its worktree. `development:resume`
restores that tree in the next execution scope when the frozen task definition,
base revision, task key, and agent policy still match. A completed executor
draft is re-bound to the new scope without another provider call; a previously
passed validation is also reused only if the required gate set still matches
and every prior gate log verifies. A correction-limit or invalid implementation
report keeps the workspace but reruns the model, since replaying the same draft
cannot resolve that stop. If snapshot capture fails, the worktree is retained
and the campaign fails closed instead of silently restarting from scratch.
This handoff applies to new task runs under this control plane; it cannot
reconstruct workspaces already cleaned by older runs or import evidence from a
separately cancelled campaign.

**TA017 (live path):** after `ReadyForCommit`, the supervisor starts
`CommitTaskWorkflow` inside an irreversible non-cancellable settlement scope,
builds canonical `TrustedTaskCompletion`, advances `executionBaseRevision` to
`committedRevision`, proves TA025 checkout synchronization when required, then
evaluates TA030 resource-budget continuation then TA028 phase-boundary stop
policy, task-window stop policy, and optional phase-window stop policy against
the next eligible task before
Continue-As-New. The precedence order is: resource-accounting/budget pause,
then task-count limit, then phase-window boundary. Same frozen `phaseKey`
continues autonomously when all enabled policies allow it. By default a
different phase pauses with `pauseReason=phase_boundary`; with
`--max-phases-per-run N`, the first N−1 phase boundaries continue and the Nth
pauses (`resumeAllowed=true`, `activeTaskKey=null`, bounded `phaseBoundary`
context). Existing `development:resume` continues into the frozen next phase
and resets the phase window — no task/phase injection. No next task completes
the campaign (not a resource, task-count, or phase-boundary pause).

An optional `--max-tasks-per-run N` adds a trusted execution window without
changing task eligibility. The supervisor still selects exactly one task at a
time from the frozen plan and settles it atomically. It pauses with
`pauseReason=task_count_limit` after N successful autonomous commits, or at an
earlier phase boundary. Resuming from either of those planned boundaries starts
a fresh N-task window; operator and resource-budget pauses do not bypass the
current window. The task window is checkpointed across Continue-As-New and
exposed as `status.taskBatch`; it cannot name, skip, reorder, or inject tasks.
The optional phase window is also checkpointed (schema
`development-run-checkpoint/6`). When both limits apply, the task-count limit
is evaluated first.

**Runtime identity during an execution window:** a campaign freezes the live
control-plane `runtimeIdentity` at start. Do not restart Workers on changed
source while that campaign is expected to continue: the new runtime identity
cannot resume its frozen workflow safely. Let the planned window reach its
pause, record its accepted tasks in the trusted baseline, then restart the
runtime, run preflight, and start a new adopt campaign from that baseline.
At **initial** start
the supervisor proves that worst-case checkpoint / completed-result payloads
for the bound plan fit the derived byte ceilings — before prove, RunTask,
CommitTask, or Git mutation — so capacity cannot first fail after an
irreversible commit.

**Single-task atomicity (FR-DCP-009):** each campaign cycle owns exactly one
selected `taskKey` + `definitionDigest`. The bound plan (including future /
neighbor tasks and phases) is inspectable **context**, not execution authority.
There is no phase-level, array, or concurrent batch task execution. A bounded
task-count window is only a post-settlement stop policy. One successful
`CommitTask` / `TrustedTaskCompletion` settles one task before the next
`RunTask` may start. Production executor/reviewer/correction instructions encode
this boundary (context-aware scope; justified edits to previously accepted code
via existing report evidence fields; proactive future-task work is a scope
violation). Broad regression validation remains evidence for the current task
only.

**TA019 (resumable campaign):** operator pause is latched and honored only at
safe boundaries (never abandons in-flight CommitTask). Retry-safe
blocked/failed RunTask results enter application `PAUSED` (campaign stays open)
instead of destroying progress; resume re-runs the same logical task with a
fresh `requestCorrelationId`. Security/invariant failures remain terminal.
`PAUSED` state survives an orchestration Worker restart (durable Workflow
state, not in-memory). Coverage: `test/TA019-coverage.md` — **TA019 accepted**.

**Commit settlement cancellation:** once autonomous CommitTask settlement
begins, campaign cancellation cannot abandon the in-flight CommitTask. After a
successful settlement under cancellation, the campaign closes as
`cancelled` / `kind: after_commit` with the TrustedTaskCompletion retained —
never Continue-As-New, never the next task. Typed commit failure under
cancellation still returns the causally validated commit failure.

**TA016 replay compatibility:** histories without patch marker
`ta017-autonomous-loop-v1` still close at `ready_for_explicit_commit` (no
supervisor commit). Manual `workflow:commit` remains available for that path.
Histories without `ta019-resumable-campaign-v1` keep pre-TA019 terminal
blocked/failed close semantics.

**TA017 replay corpus:** `development-run-ta017-can-source.history.json` (CAN
command + checkpoint) and `development-run-ta017-can-continuation.history.json`
(continued Run). TA016 Ready fixture is retained unchanged.

**TA018 optional publication:** after `outcome: completed`, operators may run
`development:publish` to start `RemotePublicationWorkflow` on a separate
`agent-publisher` Worker. Local campaign completion never requires publisher,
network, or publication credentials. Replay:
`remote-publication-ta018-happy.history.json`. Publication uses only the final
`executionBaseRevision` — not baseline details.

Ordinary `workflow:start` uses Temporal SDK `@temporalio/client@1.28.0` spelling:

- `workflowIdConflictPolicy: "FAIL"` — second start while running is rejected
- `workflowIdReusePolicy: "REJECT_DUPLICATE"` — start after a closed/terminal
  execution is rejected (ordinary start is **not** `authorizeRerun`)

Supported start-authority `AgentPolicyVersion` is `1.0.0` (committed `.agent`
package). Unknown versions at start raise typed `StartRejectionError` with
`StartRejectionCode.unknown_agent_policy_version` **before** any Temporal start
RPC. Assembled implementation candidates carry an observed SemVer
(`CandidateAgentPolicyVersion`); inequality with the closed expected version is
classified as `agent_policy_version_mismatch` by `validateImplementationReport`
(FR-ORCH-075). Orchestration policy version remains a separate check
(`unknown_orchestration_policy_version`).

`authorizeRerun` / `workflow:rerun` is **TA014 accepted** (see
`test/TA014-coverage.md`): separate trusted
Client path, fresh UUIDv4 `requestCorrelationId` generated by trusted code
(caller cannot supply/reuse), auditable via structured authorizeRerun JSON
response (Temporal Run IDs observational; no separate audit DB), new Temporal
Run ID / ExecutionScopeKey,
base revision = tip of configured trusted commit target ref via read-only
`readRefCommit` + configured repository/target-ref binding (caller MUST NOT
supply arbitrary SHA or alternate ref). Ordinary start remains unchanged.

### Authorized rerun CLI (TA014)

After a closed prior `RunTaskWorkflow` execution for the same logical task:

```bash
npm --prefix agent-orchestration run workflow:rerun -- \
  --repository-key demo-repo \
  --task-key demo-task \
  --orchestration-policy-version 2.0.0 \
  --policy-version 1.0.0
```

Requires `LEWO_REPOSITORY_KEY`, `LEWO_REPOSITORY_ROOT`, and
`LEWO_COMMIT_TARGET_REF` (same binding surface as commit). Operator MUST NOT
pass `--request-correlation-id`, `--base-revision`, or `--target-ref`.

### Explicit commit CLI (TA012)

After a completed `RunTaskWorkflow` with `outcome: "ready_for_commit"`:

```bash
npm --prefix agent-orchestration run workflow:commit -- \
  --source-workflow-id lewo:v1:demo-repo:demo-task \
  --source-first-execution-run-id <source-first-execution-run-id>
```

Trusted Client loads the exact source `ReadyForCommitResult` from Temporal.
Operator MUST NOT supply `acceptedRevision`, target ref, message, or author —
those come from the accepted result and commit Worker configuration.
`CommitTaskWorkflow` has no `requestCancellation` Signal (commit is a short
irreversible operation).

### TA011 Workflow behavior (current SUT)

New executions take the full pipeline (`loadTaskContext` → workspace → executor /
correction → validation → implementation validate → review snapshot → reviewer →
review validate → terminal). Attempt counters distinguish infrastructure retry,
executor/reviewer render regeneration, and correction admission. Correction
physical identity is
`<scope>:correction:<logicalImplementationAttempt>:render:<renderAttempt>`.
Pre-TA011 Event Histories without the patch marker continue to replay the TA004
cancellation-only path.

## SDK / hashing pins

| Package | Pin |
|---------|-----|
| `@temporalio/*` (incl. `@temporalio/testing`) | exact `1.28.0` |
| `@noble/hashes` | exact `2.4.0` (Workflow-safe SHA-256 for ExecutionScopeKey / digests) |
| `ajv` | exact `8.20.0` (Draft 2020-12 runtime validation of committed `.agent` schemas) |

### SDK pin invariant

All direct `@temporalio/*` dependencies must share one exact version (`1.28.0`).
Range operators (`^`, `~`, `>`, `*`, `latest`, …) are rejected by
`scripts/verify-temporal-sdk-pins.cjs`. The deprecated `temporalio` meta-package
is forbidden.

## Implemented capabilities

| Task | Scope |
|------|--------|
| TA014 | Auditable Authorized Rerun (`authorizeRerun`) — **accepted** |
| TA015 | Trusted Task Plan Authority (`003`) — **accepted** |
| TA016 | DevelopmentRunWorkflow supervisor (`003`) — **accepted** |
| TA017 | Autonomous commit + next-task — **accepted** |
| TA018 | Optional remote publication (push/PR) — **accepted** |
| TA019 | Existing plan adoption + resumable pause/resume — **accepted** |
| TA020 | Real-runtime operator gaps — **accepted** |
| TA021 | Local development operator CLI defaults parity — **accepted** |
| TA022 | Executor outcome contract parity & render diagnostics — **accepted** |
| TA023 | Reviewer result contract parity & runtime protocol diagnostics — **accepted** |
| TA024 | Implementation-report assembly contract parity & runtime diagnostics — **accepted** |
| TA025 | Checked-out target ref synchronization after autonomous commit — **accepted** |
| TA026 | Development runtime identity & freshness gate — **accepted** |
| TA027 | Trusted validation gate authority — **accepted** |
| TA028 | Phase-bounded campaign execution & stop policy — **accepted** |
| TA029 | Model runtime profiles, Cursor/Codex backends, provenance — **accepted** |
| TA030 | Campaign token & model-invocation budget — **accepted** |

TA014–TA027 are accepted. TA028 is accepted. TA029 is accepted.
TA030 is accepted.

### Declarative task validation gates

A Git-bound task definition can declare one or more additional trusted gates
without giving a model authority to invent shell commands. Use the closed task
marker `(validation: cargo-test:<target>[:<filter>]; tasks-generated-check;
tasks-verify)`. `cargo-test` is translated to the fixed `lewo_tests` Cargo
grammar; the two task-tool entries translate to the repository's generator and
verifier. Unsupported or malformed entries fail at the orchestration boundary.
Executor-reported command history remains descriptive evidence and never
promotes itself to a trusted gate.
The blocked pre-TA027 T100 campaign (`d91f4a405a6a206c…`) and pre-TA026
campaigns `318e5297…` / `380df163…` are forensic history and must not be
resumed or reused. Their T099/T100 frontier is not current campaign authority;
bind the reviewed baseline and plan from one exact Git revision. See
`test/TA022-coverage.md`, `test/TA023-coverage.md`, `test/TA024-coverage.md`,
`test/TA025-coverage.md`, `test/TA026-coverage.md`, `test/TA027-coverage.md`, `test/TA028-coverage.md`, `test/TA029-coverage.md`, and `test/TA030-coverage.md`.

Separate out-of-scope CLI UX note: `development:result` decodes DevelopmentRun
results only — passing a RunTaskWorkflow id yields
`DevelopmentRunResult.schemaVersion: unsupported`.

`002-agent-orchestration` is the stable **Task Execution Plane**
(maintenance/corrections only). Campaign/plan orchestration lives in `003`.

Architecture authority: `specs/002-agent-orchestration/` and
`specs/003-agent-development-control-plane/`. This README does not redefine
those decisions.
