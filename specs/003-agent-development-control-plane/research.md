# Research: Agent Development Control Plane

> Historical decision log, not a live runbook. T099/T100 and policy `1.1.0`
> refer to earlier acceptance points. Current new starts require `1.4.0`;
> see [the orchestrator README](../../agent-orchestration/README.md).

**Feature**: `003-agent-development-control-plane`
**Date**: 2026-08-10
**Status**: TA015–TA019 accepted
**Inputs**: Accepted `002` TA001–TA013 implementation; deferred `authorizeRerun`
(FR-ORCH-010); Speckit `tasks.md` usage; local-first product constraint;
post-baseline correction (definition bind, completion authority, TA016 close)

## 1. Why a new capability?

`RunTaskWorkflow` is intentionally a single-task execution unit with strong
provenance and isolation. Extending it with plan scheduling would:

- couple Event History of one task to campaign lifetime;
- blur executor/reviewer trust boundaries with orchestration advancement;
- make replay and retention harder to reason about.

A separate durable supervisor keeps `002` reusable across repositories while
`003` owns campaign semantics.

**Single-task atomicity (FR-DCP-009):** the campaign may inspect the whole bound
plan for context, but each Workflow Run still selects exactly one
`taskKey` + `definitionDigest`, runs one `RunTaskWorkflow`, settles one
`CommitTaskWorkflow`, and records one `TrustedTaskCompletion` before
Continue-As-New. There is no phase-level or batch execution authority. Context
from neighboring/future tasks does not authorize implementing them; previously
accepted code may change only when necessary and justified for the current task.
Broad regression gates are evidence for that one task, not multi-task completion.

## 2. Local-first vs VPS

Evidence from `002`:

- Local Compose Temporal stack already exists for development.
- TA013 Ansible/VPS material is production containment/lifecycle for an optional
  profile; live VPS apply has not been performed.
- RTO≤4h is a target until Temporal+mTLS recovery drill PASSes.

Decision: **local workstation is the primary product topology**. VPS remains
supported secondary deployment, not the conceptual center.

## 3. Why not another database?

Campaign needs:

- durable selection cursor and completion set;
- crash recovery;
- audit of advancement decisions.

Temporal Workflow state already provides durability and recovery for
orchestration. Canonical task definition bytes live in immutable Git at
`planSourceRevision`. A dedicated ledger/plan DB would add migrations, backup
coupling, and multi-user-platform gravity without a demonstrated invariant gap.

## 4. Task-plan authority and exact definition bind

Mutable working-tree `tasks.md` is a human/editor format and a **bind-time
source**, not live authority after bind.

v1 prefers **Git as immutable plan-source storage**:

```text
sourceRepositoryKey + planSourceRevision + sourcePlanLocator
  → resolve taskKey
  → canonical definition bytes
  → definitionDigest equality
  → execution authorization
```

Critical separation:

| Identity | Role |
|----------|------|
| `planSourceRevision` | Freezes definitions for the campaign |
| `executionBaseRevision` | Implementation workspace/base; may advance as commits land |

Do not invent a task-definition ArtifactStore while Git already provides content
addressing by commit. Future rebind/replan is an explicit operator action (not
designed in detail); v1 fails closed on definition drift.

Checkbox-only changes may be non-authoritative if canonicalization excludes
checkbox state.

### No `planId`

`planDigest` + Git source binding already identify the plan. A second `planId`
adds registry gravity without an invariant. Display labels later must not become
authority.

### TA015 Git + Speckit decisions (implementation complete; accepted)

1. **Bind API** requires exact full commit SHA (not tip abbreviation); tip may
   be resolved by the caller beforehand and frozen into `planSourceRevision`.
2. **Locator** is repo-relative, fail-closed against absolute/`..`/NUL/`:`/
   backslash; bytes read via `git cat-file` only.
3. **Speckit-first parser** recognizes LEWO Speckit task lines (see
   `001` phase files); invents no prose dependencies beyond `(depends:)`.
4. **Canonicalization** `task-definition/speckit-v1` excludes checkbox state.
5. **Compact bounds** sized for 001 (~332 tasks) with Temporal history headroom:
   512 / 64 / 256 KiB.
6. **Module placement** `agent-orchestration/src/plan/` keeps pure digest/
   eligibility separate from the trusted Git adapter; no executor/reviewer
   imports.
7. **No persistence** in TA015 — snapshot returned to trusted caller for TA016.

## 5. Completion causality and Run ID discipline

`ReadyForCommitResult` proves acceptance for commit, not campaign completion.
Only successful `CommitTaskWorkflow` (exact accepted TreeRevision) creates the
Git fact the autonomous loop must advance on.

Canonical `TrustedTaskCompletion` uses plan/task digests + accepted/committed
revisions + source RunTask Workflow ID + **source firstExecutionRunId** +
commit Workflow ID when required by existing `002` bindings.

Align with `002`:

- Current Temporal Run ID MUST NOT drive domain/orchestration decisions.
- Never fall back from canonical source-first-run identity to current Run ID.
- `commitRunId` / `completedAtUtc` are not eligibility authority (omit from
  canonical completion record).

## 6. Supervisor shape and TA016 simplification

v1 constraints: one campaign; sequential tasks; no leader election; pause on
blocked/failed/security failures.

**TA016** proves selection → definition proof → `RunTaskWorkflow` → typed
ReadyForCommit (or other terminal) → **Workflow closes**. It does **not** stay
open awaiting an independently launched CommitTaskWorkflow. That avoids a
temporary Signal/poll/ledger protocol that TA017 would immediately obsolete.

**TA017** adds supervisor-owned CommitTaskWorkflow + TrustedTaskCompletion +
next-task advancement + Continue-As-New between completed tasks.

**Irreversible commit settlement:** once ReadyForCommit is accepted and
autonomous CommitTask settlement begins, DevelopmentRunWorkflow awaits that
exact CommitTask inside a Temporal non-cancellable scope. Parent cancellation
is observed via `CancellationScope.cancelRequested` but cannot abandon
settlement. Success under cancellation yields `cancelled` / `kind: after_commit`
(TrustedTaskCompletion retained; no CAN). Typed commit failure under
cancellation still returns the causally validated commit failure.

**Replay:** TA017 Event History fixtures cover both sides of Continue-As-New
(`development-run-ta017-can-source` + `…-can-continuation`). TA016 Ready
fixture remains the pre-patch compatibility proof.

## 7. Workflow payload discipline

Carry `002` Event History discipline: digests, keys, edges, compact proofs —
not full task bodies. Human-readable definitions remain at the bound Git
revision. TA015 fails closed before start if the compact manifest cannot fit
safe Temporal payload/history limits. Continue-As-New carries compact checkpoint
only. TA017 derives explicit checkpoint / completed-result byte ceilings from
TA015 plan bounds plus worst-case `TrustedTaskCompletion` field widths and
proves capacity at **initial** DevelopmentRun start before prove/RunTask/Commit;
post-commit Continue-As-New size failure is treated as an impossible
orchestration invariant (fail closed; never truncate).

## 8. Consistency resolutions

| Tension | Resolution |
|---------|------------|
| TA013 docs said in-progress | Implementation accepted; live VPS/RTO evidence separate |
| Spec “no automatic commit” vs TA012 | `RunTaskWorkflow` still non-auto; TA012 explicit; supervisor auto-commit is TA017 |
| Deferred `authorizeRerun` | TA014 in `002` |
| VPS-centric ops vs local-first | Local primary; VPS secondary |
| Digest without definition bind | Required resolve+prove from `planSourceRevision` |
| TA016 `awaiting_manual_commit` | Removed; close at ReadyForCommit |
| `planId` dual identity | Removed from authoritative model |
| `commitRunId` / time as authority | Removed from canonical completion |
| Pre-control-plane progress vs empty campaign | TA019 explicit baseline artifact (not checkboxes / not fake TrustedTaskCompletion) |
| Blocked/failed closing long campaigns | TA019 resumable PAUSED; security/invariant failures stay terminal |

## 9. Complexity explicitly deferred

Not introduced in v1 design: accounts/tenants/RBAC/OAuth, web UI, REST control
API, Kubernetes, service discovery, extra queues, control-plane SQL/SQLite,
plan registry, completion repository, task-definition ArtifactStore, event bus,
Signals for manual commit, remote-Git as task/completion authority, parallel
scheduler, multi-campaign coordination service. Optional remote publication
(TA018) is a separate post-completion Workflow with its own credential boundary
and does not make remote Git authoritative for local campaigns. TA019 adds
operator pause/resume Signals on DevelopmentRun only (not manual-commit sync).


### TA020 notes (research.md)

**Status:** accepted.

- Production `TaskContextProvider` = Git-bound TA015 authority (`GitBoundTaskContextProvider`).
- Campaign RunTask child identity = `buildDevelopmentRunTaskWorkflowId` (replay-gated).
- `taskNamedCommands` authority source = `task-named-commands/lewo-sparse-v1` (TA027; superseded `empty-v1`).

### TA027 notes (research.md)

**Status:** accepted.

- Root cause of T100 `correction_limit`: empty-v1 + discarded `touchesRust` left trusted validation as only `git diff --check` while executor Cargo runs were unmatched RV-TEST-009 history.
- Fix: repository-bound LEWO family Cargo gates (`repositoryKey === "lewo"` + narrow `backend/` paths) + sparse taskNamedCommands; closed Cargo grammar with nested `--manifest-path`; validator-owned evidence.
- Do not resume the retired T100 campaign; do not accept product T100 in TA027; baseline remains through T099.
- Reviewer probe root = `reviewerProviderStateRoot/reviewer-runtime/…` (not OS tmp).
- Local runtime supervisor owns Temporal readiness + core Worker children with structured `LEWO_WORKER_READY` signals; Ctrl+C leaves Temporal running; `development:runtime:down` stops Workers and Temporal (volume preserved).
- Core campaign roles are an explicit set (not inferred by slicing); publisher is optional TA018 infrastructure.

### TA021 notes (research.md)

**Status:** accepted.

- Defect: preflight called `applyDevelopmentLocalDefaults`; adopt/campaign-plane CLI did not → `LEWO_REPOSITORY_KEY must be set` before Workflow start.
- Fix stays at the local/operator CLI composition boundary (not permissive production loaders).
- Shared helper inspects `LEWO_RUNTIME_MODE`: production untouched; development/absent apply non-secret defaults; secrets never synthesized.
- Regression matrix: absent defaults, preflight/adopt parity, explicit override, production fail-closed, no Workflow start on config failure, no `shell:true`.

### TA022 notes (research.md)

**Status:** accepted (after correction pass #1 and correction pass #2).

- Defect: first real T097 campaign — Codex wrote valid top-level `draft_ready`
  outcomes with string `requirementMapping` / `deviations`; production prompt
  showed empty arrays without element schemas; strict decoder rejected →
  `render_invalid` ×2 → `execution_draft_invalid`. Campaign paused
  (`run_task_failed_retryable`); no commit; history preserved.
- Fix: one shared protocol-description builder for executor + correction;
  complete nested shapes + populated example; keep decoder strict.
- Correction pass #1: first populated example contaminated every task with
  T097/migration/ADR content, taught `generator_command: "manual"` on a
  migration path, and showed mandatory `git diff --check` as `not_run`. Example
  is now taskKey-aware and policy-valid; parity tests decode the **extracted
  production prompt** example for multiple task keys.
- Diagnostics: closed `outcome_missing` | `malformed_json` | `schema_invalid`;
  persist attempt ids, class, byte length, SHA-256, optional closed decoder
  category only — never raw outcome/logs/secrets. Durable leaf uses
  `atomicPublishBytes` (same-byte reuse; conflict/corrupt fail-closed). Physical
  attempt claim still blocks re-spawn after crash before Activity idempotency
  commit, so conflicting re-persist is unreachable on the production path.
- Correction pass #2: prior read path collapsed `resolveContainedPath` failures
  into `null` (treated escape/corruption like absence). Fixed to
  `lookupContainedPath` — only true missing is absent; symlink/path integrity
  and unexpected I/O fail closed. Also removed concrete
  `npm --prefix agent-orchestration run test:unit` from the reusable protocol
  example in favor of synthetic `example-*` commands (keeping `git diff --check`
  as the sole repository-global policy example).
- Accepted only after both correction passes. Adopt a **new** campaign from the
  post-TA022 HEAD; do not resume `aaecdefe…` after main advances.

### TA023 notes (research.md)

**Status:** accepted (after correction pass #1 and correction pass #2).

- Defect: post-TA022 T097 campaign (`ea0563b4…`) — both Codex reviewer renders
  wrote syntactically valid JSON with `verdict=accepted`, empty findings /
  scope_violations / external_blockers, but non-canonical nested shapes:
  `commands_reviewed` used forbidden `basis`/`source`, invented
  `reported_passed`, missing `required`/`output_ref`; `residual_risks` as
  `array<string>`. Strict schema correctly rejected both →
  `review_result_invalid` ×2. Not an implementation rejection. T097 itself was
  **not** accepted as a product task.
- Root cause class = TA022: production prompt listed arrays without nested
  shapes / populated examples while validator stayed strict.
- Fix (retained + correction pass #2):
  - producer contract with accepted/changes_required/blocked examples
  - runtime bounded diagnostics on the real invalid validateReviewResult path
  - dedicated `reviewer-protocol-diagnostics` capability (report-validator
    owned); `reviewer-attempts` restored owner-only to reviewer
  - branch-exact trusted-context classification (`policy_version`,
    `verdict_invariant`, …) without message parsing or artifact re-read
    downgrade
  - remove verbatim live reviewer JSON from Git; keep FORENSICS metadata +
    synthetic sanitized malformed regressions
- Adopt a **new** campaign from the post-TA023 HEAD; do not resume `ea0563b4…`
  (or pre-TA022 `aaecdefe…`) after main advances.

### TA024 notes (research.md)

**Status:** accepted (after correction pass #1).

- Defect: post-TA023 T097 campaign (`5d651568…`) — executor + validation passed;
  assembled ImplementationReportCandidateEnvelope rejected by
  `validateImplementationReportBytes` (`deviations[0].rule_id is not a known
  rule ID`). Reviewer never reached. Not a product review rejection. T097 itself
  was **not** accepted as a product task.
- Root cause: assembler copied freeform draft `rule_id` values into the final
  `.agent` report while the validator enforces known `RV-*` ids.
- Fix: producer strips unknown draft `rule_id`s; schema stays strict; Activity
  carries bounded `protocolDiagnostic` without a second raw-payload capability.
- Adopt a **new** campaign from the post-TA024 HEAD; do not resume
  `5d651568…` / `ea0563b4…` / `aaecdefe…`.

### TA024 correction pass #1 (research.md)

- Defect in initial TA024 diagnostics: cross-field categories reconstructed via
  message `startsWith`/`includes`.
- Fix: typed `ImplementationCrossFieldIssue` returned from each branch; shared
  by byte validator + inspector; decoder binds diagnostic only to
  `implementation_report_invalid`. Retained under accepted TA024.

### TA025 notes (research.md)

**Status:** TA025 accepted.

#### Live defect (evidence)

After successful autonomous CommitTask for T097:

| Identity | Value |
| --- | --- |
| HEAD / `refs/heads/main` | `6ba51c30bf06503c6cd583698fbafd28dcbf4d20` |
| Index / worktree (incident) | tree of `376b63a1…` (TA024 tip) |
| `git diff --cached --quiet 376b63a1…` | true (at incident) |
| `git diff --quiet` | true (worktree == stale index) |

Staged name-status at incident was the exact inverse of commit `6ba51c30…`.
The same stale-checkout pattern recurred after T098 (`ca3e374…`) before TA025
landed. No operator data was lost.

#### Production commit path (unchanged authority)

1. Ensure accepted TreeRevision exists in ODB (`ensureTreeInRepository` /
   archive import).
2. `git commit-tree <acceptedTree> -p <trustedBase>` with Workflow-frozen
   author/committer/+0000 timestamp and trusted message.
3. Verify produced commit metadata.
4. `git update-ref <targetRef> <new> <expectedOld>` CAS.
5. **TA025 addition:** prove configured `targetRef` still tips at the new
   commit via `git show-ref --verify --hash` (fail closed on drift/absence).
   If `targetRef` is checked out in exactly one containment-safe worktree,
   synchronize index/worktree with `git read-tree -u -m <old> <new>` when the
   checkout is provably still the pre-commit tree; otherwise return typed
   sync failure without rolling the ref back. Zero matching worktrees yields
   `not_required` only while the target-ref proof remains exact.

Index is not read or mutated during steps 1–4. Worktree contents are never
commit authority.

#### Worktree model

- Primary / linked worktrees discovered only via
  `git worktree list --porcelain` (branch == configured `targetRef`).
- Detached HEAD / other-branch checkouts → `not_required` only when
  `targetRef` still tips at the committed revision.
- Ambiguous / prunable / locked / containment mismatch → fail closed.
- Target-ref drift / absence → `checkout_target_ref_mismatch` /
  `checkout_unavailable` (never worktree-as-ref-authority).
- Resume prove Activity freezes CommitTask `targetRef` + plan
  `sourceRepositoryKey`; Worker config drift →
  `checkout_configuration_mismatch` (remain PAUSED).

#### Concurrency / TOCTOU

Naive `check clean → update-ref → reset --hard` is rejected. Sync uses
`read-tree -u -m`, which holds the index lock and refuses dirty / conflicting
untracked paths. Concurrent operator edits between observation and sync are
preserved; outcome is typed `failed` and the campaign pauses.

#### Irreversible commit vs sync

Ref update may already be irreversible from the Workflow's point of view.
Sync failure never retries commit creation/ref mutation ambiguously, never
fabricates `outcome=failed` for an already-settled commit, and never auto-
rolls the target ref backwards.

### TA026 notes (research.md)

**Status:** accepted.

- Defect: after TA025 acceptance, T099 ran under a long-lived
  `development:runtime` originally built at `376b63a…`. Preflight reported
  `ok: true` with `workerLiveness = "not_claimed"` — validating disk config +
  Temporal reachability without proving live Worker implementation identity.
  Checkout settlement reproduced the pre-TA025 index/worktree defect despite a
  successful T099 product commit (`6d54172…`). Historically the campaign was
  PAUSED immediately after T099; after forensic export the operator retired
  both remaining pre-TA026 runs (`318e5297…` /
  `7e15a93a-1ec0-492b-a420-cdd2996957ab` and `380df163…` /
  `01a00993-0155-7167-8342-87f74588df79`) with
  `retire_pre_ta026_campaign_after_forensic_export`. Those campaigns are not
  resumable; future work needs a new TA026-protected campaign.
- Fix: deterministic control-plane runtime identity bound to the live
  supervisor generation; shared fail-closed freshness gate on preflight/adopt/
  start; Activity-side identity assert for TOCTOU after Workflow creation.
- Identity deliberately excludes product-only `backend/` commits so ordinary
  product work does not force runtime restarts; TA025-style
  `agent-orchestration` changes must.
- Replay: optional `requiredRuntimeIdentity` on DevelopmentRun input; checkpoint
  v3 carries it across Continue-As-New; patch `ta026-runtime-identity-v1`; no
  nondeterministic FS/process checks in Workflow code.
- Heartbeat freshness is part of positive live authority for the local
  supervisor architecture (PID/starttime alone is insufficient if the
  supervisor loop has stalled).
- Acceptance disposition: stale development runtime shut down (`not_running`);
  Temporal Server left running; no Running Workflow executions.

## TA029 research (model runtime)

**Status:** accepted.

Installed Cursor CLI `agent` `2026.08.25-3e8eec8` lists catalog id
`cursor-grok-4.6-high` ("Cursor Grok 4.6") for this authenticated account.
There is no bare `grok-4.6` catalog id and no `--effort` flag. The logical
operator model is `grok-4.6`. Grok 4.6 supports `low|medium|high|xhigh`.
Effort is pinned by selecting the explicit catalog id
`cursor-grok-4.6-<effort>` (or the documented parameterized
`--model 'id[effort=high]'` form). Default-high from `agent about` is **not**
trusted reproducibility authority.

Official Cursor contract distinctions (do not collapse these):

- Ask mode is documented as read-only exploration / Q&A and is defense-in-depth
  only — not filesystem authority.
- Non-interactive `--print` is a powerful automation mode (help text still
  says tools including write/shell) and cannot by itself be treated as
  filesystem containment.
- `--workspace` selects the repository/project root, not a security sandbox.
- `--trust` is workspace-trust handling, not reviewer readable-root policy.
- Cursor permissions / Cursor `--sandbox` are distinct mechanisms.
  Permission deny owns model-tool denial (Shell/Write/WebFetch/MCP/credential
  Read) using installed grammar `Kind(pattern)` with glob `*`. The host
  `~/.cursor/cli-config.json` currently has `approvalMode=unrestricted` and
  `sandbox.mode=disabled` — it must not be mounted into the reviewer.
- Outer filesystem confinement is LEWO bubblewrap (reviewer view RO, output
  RW, sealed `$HOME`). Host browser auth is bind-mounted read-only only after
  regular-file / owner / mode 0600 / no-symlink validation. Required in
  development when backend=cursor. Fail closed if `bwrap` is absent.
- Two network layers must stay distinct: (1) Cursor provider process network
  needed for inference transport; (2) reviewer tool/network authority denied
  by Cursor permissions (no Shell/WebFetch/MCP) plus bubblewrap filesystem.
  Host nftables is not the verified local reviewer-tool proof.
- Installed CLI 2026.08.25-3e8eec8 does not document
  `--disable-project-configs`. Nested Cursor auto-discovery applies AGENTS.md
  at any depth and discovers nested `.cursor` / `.agents` / `.claude` /
  `.codex` skills, rules, MCP, and cli-config. A `subject/` prefix therefore
  does not make product files inert. Product snapshot pathnames are untrusted
  provider-control material. The reviewer workspace is a trusted passive
  projection: `subject-index.json` maps original repository-relative paths to
  LEWO-generated opaque `subject-data/` objects. Original product
  rules/config/instructions remain reviewable DATA. No product-controlled
  path becomes a Cursor workspace pathname. Git-faithful tree/revision
  verification remains against the original trusted snapshot, not the
  passive projection.
- The real Cursor executable is a bash launcher under
  `~/.local/share/cursor-agent/versions/<id>/` that requires that bounded
  versioned install root (`node` + `index.js`). Exact-binary-only mount is
  not sufficient for the real CLI. `~/.local/bin` is never mounted merely
  because the `agent` symlink lives there.
- Worker/preflight Cursor capability is proven inside the same sandbox
  (`agent --version`, `agent status`, `agent models`) with no model prompt.
  Unauthenticated status or missing `cursor-grok-4.6-high` fails closed.

`--output-format json|stream-json|text` is documented. The JSON envelope schema
is **not** independently proven as a trusted model/session/usage channel, so
reviewer invocations keep `--output-format text`. Observed model/effort stay
unproven unless a backend-owned structured metadata decoder exists. Model
stdout/stderr is model-controlled text and must never become observed
provenance.

Missing post-TA029 provenance authority (storage root, frozen profile digest,
requested model/effort, invocation pin, taskKey/role/attempts/scope) fails
closed **before** provider spawn. Every physical reviewer process settlement
(completed, failed, timeout, cancelled, spawn_error) persists bounded
invocation provenance before typed error mapping or trusted review
publication. `spawn_error` with `spawned: false` means the OS never accepted
a child; the provider launch was still attempted. Persistence failure
refuses trusted settlement. Identical provenance replay is idempotent;
conflicting bytes fail closed. Duplicate-spawn prevention remains owned by
the physical-attempt journal, not the provenance store.

Installed Codex `codex-cli 0.151.0` documents `codex exec -m/--model` and
`-c/--config` dotted-path overrides. Local `~/.codex/config.toml` currently
proves `model = gpt-5.6-terra` and `model_reasoning_effort = high`.
`development:models audit --task-key <canonical>` returns durable provenance
for any valid future task. T100–T104 are only the no-argument forensic default.
Historical T100–T104 Codex `turn_context` metadata must not be rebound from
Git commit proximity: the supervisor starts T(n+1) immediately after
commit(Tn), so a session after commit(Tn) belongs to T(n+1) if it belongs
anywhere. Session reconstruction without durable provenance stays restricted
to that forensic corpus and physical-window evidence. Retained
LEWO journals/provenance and Temporal history exports were not available for
T100–T104, so those rows stay unproven rather than guessed.

## TA028 research (phase-bounded stop policy)

**Status:** accepted.

Product plan authority is `specs/001-language-profile-onboarding/tasks.generated.md`
(ATX h2 `## Phase N: Title`). Split `tasks/phase-XX-*.md` files are not mixed
into bind. Canonical `phaseKey` is `phase-{n}` from the enclosing ATX H2 heading number
(n ∈ 1–9999, no leading zeros). Duplicate titles would collide if used as
identity; the number does not. A peer non-phase H2 or H1 terminates the
active phase so later tasks cannot inherit it. Nested H3+ headings stay
inside the Phase. Phase-like malformed H2 headings (any casing of `phase`
that is not exact `## Phase N: Title`) fail closed.

Decision: store `phaseKey` on each `TrustedPlanTask` rather than a parallel
phase graph. Compact schema `task-plan/v2` vs legacy `task-plan/v1` (no
phaseKey). Mixed presence fails closed. New `bindTrustedPlan` always emits v2.

Stop policy is evaluated only after settlement + checkout proof + operator
pause latch, against the already-selected next eligible task — never against
ordinal+1. At TA028 introduction no new checkpoint schema was needed: phase
was already on the frozen snapshot that Continue-As-New carries. Later optional
windows add v5/v6. Pre-TA028 v1 snapshots skip phase-boundary
(pure continue) so replay command streams stay identical without a Temporal
patch marker.

Adoption at a phase edge starts the operator-selected next task (the operator
explicitly chose that authority). Mid-phase adoption continues the rest of
the phase, then pauses before the following phase.

Token/cost/time budgets are composed at the same
`evaluateCampaignContinuationPolicy` boundary by TA030. The live paused
T100–T104 campaign has no frozen phase metadata and must not be claimed to
have TA028 protection.

## TA030 research (campaign resource budget)

**Status:** accepted.

Decision: continuation budget after settlement, not a mid-task kill switch.
One RunTask remains one product task and may overshoot the campaign threshold.

Decision: count physical provider launch attempts from TA029 journals /
Activity `resourceUsage`, never model text. Preferred name
`providerInvocationAttempts`.

Decision: token totals only from backend-owned structured metadata. Read-only
evidence on 2026-09-01 (no inference):

- Cursor CLI `2026.08.31-4057e58`: accepted `--print --output-format text`.
  JSON output-format exists but schema unproven. Token accounting unsupported.
- Codex CLI `0.151.0`: historical TUI `token_count` exists, but accepted
  `codex exec --ephemeral` does not persist sessions or prove exec JSONL
  token schema. Token accounting unsupported at the accepted interface.

Therefore invocation-only budgets are usable; `maxTotalTokens` fails closed
for executor=Cursor/grok-4.6/high + reviewer=Codex/gpt-5.6-terra/high.

TA030-introduction decision: orchestration policy `1.1.0` for exactly +1
complete pass (`maxCorrectionAttempts` 3→4). Current `1.4.0` is required by official
new-start clients **and** native Workflow histories
(`patched("ta030-current-orchestration-policy-v1")` at RunTask and
DevelopmentRun entry). `1.0.0` is accepted only while replaying
already-recorded historical Workflow authority/checkpoints. A fresh Temporal
`workflow.start` is not replay and cannot select `1.0.0`.

Decision: continuation safety threshold is frozen campaign policy
(`stopThresholdBasisPoints`, default 8000 = 80% from
`DEFAULT_CAMPAIGN_RESOURCE_BUDGET_STOP_THRESHOLD_BPS`). Node/client resolves
the default before Workflow start. Workflow never reads the constant.
Editing the TypeScript default is not hot reload: rebuild the Node/client
and re-prove TA026 runtime freshness before new campaigns observe it.
Existing campaigns stay frozen until explicit Update / `sync-defaults`
against the already-updated client.
Integer comparison: `consumed * 10000 >= hardCap * bps`. Hard-cap exhaustion
wins over threshold reached; threshold wins over `phase_boundary`. Current
task is never cancelled for budget.

Decision: budget-enabled campaigns fail closed when a settled RunTask omits
`resourceUsage` (`campaign_invariant_failed`). Missing usage is never zero.
No-budget/pre-TA030 results may omit the field.

Decision: cap-update `resumeAllowed` is the same eligibility as Workflow
state: `accountingStatus === "ok"` AND no exhausted dimensions AND no
threshold-reached dimensions. Cap/threshold increases cannot repair
`resource_accounting_unproven`. Threshold may move in either direction;
hard caps remain monotonic.

Decision: checkpoint v4 + `patched("ta030-resource-budget-v1")` so pre-TA030
histories keep emitting v1/v2/v3. Native current-policy authority uses
`patched("ta030-current-orchestration-policy-v1")` at RunTask and
DevelopmentRun entry. Cap mutation uses Temporal Update
`setDevelopmentRunBudgetCap` (absolute caps, idempotent equal values).

Do not retrofit old campaigns. Campaign caps are not TA026 identity inputs;
changing pass-limit source under `src/` is.

## Current operational extension

The implementation now permits a bounded phase window (`--max-phases-per-run`)
or task window (`--max-tasks-per-run`) without parallel task execution. Window
state is frozen in checkpoints v6/v5 respectively; resource stops take
precedence, then task-count, then phase boundary. The campaign also carries a
trusted continuation snapshot between interrupted RunTask scopes so eligible
work may be restored without re-running every model stage. See the current
[operator guide](../../agent-orchestration/README.md) and
`src/pure/task-continuation-scope.ts` for exact reuse gates.
