# TA027 — Trusted Validation Gate Authority

**Status:** accepted.

This matrix records the TA027 acceptance boundary. Its T099/T100 incident
state is historical, not the present product frontier; use the committed
`development-baseline.json` for current acceptance.

TA014–TA026 remain **accepted**. TA027 is a control-plane correction discovered
by the real T100 DevelopmentRun campaign. It does **not** accept product T100
and must not advance the product baseline beyond T099.

**Product state at TA027 acceptance:** T099 accepted; baseline T001–T099; T100 not accepted;
no T100 product commit.

## Live T100 incident (forensics)

| Item | Value |
| --- | --- |
| DevelopmentRun workflowId | `lewo:development:v1:lewo:d91f4a405a6a206c28a04e62e896f8a59b45b572803663ce46ea33d65d6819c2` |
| RunTask | `lewo:development-task:v1:lewo:d91f4a405a6a206c28a04e62e896f8a59b45b572803663ce46ea33d65d6819c2:t100` |
| firstExecutionRunId | `01a00a5b-ef28-72c8-8fd6-bf8fc07bbe2a` |
| ExecutionScopeKey | `FUJI7KQSNFJDD4M524CGP4IF3M5B2GBWHTRPV3AFDYR7GCOB5MIQ` |
| Terminal product result | `outcome=blocked` / `kind=correction_limit` / `attempts=3` / `workflowBlockCode=correction_limit_exceeded` |
| Parent pause | `pauseReason=run_task_blocked`; baselineCompletedCount=99; autonomousCompletedCount=0; commitWorkflowId=null |
| Product commit | none |
| Corrected tree paths (modeled) | `backend/crates/language_profile/src/infrastructure/repositories/outbox_repository.rs` + `backend/crates/lewo_tests/tests/profile_audit_outbox_t100.rs` |

### Campaign disposition

The blocked pre-TA027 T100 campaign is **forensic history** and must **not** be
resumed, adopted, or reused. TA027 does **not** retroactively make that
historical validation trusted; the old RunTask result remains
`correction_limit_exceeded`.

## Root cause

`task-named-commands/empty-v1` always returned `[]`, and `selectRequiredGates`
discarded `touchesRust` without selecting Cargo gates → only `git diff --check`.

## Accepted authority model

1. **Repository-bound family gates** — `GateSelectionInput.repositoryKey` is
   required (from Validation Worker configured authority). LEWO
   `backend/Cargo.toml` family commands are selected only when
   `repositoryKey === "lewo"` **and** `touchesLewoBackendRustFamily(paths)`.
2. **Narrow LEWO path surface** — `backend/**/*.rs`, `backend/**/Cargo.toml`,
   `backend/**/Cargo.lock`, root `rust-toolchain.toml`, and explicit backend
   rustfmt/clippy/toolchain configs. Outside-backend `*.rs` / other Cargo
   workspaces do **not** select LEWO backend gates.
3. **Sparse task authority** — `task-named-commands/lewo-sparse-v1` (t100 exact
   `profile_audit_outbox_t100` compile/clippy/live).
4. **Closed Cargo grammar** + `--manifest-path` nested workspace (no shell `cd`);
   absolute/traversal/symlink escape fails closed; no arbitrary shell/model argv.
5. **Evidence ownership** — validator gates → `ValidationResult.gates[]` →
   `ImplementationReport.commands[]`; executor history remains RV-TEST-009 only.
6. **Production observability** — `runDevelopmentAdoptPreflight` exposes T100
   sparse authority to the operator.
7. **Child env** — validation child environment does not gain arbitrary
   Docker/provider ambient variables.
8. **TA026 binding** — runtime identity binds all new/changed executable
   authority sources.

### Generic LEWO backend family gates

- `cargo fmt`
- `cargo check`
- workspace Clippy with `-D warnings`
- `architecture_` regression filter

### T100 exact trusted gates (sparse)

- `profile_audit_outbox_t100 --no-run`
- `profile_audit_outbox_t100` Clippy `-D warnings`
- `profile_audit_outbox_t100` live `-- --nocapture`

## Coverage map

| Requirement | Test surface |
| --- | --- |
| lewo + backend Rust → family | `ta027-unit` 1 |
| foreign repositoryKey → no LEWO family | `ta027-unit` 2 |
| outside-backend *.rs / other Cargo.toml | `ta027-unit` 3–4 |
| real T100 paths → 8 gates | `ta027-unit` 5 / L |
| ordinary backend task → family without t100 exact | `ta027-unit` 6 |
| non-Rust / unsupported / rejects | `ta027-unit` 7–12 |
| executor history non-authoritative | `ta027-unit` 13 / 13b |
| ValidationResult + ImplementationReport + digests | `ta027-unit` L / 14–16 |
| Lower-level TaskContext sparse authority (T100 + ordinary empty) | `ta027-unit` 17a |
| **Production** `runDevelopmentAdoptPreflight` live next-task named-commands + retained t100 sparse table | `ta027-unit` 17b |
| TA026 identity binds src authority | `ta027-unit` 18 |
| child env excludes credentials / DOCKER_HOST | `ta027-unit` 19 + `ta009-validation` |
| TA019 product frontier dynamic + canary | `ta019-unit` H |

## Acceptance evidence

### Correction pass #2 (acceptance candidate)

| Surface | Result |
| --- | --- |
| focused TA027 | 20/20 |
| focused TA019 H + TA020 GitBound/sparse | 7/7 |
| full unit | 1274/1274, 0 failures |
| integration | 118/118 |
| replay | 3/3 |
| typecheck | PASS |
| typecheck:types | PASS |
| build | PASS |
| SDK pins | PASS |
| `verify-agent-policies.py` | PASS |
| policy unittest | PASS |
| `git diff --check` | PASS |

### Correction pass #1 — PostgreSQL readiness (forensic)

Under child-equivalent environment:

```bash
env -i PATH="$PATH" HOME="$HOME" CI=1 GIT_TERMINAL_PROMPT=0
# DOCKER_HOST unset
```

`profile_migration_smoke` / `profile_postgres_` ⇒ **31 tests PASS**.

This proves accepted existing PostgreSQL/Testcontainers coverage can run under
the validation-child-equivalent environment. It is **not** execution of the
uncommitted T100 integration test.

## Explicit non-goals

- Do not implement, modify, accept, or commit product task T100.
- Do not resume the retired T100 campaign.
- Do not mark T100 accepted or advance baseline past T099.

| Field | Value |
| --- | --- |
| Status | accepted |
