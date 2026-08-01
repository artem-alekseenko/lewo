# `@lewo/agent-orchestration`

Developer-platform Temporal orchestration package for the Learning Words agent
workflow. This is **not** a product backend module and must stay outside the Rust
product domain and feature `001-language-profile-onboarding`.

## Current status (TA002)

TA002 provides workspace/bootstrap only:

- private npm package with its own `package-lock.json`
- pinned Temporal TypeScript SDK (`@temporalio/*` at exact `1.21.1`)
- TypeScript 6 compile/typecheck toolchain
- SDK pin verifier (`npm run verify:sdk-pins`)

TA002 does **not** start Temporal Server, Workers, Workflows, or Activities.

## Requirements

| Tool | Baseline |
|------|----------|
| Node.js | `24.18.0` (Node 24 line; see `.nvmrc`) |
| npm | `11.16.0` |
| TypeScript | `6.0.3` (local `devDependency`) |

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

## Validation

Temporal Server is **not** required for TA002 validation.

```bash
npm --prefix agent-orchestration run check
```

`check` runs:

1. `verify:sdk-pins` — exact, uniform `@temporalio/*` pins at `1.21.1`; rejects the deprecated `temporalio` meta-package and range specifiers
2. `typecheck` — `tsc --noEmit` using the package-local TypeScript
3. `build` — emit to `dist/`

Individual scripts:

```bash
npm --prefix agent-orchestration run verify:sdk-pins
npm --prefix agent-orchestration run typecheck
npm --prefix agent-orchestration run build
```

## SDK pin invariant

All direct `@temporalio/*` dependencies must share one exact version (`1.21.1` for
TA002). Range operators (`^`, `~`, `>`, `*`, `latest`, …) are rejected by
`scripts/verify-temporal-sdk-pins.cjs`.

## What comes next

| Task | Scope |
|------|--------|
| TA003 | Local Temporal stack (Compose / samples-server based) |
| TA004 | Actual `RunTaskWorkflow` and Worker entrypoints |
| TA005 | Integration / replay suite |
| TA008 | Codex / model integration |

Architecture authority remains in `specs/002-agent-orchestration/` (spec, plan,
research, ADR-0001). This README does not redefine those decisions.
