# TA018 Coverage — Optional Remote Publication

**Status:** TA018 accepted.

TA014–TA017 remain accepted. Local DevelopmentRun completion is authoritative.
Remote publication is an optional post-completion capability.

## Architecture boundary

```text
Temporal execution metadata
  workflowId canonical
  exact closed runId
  workflowType == DevelopmentRunWorkflow
  taskQueue == agent-orchestration
        |
        v
exact-key completed DevelopmentRunResult
        |
        v
executionBaseRevision == last committedRevision
        |
        v
RemotePublicationWorkflow
  -> agent-publisher Activities
  -> remote Git push
  -> optional GitHub PR
```

Publication is **not** part of `DevelopmentRunWorkflow`, Continue-As-New, or
`DevelopmentRunCheckpoint`. Ordinary campaigns complete without publisher Worker,
network, Git credentials, or GitHub credentials.

Trusted Client does **not** accept a source merely because it has a
DevelopmentRun-shaped Workflow ID and a compatible result payload. Publication
authority requires trusted Temporal execution provenance (Workflow Type +
orchestration task queue) on the exact closed Run, then completed result
semantics. Temporal Run ID is observational binding only — not domain authority.
RemotePublicationWorkflow / Activities re-check canonical source Workflow ID as
defense in depth; they cannot independently prove source Workflow Type from input.

## Scenario matrix

| # | Scenario | Coverage |
|---|----------|----------|
| 1–5 | Architecture regression (no auto-publish; no checkpoint publication state; TA014–TA017 green) | unit + integration + prior suites |
| 6–14 | Source authority (completed only; exact revision; CLI cannot override) | unit decode/CLI + service |
| 15–21 | Destination authority (CLI cannot override refs/URL/GitHub/PR/creds; config drift) | unit |
| 22–34 | Push behavior (local-ref proof; create/recover/FF/NFF; no force; no local mutation) | unit |
| 35–39 | Push crash recovery / ambiguous / conflict | unit |
| 40–50 | GitHub PR create/recover/crash/ambiguity; deterministic metadata; no merge/delete | unit |
| 51–64 | Secret containment / ambient credential strip / strict host key | unit + integration history |
| 65–69 | Non-cancellable settlement; exact-key decoders; duplicate fail-closed | workflow + integration |
| 70–75 | Replay fixture + corpus + actual `npm run check` (Node `>=26.5.0 <27`) | replay + check exit 0 |
| C1 | No public Client `publicationMode` override; mode from trusted env only | unit (`TA018 Client publicationMode authority`) |
| C2 | CLI rejects `--publication-mode` | unit |
| C3 | RUNNING source rejects immediately; publication Workflow count unchanged | integration Client gate (open status before type) |
| C4 | Result-semantics matrix on provenance-correct `DevelopmentRunWorkflow` type + orchestration queue: ready_for_explicit_commit / blocked / failed / cancelled / cancelled-after-commit rejected | integration Client gate |
| C5 | Malformed source result + missing source rejected; no publication start | integration Client gate |
| C6 | Canonical DevelopmentRun source Workflow ID proof (allow + mismatch + forged ID) | unit service + integration Client |
| C7 | Production config cannot set `LEWO_PUBLICATION_GITHUB_API_BASE_URL` (incl. `http://127.0.0.1`) | unit |
| C8 | Canonical production GitHub API endpoint `https://api.github.com`; fake HTTP only via test DI | unit + fixtures |
| C9 | Provider endpoint drift after authority bind fails before bearer-token request | unit |
| C10 | PR create exact/empty/malformed/wrong head SHA proof + re-observe / conflict / ambiguous | unit |
| C11 | Secret runtime path/mode/symlink validation; ownership via DAC (`lewo-publisher`) not runtime uid | unit + capability_matrix.yml |
| C12 | Source Temporal Workflow Type provenance (`describe().type` == `DevelopmentRunWorkflow`) | unit helper + integration |
| C13 | Security: `Ta018SeedDevelopmentRunResultWorkflow` under canonical DevelopmentRun ID + valid completed payload → `publication_source_not_completed` (wrong type); RemotePublicationWorkflow count unchanged | integration (mandatory) |
| C14 | Trusted orchestration task queue provenance (`describe().taskQueue` == `agent-orchestration`); correct type + wrong queue rejected | unit + integration |
| C15 | Exact closed Run binding remains separate from Workflow Type provenance (`describe().runId` bound before `result()`) | unit mock Client + integration |
| C16 | Positive Client gate uses Temporal Workflow Type `DevelopmentRunWorkflow` (test harness stub under production type name on orchestration queue — provenance evidence, not full TA017 campaign behavioral evidence) | integration |

## Modules

| Piece | Path |
|-------|------|
| Contracts | `src/contracts/publication.ts` |
| Workflow | `src/workflows/remote-publication.ts` |
| Worker | `worker:publisher` / `agent-publisher` |
| Module | `src/publication/` |
| Client | `src/client/start-publication.ts` |
| CLI | `development:publish` |
| Coverage | this file |
| Replay | `test/fixtures/replay/remote-publication-ta018-happy.history.json` |

## Secret authority split

| Layer | What it enforces |
|-------|------------------|
| Runtime (`secret-files.ts`) | Absolute path, parent realpath, O_NOFOLLOW, regular file, mode policy, non-empty content |
| Deployment/DAC | Unix-role ownership (e.g. `idempotency.publisher` → `lewo-publisher` in capability matrix). Production publisher credential file ownership follows the deferred publisher deployment model. Runtime intentionally does **not** claim uid ownership checks (aligned with Temporal TLS secret loading). |

## Intentional limitations

- No remote merge / auto-merge / branch deletion / review approval
- No automatic publication on campaign completion or Continue-As-New
- No production VPS/Ansible publisher deployment in this pass (local-first v1)
- No production env authority to redirect GitHub API base URL (canonical `https://api.github.com` only)
