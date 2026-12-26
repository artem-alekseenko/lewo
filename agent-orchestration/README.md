# `@lewo/agent-orchestration`

Local Temporal orchestrator that builds planned features task by task: executor, trusted validation, independent review, commit. It is a
developer tool and not part of the product.

What it guarantees is written in [the development process specification](../docs/specification/development-process.md) (`DEV`). When to
use it, task size and choice of models are in [`AGENTS.md`](../AGENTS.md). This file describes setup, commands and settings.

## Setup

| Tool | Version |
|---|---|
| Node.js | `>=26 <27`, the exact version is in the root `.nvmrc` |
| Docker Engine with Compose v2 | for the local Temporal |
| `temporal` CLI | used by `development:go` to cancel a campaign that started from a wrong commit |
| `bwrap`, `socat` | for the sandboxes of the model commands (`sudo apt install bubblewrap socat`) |
| `codex`, `agent` or `claude` | the model commands that the profile selects, signed in |

```bash
npm ci --prefix agent-orchestration
npm --prefix agent-orchestration run hooks:install   # commit message hook
```

All `@temporalio/*` packages have one exact version; `verify:sdk-pins` checks it.

## Run a campaign

From the feature branch, with a clean tree and `specs/<branch>/tasks.md` committed:

```bash
npm --prefix agent-orchestration run temporal:up
npm --prefix agent-orchestration run -s development:go -- <feature-branch>
npm --prefix agent-orchestration run -s development:watch -- <workflowId>
```

`development:go` sets `LEWO_COMMIT_TARGET_REF=refs/heads/<branch>` for the runtime and the commands, prints the model profile, warns about
long tasks, restarts a stale runtime in the background (log in `$LEWO_STORAGE_ROOT/runtime/`), runs the preflight and starts the campaign.
It adopts `development-baseline.json` when that file names completed tasks. Flags after the branch go to the preflight and the start:

| Flag | Effect |
|---|---|
| `--max-tasks-per-run N` | pause after N tasks |
| `--max-phases-per-run N` | run N phases before a pause; the default is one |
| `--max-provider-invocations N` | budget of model calls |
| `--budget-stop-threshold-percent P` | part of the budget at which the campaign pauses, 80 by default |

`development:watch` exits 0 when the campaign closes and 2 when it pauses.

```bash
npm --prefix agent-orchestration run development:pause  -- --workflow-id <id>
npm --prefix agent-orchestration run development:resume -- --workflow-id <id>
npm --prefix agent-orchestration run development:query  -- <id>
npm --prefix agent-orchestration run development:result -- <id>
npm --prefix agent-orchestration run development:budget -- show --workflow-id <id>
npm --prefix agent-orchestration run development:budget -- set-policy --workflow-id <id> --max-provider-invocations 200
```

The same start without the script:

```bash
npm --prefix agent-orchestration run development:start -- \
  --repository-key lewo \
  --plan-source-revision "$(git rev-parse HEAD)" \
  --source-plan-locator specs/<feature>/tasks.md \
  --orchestration-policy-version 2.0.0 \
  --policy-version 1.0.0
```

`development:adopt` takes also `--baseline-source-locator specs/<feature>/development-baseline.json`; `development:preflight` takes the
plan flags and starts nothing. Do not restart the runtime on changed orchestrator code while a campaign is open: the campaign closes at its
next task.

### Checks of a task

A task declares its checks in its text, for example `(validation: ao-test-unit)`,
`(validation: cargo-package-test:account_policy:isolated_document_origin)` or `(validation: cargo-test:<target>[:<filter>])` for the package
`lewo_tests`. `(cargo-prefetch: name@version …)` downloads exact crates before the first model call. The grammar is in
`src/workspace/task-named-commands-authority.ts`, the commands and the checks selected from changed paths in `src/validation/gates.ts`.

## Runtime

```bash
npm --prefix agent-orchestration run development:runtime          # Temporal and all required Workers, foreground
npm --prefix agent-orchestration run development:runtime:status
npm --prefix agent-orchestration run development:runtime:down     # stops Workers and Temporal, keeps the volume
```

| Role | Task queue |
|---|---|
| orchestration | `agent-orchestration` |
| workspace | `agent-workspace` |
| executor | `agent-executor` |
| validation | `agent-validation` |
| report-validator | `agent-report-validator` |
| reviewer | `agent-reviewer` |
| commit | `agent-commit` |
| publisher, only with `-- --with-publisher` | `agent-publisher` |

`worker:<role>` starts one Worker for debugging.

Temporal alone: `temporal:up`, `temporal:down` (keeps the state), `temporal:status`, `temporal:verify`, `temporal:config` and
`temporal:reset` (**deletes** the state and starts empty). The API is on `127.0.0.1:7233`, the interface on `http://localhost:8233`. A
volume of the same name that Compose did not create is refused. If the ports are taken, the command fails and does not choose others.

## Models

```bash
npm --prefix agent-orchestration run development:models -- show
npm --prefix agent-orchestration run development:models -- set \
  --role reviewer --backend codex --model <model> --reasoning-effort high
npm --prefix agent-orchestration run development:models -- audit --task-key <task>
```

`init` writes a first profile and takes `--executor-…` and `--reviewer-…` flags for all six fields. Stop the runtime before `init` or
`set`.

| Backend | Command | Notes |
|---|---|---|
| `codex` | `codex exec` | the reviewer uses a sealed permission profile without network and search |
| `cursor` | `agent` | also Grok Build when `agent` is its CLI; the reviewer runs inside bubblewrap |
| `claude` | `claude -p` | allowed models are listed in the code; the executor runs Bash only in the Claude sandbox without network; the reviewer has only Read, Glob and Grep |

Claude uses the login of `~/.claude` in place, or `ANTHROPIC_API_KEY` or `CLAUDE_CODE_OAUTH_TOKEN`. A copied or read-only login directory
would lose the refreshed token. A paid check of this backend: `npm run build && node scripts/claude-backend-smoke.cjs`.

`--max-total-tokens` is refused for these backends, because an interrupted call may not report its usage.

## Settings

The commands fill in missing values for local work; a set variable always wins.

| Variable | Default |
|---|---|
| `TEMPORAL_ADDRESS`, `TEMPORAL_NAMESPACE` | `127.0.0.1:7233`, `lewo-agent-dev` |
| `LEWO_REPOSITORY_KEY`, `LEWO_REPOSITORY_ROOT` | `lewo`, the top directory of the Git checkout |
| `LEWO_STORAGE_ROOT` | `~/.local/share/lewo-agent-orchestration` |
| `LEWO_COMMIT_TARGET_REF` | `refs/heads/main`; `development:go` sets the feature branch |
| `LEWO_COMMIT_AUTHOR_NAME`, `LEWO_COMMIT_AUTHOR_EMAIL` | `LEWO Local Agent`, `agent@lewo.local` |
| `LEWO_EXECUTOR_TIMEOUT_MS`, `LEWO_REVIEWER_TIMEOUT_MS`, `LEWO_VALIDATION_TIMEOUT_MS` | 60, 30 and 15 minutes |

`LEWO_RUNTIME_MODE=production` and the `LEWO_CAP_*` roots remain in the configuration code, but no server deployment exists.

## Local data

```text
$LEWO_STORAGE_ROOT/
  cap/                    artifacts, workspaces, snapshots, idempotency records
  runtime/                runtime logs and state
  runs/                   data of older runs
  followups/<feature>.md  review findings that did not block
  incidents/              records of orchestrator problems
  model-runtime-profile/  the model profile
```

Nothing removes old artifacts by itself. To clear all campaign data:

```bash
npm --prefix agent-orchestration run -s development:reset                      # prints the list and its digest
npm --prefix agent-orchestration run -s development:reset -- --apply <digest>  # deletes exactly that list
```

Temporal must be up and the Workers stopped. Follow-ups, incidents, the model profile and the reviewer logins stay.

## One task without a campaign

`workflow:start`, `workflow:query`, `workflow:cancel`, `workflow:rerun` and `workflow:commit` work with a single task run;
`report:validate` checks a stored report. Each command prints its flags when they are wrong.

`development:publish -- --source-workflow-id <id>` pushes the result of a completed campaign and needs the publisher Worker with its
`LEWO_PUBLICATION_*` settings (`src/publication/config.ts`).

## Tests

```bash
npm --prefix agent-orchestration run test:unit
npm --prefix agent-orchestration run test:integration   # starts its own Temporal test server
npm --prefix agent-orchestration run check              # everything
```
