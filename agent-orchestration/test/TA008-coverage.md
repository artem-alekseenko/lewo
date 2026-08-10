# TA008 coverage matrix

**Feature**: `002-agent-orchestration`  
**Phase**: TA008 — Agent Executor  
**Status**: Accepted

Executable gates against the TA008 production SUT (`AgentExecutor` codex|cursor,
`runExecutor` on `agent-executor`, execution-scoped idempotency + atomic attempt
claim, reserved per-attempt outcome leaf, bounded process capture without raw
stream text, ArtifactStore result publication).

| # | Scenario | Status | Location |
|---|----------|--------|----------|
| 1 | Closed `codex \| cursor` backend selection | **executable** | `ta008-executor.test.ts` |
| 2 | Invalid backend/config fails closed | **executable** | `ta008-executor.test.ts` |
| 3 | Provider command/args without shell execution | **executable** | `ta008-executor.test.ts` |
| 4 | Exact WorkspaceRef → TA007 owned worktree | **executable** | `ta008-executor.test.ts` |
| 5 | Wrong/cross-scope WorkspaceRef rejected before spawn | **executable** | `ta008-executor.test.ts` |
| 6 | One child invocation per physical attempt | **executable** | `ta008-executor.test.ts` |
| 7 | Success returns ArtifactBindings, never TreeRevision | **executable** | `ta008-executor.test.ts` |
| 8 | stdout/stderr bounds + truncation metadata (no raw text) | **executable** | `ta008-executor.test.ts` |
| 9 | Allowlisted credential values (e.g. `OPENAI_API_KEY`) never persist | **executable** | `ta008-executor.test.ts` |
| 10 | Timeout reaps parent **and** stubborn process-group descendant | **executable** | `ta008-executor.test.ts` |
| 11 | Temporal cancellation reaps parent **and** stubborn descendant | **executable** | `ta008-executor.test.ts` |
| 12 | Completed idempotency retry does not invoke provider | **executable** | `ta008-executor.test.ts` |
| 13 | Same executor key + different canonical input fails closed | **executable** | `ta008-executor.test.ts` |
| 14 | Claimed/uncertain retry does not silently duplicate spawn | **executable** | `ta008-executor.test.ts` |
| 15 | Executor Worker is Activity-only on `agent-executor` | **executable** | `ta008-executor.test.ts` |
| 16 | Non-executor role workers remain fail-fast / unchanged | **executable** | `ta008-executor.test.ts`, `ta007-temporal-activity.test.ts` |
| 17 | Cross-process atomic claim: exactly one winner / one loser | **executable** | `ta008-executor.test.ts` + `ta008-claim-race-worker.ts` |
| 18 | Reserved outcome leaf removed; absent from workspaceChange + TA007 measure | **executable** | `ta008-executor.test.ts` |
| 19 | Stale / other-render outcome cannot be published; reserved namespace left clean | **executable** | `ta008-executor.test.ts` |
| 20 | Pre-existing reserved outcome leaf fails closed before spawn | **executable** | `ta008-executor.test.ts` |
| 21 | Symlink outcome leaf rejected; outside target never published | **executable** | `ta008-executor.test.ts` |
| 22 | Non-zero exit + valid outcome is not `draft_ready`/`blocked` | **executable** | `ta008-executor.test.ts` |
| 23 | Exit 0 without current-attempt outcome fails closed | **executable** | `ta008-executor.test.ts` |
| 24 | Current + foreign reserved outcome fails closed; namespace cleaned | **executable** | `ta008-executor.test.ts` |

## What weaker tests do **not** prove

| Weaker observation | Stronger invariant (covered separately) |
|--------------------|-----------------------------------------|
| `Promise.all` claim attempts in one JS process | Cross-process / worker exclusive `O_CREAT\|O_EXCL` claim race (#17) |
| Promise rejected on timeout/cancel | Parent **and** SIGTERM-ignoring descendant are gone when settled (#10/#11) |
| Host secret `AWS_SECRET_ACCESS_KEY` absent from child | Allowlisted `OPENAI_API_KEY` value absent from results/artifacts (#9) |
| Outcome file readable after success | Reserved namespace clean; not in workspaceChange; not in TA007 measure (#18/#24) |
| Any syntactically valid outcome file | Non-zero / wrong-render / foreign reserved sibling cannot publish (#19/#22/#23/#24) |
| Fixed sleep after SIGKILL | Bounded poll until process group gone (or fail closed) (#10/#11) |

## Deferred (not TA008)

| Item | Owner |
|------|-------|
| Deterministic validation Worker | TA009 (see `TA009-coverage.md`) |
| Reviewer / model + pre-model wrapper | TA010 |
| Correction loop / `runCorrection` wiring | TA011 |
| CommitTaskWorkflow / automatic commits | TA012 |
| Ansible / TLS / mTLS / retention | TA013 |
| `authorizeRerun` Client path | **TA014** — see `TA014-coverage.md` |
| Automatic provider/model fallback | never (out of scope) |
| Plugin / multi-agent / benchmarking | never (out of scope) |
| Full `RunTaskWorkflow` executor pipeline wiring | later |
| Live Codex/Cursor model calls in `npm run check` | never (fakes only) |
| Container/sandbox host filesystem isolation | outside TA008 |

## Notes

- Provider CLI syntax documented from installed `codex-cli 0.146.0` and Cursor
  `agent` `2026.07.23-e383d2b` (`cursor` IDE binary is not used for execution).
- Physical attempt acquisition is an immutable exclusive claim file
  (`executor-attempt-claim/1`); completed `LocalIdempotencyStore` output remains
  authoritative for reuse. Claims are cleared only when the process definitely
  never spawned (`spawn_error` / pre-spawn failure).
- Agent outcome path is a trusted per-attempt worktree-root leaf
  (`.lewo-executor-outcome-v1-<logical>-<render>.json`). Before successful
  publication the entire reserved namespace
  (`.lewo-executor-outcome-v1-*.json`) must be clean. Not hidden via
  `.gitignore`.
- `measureWorkspaceRevision` / `measureTrustedTreeRevision` remain the authority
  for TreeRevision after blocked executor results (Workflow path; not altered
  by TA008).
- Event History replay fixtures are **not** regenerated; Workflow definitions
  unchanged.
