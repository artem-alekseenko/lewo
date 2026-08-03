# `@lewo/agent-orchestration`

Developer-platform Temporal orchestration package for the Learning Words agent
workflow. This is **not** a product backend module and must stay outside the Rust
product domain and feature `001-language-profile-onboarding`.

## Current status (TA004)

TA004 adds the contract foundation, deterministic pure helpers, a stub
`RunTaskWorkflow`, and Worker/client entrypoints on top of the TA003 local
Temporal stack:

- nominal digest kinds + runtime decoders
- nominal `ExecutionScopeKey` derivation (Workflow-safe SHA-256 + RFC 4648 Base32)
- `ArtifactBinding` authority model (no parallel ref+digest fields)
- discriminated source/candidate/result contracts + structural union decoders
- local-idempotency input-digest guard (contract only; no store yet)
- exact terminal failure classifier (digest > revision > invariant)
- Workflow-only orchestration Worker on task queue `agent-orchestration`
- operator CLI: `workflow:start` / `workflow:query` / `workflow:cancel`
- ordinary `workflow:start` rejects running conflicts **and** closed-Workflow reuse
- unknown `AgentPolicyVersion` / `OrchestrationPolicyVersion` rejected before Temporal start
- future activity-role Workers fail fast (no fake Activities)

Still not available (TA005+):

- Temporal replay / integration matrix
- real Activities (workspace, executor, validation, report-validator, reviewer)
- ArtifactStore / snapshot persistence
- Codex / model integration
- ReadyForCommit path (structural decode exists; pipeline not wired)
- `authorizeRerun` Client path (planned; ordinary start must not substitute)

## Requirements

| Tool | Baseline |
|------|----------|
| Node.js | `24.18.0` (Node 24 line; see `.nvmrc`) |
| npm | `11.16.0` |
| TypeScript | `6.0.3` (local `devDependency`) |
| Docker Engine + Compose v2 | required for the local Temporal stack |

Supported Node/npm are enforced by the combination of:

- `package.json` `engines` — compatibility metadata for the supported ranges
- project-local `.npmrc` `engine-strict=true` — npm `install`/`ci` fail-fast when
  the current runtime/package manager does not satisfy `engines`
- npm 11 `devEngines` (`onFail: "error"`) — source-workspace enforcement before
  npm `install`/`ci`/`run` under npm 11

`engines` alone is not a hard gate.

## Setup

From the repository root:

```bash
npm ci --prefix agent-orchestration
```

## Static validation (no Temporal runtime required)

```bash
npm --prefix agent-orchestration run check
```

`check` runs:

1. `verify:sdk-pins` — exact, uniform `@temporalio/*` pins at `1.21.1`; rejects the deprecated `temporalio` meta-package and range specifiers
2. `typecheck` — package sources
3. `typecheck:types` — nominal digest assignability negatives
4. `test:unit` — TA004 pure/decoder unit tests
5. `build` — emit to `dist/`

Runtime Compose availability is intentionally **not** part of `check`.

## Local Temporal stack (TA003)

Canonical Compose file: `agent-orchestration/compose.yaml`
Compose project name: `lewo-agent-orchestration`

Upstream Compose pattern:
[`temporalio/samples-server`](https://github.com/temporalio/samples-server)
`compose/docker-compose-dev.yml` (dev-server + SQLite file persistence + bundled
UI + named volume). This repository does **not** vendor upstream `latest`.

| Component | Pin |
|-----------|-----|
| Image | `temporalio/temporal:1.8.2@sha256:cf86707827fac99e4d1c4a47dc11b105382d796199c7bd41fb3213fb0471628e` |
| Temporal CLI (in image) | `1.8.2` |
| Temporal Server | `1.31.2` |
| Temporal UI (bundled) | `2.50.1` |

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

TA004 defaults to namespace `lewo-agent-dev`. Create it once against the local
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
| `TEMPORAL_ADDRESS` | `127.0.0.1:7233` | must be loopback unless `TEMPORAL_ALLOW_NON_LOOPBACK=1` |
| `TEMPORAL_NAMESPACE` | `lewo-agent-dev` | changes ExecutionScopeKey derivation |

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

## Runnable Worker / workflow commands (TA004)

Build first (`npm --prefix agent-orchestration run build` or `check`).

### Orchestration Worker (Workflow-only)

```bash
npm --prefix agent-orchestration run worker:orchestration
```

- task queue: `agent-orchestration`
- hosts `RunTaskWorkflow`
- registers **no** Activities
- graceful SIGINT/SIGTERM shutdown

### Future activity-role Workers (fail fast in TA004)

```bash
npm --prefix agent-orchestration run worker:workspace
npm --prefix agent-orchestration run worker:executor
npm --prefix agent-orchestration run worker:validation
npm --prefix agent-orchestration run worker:report-validator
npm --prefix agent-orchestration run worker:reviewer
```

These entrypoints preserve queue identity but exit with
`role activities not implemented in TA004` instead of registering fake Activities.

### Start / query / cancel stub workflow

```bash
npm --prefix agent-orchestration run workflow:start -- \
  --repository-key demo-repo \
  --task-key demo-task \
  --base-revision aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa \
  --request-correlation-id 01234567-89ab-4cde-8901-23456789abcd \
  --orchestration-policy-version 1.0.0 \
  --policy-version 1.0.0

npm --prefix agent-orchestration run workflow:query -- \
  lewo:v1:demo-repo:demo-task getRunStatus

npm --prefix agent-orchestration run workflow:cancel -- \
  lewo:v1:demo-repo:demo-task
```

Trusted Client computes `workflowId = lewo:v1:<repositoryKey>:<taskKey>`.
`ExecutionScopeKey` is derived from namespace + workflowId + requestCorrelationId
and is **not** a start input field. Numeric budgets are not CLI flags.

Ordinary `workflow:start` uses Temporal SDK `@temporalio/client@1.21.1` spelling:

- `workflowIdConflictPolicy: "FAIL"` — second start while running is rejected
- `workflowIdReusePolicy: "REJECT_DUPLICATE"` — start after a closed/terminal
  execution is rejected (ordinary start is **not** `authorizeRerun`)

Supported `policyVersion` / AgentPolicyVersion is `1.0.0` (committed `.agent`
package). Unknown versions raise typed `StartRejectionError` with
`StartRejectionCode.unknown_agent_policy_version` **before** any Temporal start
RPC. Orchestration policy version remains a separate check
(`unknown_orchestration_policy_version`).

`authorizeRerun` remains planned: new UUIDv4 `requestCorrelationId`, auditable
Client path, new Temporal Run ID. It is **not** implemented in TA004.

### TA004 stub behavior

`RunTaskWorkflow` remains in `STARTED` with zero attempts and no authoritative
artifacts until `requestCancellation`, then terminates as typed `CancelledResult`.
It does **not** emit `ready_for_commit`, fake reports, or fake `ArtifactBinding`s.

## SDK / hashing pins

| Package | Pin |
|---------|-----|
| `@temporalio/*` | exact `1.21.1` |
| `@noble/hashes` | exact `1.8.0` (Workflow-safe SHA-256 for ExecutionScopeKey) |

### SDK pin invariant

All direct `@temporalio/*` dependencies must share one exact version (`1.21.1` for
TA002/TA003/TA004). Range operators (`^`, `~`, `>`, `*`, `latest`, …) are rejected by
`scripts/verify-temporal-sdk-pins.cjs`.

## What comes next

| Task | Scope |
|------|--------|
| TA005 | Integration / replay suite |
| TA006 | Runtime report validation |
| TA007 | Workspace + ArtifactStore + snapshots |
| TA008 | Codex / model integration |
| TA013 | Production self-hosting (Ansible), not this local Compose |

Architecture authority remains in `specs/002-agent-orchestration/` (spec, plan,
research, ADR-0001). This README does not redefine those decisions.
