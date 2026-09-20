# TA029 — Model Runtime Profiles, Cursor/Codex Backends, Provenance

**Status:** accepted.

This is the TA029 acceptance snapshot. Product T100 and model-profile claims
below are historical; current product authority is the committed baseline and
current runtime models are reported by `development:runtime:status`.

TA014–TA027 remain **accepted**. TA028 is **accepted**. TA029 is **accepted**.
At TA029 acceptance, product T100 was not to be accepted or used to advance
the baseline.

## Concepts

| Concept | Meaning |
| --- | --- |
| role | `executor` \| `reviewer` |
| backend | `codex` \| `cursor` (peers; Cursor is not `provider=xai`) |
| model | backend-specific logical identifier |
| reasoningEffort | backend/model-compatible effort |

Grok 4.6 reviewer uses **Cursor**, not direct xAI. Target after human `init`:

- reviewer: `cursor` / `grok-4.6` / `high` → `--model cursor-grok-4.6-high`
- executor (proven at TA029 acceptance): `codex` / `gpt-5.6-terra` / `high`

## Operator interface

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

`show` is read-only and works when the profile is absent (legacy/unproven
fields only). `init` writes the complete profile once after validating both
roles. Role-specific `set` updates an existing complete profile only.
`init`/`set` refuse while development runtime is live and never auto-restart.
Corrupt profiles are not overwritten. Capability is proven **before** persist.
Profile contains no credentials.

Model change sequence: runtime stopped → init/set → new identity →
`development:runtime` → `development:preflight` → campaign.

## Safety

- Reviewer Cursor argv stays `--print --mode ask`. `--force`/`--yolo`/web/browser/MCP
  flags are forbidden. Ask mode is documented read-only exploration; it is
  **not** the filesystem security proof. `--print` is powerful automation.
  `--workspace` selects the project root. `--trust` is workspace-trust handling.
- Filesystem confinement is the LEWO bubblewrap reviewer sandbox, required in
  **development** as well as production when backend=cursor: reviewer view RO,
  output dir RW, sealed Cursor auth surface, no repository/HOME/storage-root
  mount. Fail closed if bubblewrap is unavailable.
- Preflight `modelInference = not_invoked` (catalog/help only).
- Observed model/effort is never taken from model stdout/stderr.
- Historical audit binds Codex sessions only inside physical execution windows.
  Post-commit session proximity is not task identity. `--task-key` audits any
  canonical task via durable provenance; T100–T104 are only the no-argument
  forensic default. Missing post-TA029 provenance authority fails closed
  before provider spawn.
- Capability discovery probes only backends selected by the trusted profile.
- Cursor permission deny owns model-tool denial (Shell/Write/WebFetch/MCP/
  credential Read). Bubblewrap owns outer filesystem. Ask mode is
  defense-in-depth. Provider transport network ≠ model WebFetch.
- Product snapshot pathnames are untrusted provider-control material.
  Nested Cursor AGENTS/rules/skills/MCP discovery means a `subject/` prefix
  alone is insufficient. The reviewer sees a trusted passive projection
  (`subject-index.json` + opaque `subject-data/` objects). Original product
  rules/config/instructions remain reviewable DATA. No product-controlled
  path becomes Cursor configuration authority. Installed CLI does not
  document `--disable-project-configs`.
- Per-physical-invocation provenance includes failed/timeout/cancelled
  reviewer attempts. Duplicate-spawn prevention remains owned by the
  established physical-attempt journal, not the provenance store.
- Real Cursor sandbox capability (version/status/models) is proven without
  inference before a Cursor reviewer Worker is considered capable.

## Coverage map

| # | Invariant | Test |
| --- | --- | --- |
| 1 | Exact profile decode | `ta029-unit` decode |
| 2 | Unknown keys fail closed | `ta029-unit` decode |
| 3 | Invalid backend/model/effort fail closed | `ta029-unit` decode |
| 4 | Deterministic digest | `ta029-unit` digest |
| 5 | Atomic write | `ta029-unit` persist |
| 6 | Corrupt not overwritten | `ta029-unit` persist |
| 7 | Set refused while runtime live | `ta029-unit` operator |
| 8 | Show has no credentials | `ta029-unit` operator |
| 9 | Reviewer cursor/grok-4.6/high → catalog pin | `ta029-unit` invocation |
| 10 | No xAI direct path | `ta029-unit` invocation |
| 11–12 | Reviewer read-only argv; no write/web flags | `ta029-unit` invocation |
| 13 | Catalog parse fail-closed | `ta029-unit` capability |
| 14 | Unavailable grok rejects | `ta029-unit` capability |
| 15 | Unprovable high rejects explicit-high | `ta029-unit` capability |
| 16 | Zero model inference | `ta029-unit` + `ta027` 17b |
| 17 | Runtime status exposes models | `ta029-unit` status |
| 18 | Identity changes on backend/model/effort | `ta029-unit` identity |
| 19 | Auth rotation does not change identity | `ta029-unit` identity |
| 20 | Codex remains supported | `ta029-unit` Codex |
| 21 | Executor can select Cursor | `ta029-unit` schema |
| 22 | RunReviewer rejects injected model authority | `ta029-unit` decoder |
| 23 | Continue-As-New identity frozen (digest in TA026 identity) | `ta029-unit` + `ta026` CAN |
| 24–25 | Historical requested vs observed; unproven stays unproven | `ta029-unit` audit |
| 26 | TA020/TA023/TA026/TA027 remain green | existing suites |
| 28 | Cursor reviewer local-development confinement semantic probe | `ta029-unit` confinement |
| 29 | Reviewer-view read succeeds | `ta029-unit` confinement |
| 30 | Reviewer-view write fails | `ta029-unit` confinement |
| 31 | Output-dir write succeeds | `ta029-unit` confinement |
| 32 | Repository outside-view read fails | `ta029-unit` confinement |
| 33 | Arbitrary HOME read fails | `ta029-unit` confinement |
| 34 | Storage-root read fails | `ta029-unit` confinement |
| 35 | Secret/sensitive file read fails | `ta029-unit` confinement |
| 36 | Cursor reviewer fails closed if sandbox unavailable | `ta029-unit` confinement |
| 37 | Absent profile show is read-only legacy/unproven | `ta029-unit` operator |
| 38 | Absent profile role-specific set refuses | `ta029-unit` operator |
| 39 | Explicit init requires all six role fields | `ta029-unit` operator |
| 40 | Init validates before persistence | `ta029-unit` operator |
| 41 | Set validates before persistence | `ta029-unit` operator |
| 42 | Failed set preserves prior bytes/digest | `ta029-unit` operator |
| 43 | Failed init leaves profile absent | `ta029-unit` operator |
| 44 | No BOOTSTRAP_EXECUTOR / implicit other-role authority | `ta029-unit` operator |
| 45 | Historical audit does not use post-commit session correlation | `ta029-unit` audit |
| 46 | Historical session-to-task mapping uses physical execution window | `ta029-unit` audit |
| 47 | Immediate-next-task session cannot be attributed to previous task | `ta029-unit` audit |
| 48 | Model response text cannot self-prove model | `ta029-unit` provenance |
| 49 | Model response text cannot self-prove effort/session id | `ta029-unit` provenance |
| 50 | Both Cursor roles do not probe Codex | `ta029-unit` discovery |
| 51 | Both Codex roles do not probe Cursor | `ta029-unit` discovery |
| 52 | Mixed roles probe exactly both required backends | `ta029-unit` discovery |
| 53 | `--task-key t123` parses as a valid canonical future task | `ta029-unit` audit |
| 54 | Invalid/malformed audit task key rejects fail-closed | `ta029-unit` audit |
| 55 | Synthetic persisted T123 executor provenance is returned | `ta029-unit` audit |
| 56 | Synthetic persisted T123 reviewer provenance is returned | `ta029-unit` audit |
| 57 | T123 with no provenance yields explicit unproven, not empty success | `ta029-unit` audit |
| 58 | No-argument historical audit still defaults to T100–T104 | `ta029-unit` audit |
| 59 | Future T123 never uses T100–T104 Git/session proximity | `ta029-unit` audit |
| 60 | Missing profile digest => provider spawn count 0 | `ta029-unit` provenance |
| 61 | Missing requested model => provider spawn count 0 | `ta029-unit` provenance |
| 62 | Missing effort => provider spawn count 0 | `ta029-unit` provenance |
| 63 | Missing invocation pin => provider spawn count 0 | `ta029-unit` provenance |
| 64 | Malformed digest => provider spawn count 0 | `ta029-unit` provenance |
| 65 | Complete provenance authority => exactly one physical spawn | `ta029-unit` provenance |
| 66 | Provenance persist failure prevents trusted settlement | `ta029-unit` provenance |
| 67 | Identical provenance retry is idempotent | `ta029-unit` provenance |
| 68 | Conflicting provenance retry fails closed | `ta029-unit` provenance |
| 69 | Sealed Cursor config matches current required schema | `ta029-unit` cursor |
| 70 | Sealed permissions deny Shell | `ta029-unit` cursor |
| 71 | Sealed permissions deny Write | `ta029-unit` cursor |
| 72 | Sealed permissions deny WebFetch | `ta029-unit` cursor |
| 73 | Sealed permissions deny MCP | `ta029-unit` cursor |
| 74 | Sealed permissions deny auth-file Read | `ta029-unit` cursor |
| 75 | Host auth symlink rejected | `ta029-unit` cursor |
| 76 | Non-regular auth rejected | `ta029-unit` cursor |
| 77 | Unsafe credential mode rejected | `ta029-unit` cursor |
| 78 | Nested AGENTS.md cannot become Cursor auto-discovery paths | `ta029-unit` cursor |
| 79 | Nested rules/skills/MCP/config cannot become Cursor auto-discovery paths | `ta029-unit` cursor |
| 80 | Exact original bytes remain review DATA; sealed config/instruction have no canaries | `ta029-unit` cursor |
| 81 | Sibling executable-directory secret not readable | `ta029-unit` cursor |
| 82 | Sandboxed fake Cursor status/models capability path works | `ta029-unit` cursor |
| 83 | Sandboxed unavailable/unauthenticated Cursor fails closed | `ta029-unit` cursor |
| 84 | Requested Grok catalog pin must be visible inside sandbox | `ta029-unit` cursor |
| 85 | Reviewer exit 0 persists completed provenance then continues | `ta029-unit` reviewer-process |
| 86 | Reviewer non-zero persists failed provenance; no trusted review | `ta029-unit` reviewer-process |
| 87 | Reviewer timeout persists timeout provenance; no trusted review | `ta029-unit` reviewer-process |
| 88 | Reviewer cancellation persists cancelled provenance; no trusted review | `ta029-unit` reviewer-process |
| 89 | Reviewer spawn_error persists failed provenance; no child; no trusted review | `ta029-unit` reviewer-process |
| 90 | Provenance persist failure after settlement refuses trusted review | `ta029-unit` reviewer-process |
| 91 | Executor same-input retry after physical attempt: spawn remains 1 (attempt journal) | `ta029-unit` composition |
| 92 | Reviewer same-input retry after physical attempt: spawn remains 1 (attempt journal) | `ta029-unit` composition |
| 93 | Provenance same-byte persist is idempotent independently of spawn locks | `ta029-unit` composition |
| 94 | Conflicting provenance bytes fail closed independently of spawn locks | `ta029-unit` composition |
