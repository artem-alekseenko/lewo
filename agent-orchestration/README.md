# `@lewo/agent-orchestration`

Developer-platform Temporal orchestration package for the Learning Words agent
workflow. This is **not** a product backend module and must stay outside the Rust
product domain and feature `001-language-profile-onboarding`.

## Current status (TA003)

TA003 provides a **local development** Temporal stack on top of the TA002
TypeScript bootstrap:

- private npm package with its own `package-lock.json`
- pinned Temporal TypeScript SDK (`@temporalio/*` at exact `1.21.1`)
- TypeScript 6 compile/typecheck toolchain
- SDK pin verifier (`npm run verify:sdk-pins`)
- local Temporal Server + bundled Temporal UI via Docker Compose
- deterministic `up` / `down` / `reset` / `status` / `verify` lifecycle commands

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

TA003 does **not** implement Workers, Workflows, Activities, task queues, or
Codex/OpenAI integration. Those begin at TA004.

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

## TypeScript validation (no Temporal runtime required)

```bash
npm --prefix agent-orchestration run check
```

`check` runs:

1. `verify:sdk-pins` — exact, uniform `@temporalio/*` pins at `1.21.1`; rejects the deprecated `temporalio` meta-package and range specifiers
2. `typecheck` — `tsc --noEmit` using the package-local TypeScript
3. `build` — emit to `dist/`

Runtime Compose availability is intentionally **not** part of `check`.

## Local Temporal stack (TA003)

Canonical Compose file: `agent-orchestration/compose.yaml`
Compose project name: `lewo-agent-orchestration`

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

# Destroy local Temporal state, then start a fresh healthy stack
npm --prefix agent-orchestration run temporal:reset
```

If host ports `7233` or `8233` are already occupied by a non-Compose process, the
lifecycle commands fail closed instead of silently changing the canonical ports.

Host convenience `temporal server start-dev` remains allowed for individuals, but
the committed Compose file is the repository-canonical local topology.

## SDK pin invariant

All direct `@temporalio/*` dependencies must share one exact version (`1.21.1` for
TA002/TA003). Range operators (`^`, `~`, `>`, `*`, `latest`, …) are rejected by
`scripts/verify-temporal-sdk-pins.cjs`.

## What comes next

| Task | Scope |
|------|--------|
| TA004 | Actual `RunTaskWorkflow` and Worker entrypoints |
| TA005 | Integration / replay suite |
| TA008 | Codex / model integration |
| TA013 | Production self-hosting (Ansible), not this local Compose |

Architecture authority remains in `specs/002-agent-orchestration/` (spec, plan,
research, ADR-0001). This README does not redefine those decisions.
