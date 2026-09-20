# Implementation Plan: Agent Development Control Plane

> Historical implementation plan with later TA addenda. Its T099/T100 and
> policy `1.1.0` statements describe their original acceptance points. Current
> new starts require `1.4.0`; consult
> [the orchestrator README](../../agent-orchestration/README.md) for operations.

**Branch**: `main` | **Date**: 2026-08-10 | **Spec**: [spec.md](spec.md)
**ADR**: [adrs/0001-local-first-development-control-plane.md](adrs/0001-local-first-development-control-plane.md)
**Research**: [research.md](research.md)
**Depends on**: `002-agent-orchestration` (TA001–TA013 accepted; TA014 designed)

## Summary

Design a local-first **Development Campaign Plane** that advances a trusted task
plan by invoking the existing Task Execution Plane. No runtime ships in this
architecture pass.

## System context

```mermaid
flowchart TD
  CLI[Local operator CLI] --> DRW[DevelopmentRunWorkflow]
  DRW --> Plan[TrustedPlanSnapshot Git-bound]
  Plan --> Def[Exact definition digest proof]
  Def --> RTW[RunTaskWorkflow 002]
  RTW --> RFC[ReadyForCommitResult]
  RFC -->|TA016 closes| Term[Typed campaign terminal]
  RFC -->|TA017| CTW[CommitTaskWorkflow 002]
  CTW --> Done[TrustedTaskCompletion]
  Done --> DRW
```

## State machine (conceptual)

### TA016

```text
CAMPAIGN_STARTED
  → PLAN_BOUND (TrustedPlanSnapshot)
  → SELECT_ELIGIBLE_TASK
  → PROVE_DEFINITION_DIGEST
  → TASK_RUNNING (RunTaskWorkflow)
  → TERMINAL: ReadyForCommit | blocked | failed | cancelled | …
  → DevelopmentRunWorkflow CLOSES with typed campaign result
     (ReadyForExplicitCommitResult when ReadyForCommit)
```

No `awaiting_manual_commit` durable state. No observation of independently
launched CommitTaskWorkflow.

TA016 does not commit. TA016 does not advance to the next task. TA016 does not
wait for manual commit.

### TA017 (extends)

```text
… → ReadyForCommit
  → COMMIT_RUNNING (supervisor starts/awaits CommitTaskWorkflow)
  → TASK_COMPLETED (canonical TrustedTaskCompletion)
  → SELECT_ELIGIBLE_TASK | CAMPAIGN_COMPLETE
  → PAUSED / BLOCKED / FAILED (fail closed)
```

### TA019 (extends — PAUSED is a durable, resumable application state)

`PAUSED` is application campaign state layered on top of the ordinary Temporal
open-Workflow state (`describe().status.name` stays `RUNNING` while paused —
there is no distinct native Temporal "paused" status). It is entered only at a
safe boundary and always exits back into the same selection loop on resume:

```text
SELECT_ELIGIBLE_TASK (no active child, no active commit)
  ── operator requestDevelopmentRunPause Signal ──▶ PAUSED (operator_requested)

TASK_RUNNING (RunTaskWorkflow) ── blocked, retry-safe ──▶ PAUSED (run_task_blocked)
TASK_RUNNING (RunTaskWorkflow) ── failed, retry-safe ──▶ PAUSED (run_task_failed_retryable)

TASK_COMPLETED (after CommitTask settles)
  ── operator requestDevelopmentRunPause Signal (latched during the task) ──▶
     PAUSED (after_commit_before_next)

PAUSED (any reason, resumeAllowed=true)
  ── operator requestDevelopmentRunResume Signal ──▶ SELECT_ELIGIBLE_TASK
     (run_task_blocked / run_task_failed_retryable resume forces the SAME
      taskKey with ALLOW_DUPLICATE reuse of its RunTaskWorkflow ID and a
      fresh requestCorrelationId; operator_requested / after_commit_before_next
      resume re-enters ordinary eligible-task selection)
```

Invariants:

- Pause is **latched**, not preemptive: a pause requested mid-`TASK_RUNNING` or
  mid-`COMMIT_RUNNING` never abandons that task or its irreversible commit
  settlement — it is honored only once no child/commit is active.
- `PAUSED` survives Worker restart (ordinary Temporal Workflow durability —
  `condition()` wait replays deterministically; no in-memory-only state).
- Security/orchestration-invariant supervisor failures (`definition_proof_failed`,
  identity mismatches, capacity exceeded, …) and non-retry-safe `failed`
  `workflowFailureCode`s (`orchestration_invariant_failed`,
  `correlation_id_reused`, `artifact_digest_mismatch`) are **terminal** — the
  Workflow **closes** (`describe().status.name === "COMPLETED"`); they never
  enter `PAUSED` and resume cannot recover them.

## Roadmap

### TA014 — Auditable Authorized Rerun (still in `002`)

Unchanged. Closes deferred `authorizeRerun`. See
`specs/002-agent-orchestration/spec.md`.

### TA015 — Task Plan Authority

**Purpose:** Trusted bind + exact definition authority. No supervisor.

**Status:** accepted.
**Module:** `agent-orchestration/src/plan/`
**Coverage:** `agent-orchestration/test/TA015-coverage.md`

**Must prove:**

1. trusted bind from exact Git plan source (`sourceRepositoryKey`,
   `planSourceRevision`, `sourcePlanLocator`);
2. canonical task definition digests in compact `TrustedPlanSnapshot`;
3. exact task definition used for execution can be resolved from the bound
   revision and digest-verified;
4. current mutable `tasks.md` is not live authority after bind;
5. task selection outside the snapshot fails closed;
6. fail closed before Workflow start if compact manifest cannot safely satisfy
   Temporal payload/history limits.

**Depends on:** TA014 preferred for stable execution-plane reuse.

**Implemented surface (no Workflow):**

- `bindTrustedPlan` / `bindTrustedPlanWithRegistry`
- `assertTrustedPlanSnapshotIntegrity`
- `resolveTrustedTaskDefinition`
- `selectEligibleTask` (pure)
- Speckit parse + `task-definition/speckit-v1` + `task-plan/v1` (legacy) /
  `task-plan/v2` (TA028, per-task `phaseKey`) digests
- read-only Git blob seam `readPlanBlobAtRevision` (fatal UTF-8)

### TA016 — Development Run Supervisor

**Purpose:** One local sequential campaign through `RunTaskWorkflow` only.

**Status:** TA016 accepted.
**Module:** `agent-orchestration/src/workflows/development-run.ts` (+ plan Activity,
  campaign client/CLI)
**Coverage:** `agent-orchestration/test/TA016-coverage.md`

**Must prove:**

1. one local sequential campaign;
2. deterministic eligible-task selection from bound snapshot;
3. exact task authority (digest-proven definition) passed toward `RunTaskWorkflow`;
4. typed terminal inspection;
5. ReadyForCommit produces a typed campaign result and **Workflow closes**.

**Must not:** automatic commit; manual-commit observation protocol; next-task
advancement after ReadyForCommit.

**Depends on:** TA015.

### TA017 — Automatic Commit + Next Task

**Adds:**

1. supervisor starts/awaits exact `CommitTaskWorkflow` inside an irreversible
   non-cancellable settlement scope (once ReadyForCommit is accepted, parent
   cancellation cannot abandon that CommitTask);
2. successful commit produces canonical `TrustedTaskCompletion`;
3. only that completion makes dependencies/next task eligible;
4. Continue-As-New at safe between-task boundaries (compact checkpoint only);
5. full local autonomous loop;
6. cancel-after-successful-settlement → `cancelled` / `kind: after_commit`
   (retains completion; never CAN / never next task).

**Status:** accepted.
**Module:** `agent-orchestration/src/workflows/development-run.ts` (+ completion /
  checkpoint / provenance / invocation pure modules, decoders)
**Coverage:** `agent-orchestration/test/TA017-coverage.md`
**Patch:** `ta017-autonomous-loop-v1` (TA016 Ready histories remain unpatched)
**Replay:** `development-run-ta017-can-source` + `…-can-continuation` (both sides
  of Continue-As-New); TA016 Ready fixture retained

**Depends on:** TA016.

### TA018 — Optional Remote Publication

Optional push/PR with separate credentials. Not required for local autonomy.

**Status:** TA018 accepted.

**Local-first statement:** Local DevelopmentRun completion is authoritative.
Remote publication is an optional post-completion capability.

**Boundary:**

```text
DevelopmentRunWorkflow → completed → LOCAL AUTONOMY COMPLETE

explicit operator action:
development:publish → trusted Client
  (prove describe().type == DevelopmentRunWorkflow,
   describe().taskQueue == agent-orchestration,
   exact closed runId bind, outcome === completed,
   canonical source Workflow ID)
  → RemotePublicationWorkflow
  → agent-publisher Activities → remote Git push → optional GitHub PR
```

Publication MUST NOT be added to `DevelopmentRunWorkflow`, Continue-As-New, or
`DevelopmentRunCheckpoint`. Ordinary campaigns complete without publisher Worker,
network, or publication credentials. Trusted Client MUST NOT accept a source
merely from Workflow ID spelling + result shape.

**Module:** `agent-orchestration/src/publication/` + `src/workflows/remote-publication.ts`
**Worker:** `worker:publisher` / task queue `agent-publisher` (Activity-only)
**CLI:** `development:publish -- --source-workflow-id <DevelopmentRunWorkflowId>`
**Authority:** `RemotePublicationExecutionAuthorityV1` (no secrets)
**Coverage:** `agent-orchestration/test/TA018-coverage.md`
**Replay:** `remote-publication-ta018-happy.history.json`

**Depends on:** TA017. Optional.

### TA019 — Existing Plan Adoption + Resumable Campaign

**Purpose:** Adopt pre-control-plane product progress without fabricating
TA017 `TrustedTaskCompletion` records, and make long campaigns pausable /
resumable at safe boundaries (FR-DCP-012 / FR-DCP-018 / FR-DCP-019).

**Status:** accepted.
**Patch:** `ta019-resumable-campaign-v1`
**Coverage:** `agent-orchestration/test/TA019-coverage.md`

**Must prove:**

1. human-reviewed `development-completion-baseline/1` source binds at the same
   exact `planSourceRevision` as the plan; digests come only from the bound plan;
2. baseline is dependency-closed; checkbox Markdown is diagnostic only;
3. eligibility = baseline projection ∪ TA017 completions; provenance stays distinct;
4. current product plan: 332 tasks, baseline T001–T096, first selected = t097
   **only** (not Phase 12 / not T097–T118 as a set; neighbors remain context /
   future eligibility);
5. `development:adopt|pause|resume` CLI with exact argv allowlists;
6. pause latched until safe boundary; CommitTask settlement never abandoned;
7. retry-safe blocked/failed → PAUSED; security/invariant failures terminal;
8. Continue-As-New checkpoint v2 carries compact baseline authority;
9. TA014–TA018 replay fixtures remain green;
10. single-task atomicity: multiple simultaneously eligible tasks still yield
    exactly one RunTask + one CommitTask + one TrustedTaskCompletion per
    Workflow Run before the next selection (FR-DCP-009).

**CLI:** `development:adopt|pause|resume` (+ existing start/query/result/publish)
**Baseline (current product):**
`specs/001-language-profile-onboarding/development-baseline.json`
**Full plan source:**
`specs/001-language-profile-onboarding/tasks.generated.md`

**Depends on:** TA017 (TA018 compatible).

## Persistence policy

Prefer, in order:

1. Temporal Workflow state/history for durable campaign orchestration
2. Immutable Git at `planSourceRevision` for canonical task definition bytes
3. Existing `002` capability-root / artifact / local-idempotency mechanisms when
   other durable local bytes are required
4. Another persistence technology only after a separate justified ADR

Do **not** add SQLite/PostgreSQL/MySQL, a completion repository, a plan registry,
or a task-definition ArtifactStore for v1 when Git source is sufficient.

## Continue-As-New

Only between trusted-completed tasks with no open child execution. Carry compact
`DevelopmentRunCheckpoint` only (manifest digests/keys/edges + completion proofs).
Do not carry full task bodies or full commit reports.

v1 policy: **one trusted-completed task per DevelopmentRun Workflow Run**; if
tasks remain after a successful completion, Continue-As-New immediately.

## Open implementation details

Deferred: Search Attributes; production publisher VPS/Ansible deployment
(TA018 runtime is local-first; optional remote publication is implemented).

Resolved in TA015: trusted Git seam is argv-based `git cat-file` on
`<planSourceRevision>:<sourcePlanLocator>` via `agent-orchestration/src/plan/`.

Resolved in TA016: campaign Workflow ID
`lewo:development:v1:<repositoryKey>:<planDigestHex>`; CLI
`development:start|query|result`; typed result
`ReadyForExplicitCommitResult` (`outcome: ready_for_explicit_commit`).

Resolved in TA017: supervisor-owned `CommitTaskWorkflow`; irreversible commit
settlement boundary; canonical `TrustedTaskCompletion`; Continue-As-New
checkpoint with `executionBaseRevision` + policy versions; patch
`ta017-autonomous-loop-v1`; cancelled-after-commit terminal; CAN source +
continuation replay fixtures; campaign continuation/result capacity proven
at initial start before the first execution side effect (capacity cannot
first fail after an irreversible commit).


### TA020 notes (plan.md)

**Status:** accepted.

- Production `TaskContextProvider` = Git-bound TA015 authority (`GitBoundTaskContextProvider`).
- Campaign RunTask child identity = `buildDevelopmentRunTaskWorkflowId` (replay-gated).
- `taskNamedCommands` authority source = `task-named-commands/lewo-sparse-v1` (TA027; superseded `empty-v1`).

### TA027 notes (plan.md)

**Status:** accepted.

- Trusted validation gate authority: repository-bound LEWO path-family Rust profile + sparse t100 PostgreSQL target gates.
- Nested backend workspace via `--manifest-path backend/Cargo.toml` (no shell `cd`).
- Fail-closed Cargo grammar; durable ValidationResult gate evidence owns ImplementationReport.commands[].
- Product T100 / baseline beyond T099 are out of scope; campaign not resumed.
- Reviewer probe root = `reviewerProviderStateRoot/reviewer-runtime/…` (not OS tmp).
- Local operating model: `development:runtime` (single supervisor) + operator client commands; publisher optional.
- Adopt preflight binds the same trusted plan + baseline as `development:adopt` (never `completed=[]` for adopt readiness).

### TA021 notes (plan.md)

**Status:** accepted.

- Shared operator CLI boundary: `applyDevelopmentOperatorEnvironment` (mode-aware; production untouched).
- Entrypoints: `development-run-main`, `development-preflight-main`, and non-secret defaults for `development-publish-main`.
- Preflight/adopt parity for non-secret local authority fields; explicit env wins; production fail-closed.
- No product campaign start; no T097 execution; no Temporal history reset.

### TA022 notes (plan.md)

**Status:** accepted (after correction pass #1 and correction pass #2).

- Shared outcome-protocol authority:
  `buildExecutorOutcomeProtocolDescription(outcomeLeaf, taskKey)` +
  `buildCanonicalDraftReadyOutcomeExample(taskKey)` (executor + correction).
- Populated example is task-aware and policy-semantically valid (correction
  pass #1): no foreign-task contamination; generatedArtifacts synthetic
  generator-only; mandatory `git diff --check` passed in draft_ready example.
- Actual-prompt decoder parity: extract embedded example from production
  instructions and decode (t097 + t098).
- Strict decoder retained; string shorthand in nested arrays remains rejected.
- Bounded `protocolDiagnostic` on `render_invalid`; durable diagnostics under
  executor-attempts capability root via `atomicPublishBytes` (idempotent same
  bytes / conflict fail-closed).
- Correction pass #2: diagnostic read uses `lookupContainedPath` — absent →
  null; symlink/escape/corrupt/unexpected I/O → fail closed. Example commands
  are synthetic (`example-*`) except repository-global `git diff --check`.
- Replay: plain `{ kind: "render_invalid" }` unchanged; full corpus green.
- Old `aaecdefe…` T097 campaign remains paused/preserved; adopt a **new**
  product campaign from the post-TA022 HEAD (do not resume the old campaign).

### TA023 notes (plan.md)

**Status:** accepted (after correction pass #1 and correction pass #2).

- Shared review-result protocol authority:
  `buildReviewerResultProtocolDescription({ reportTaskId, policyVersion })` +
  accepted / changes_required / blocked canonical examples.
- Actual-prompt validator parity for extracted examples (T097 + T098); synthetic
  command neutrality retained.
- Runtime: `createReportValidatorActivities.validateReviewResult` attaches
  bounded `protocolDiagnostic` on `review_result_invalid` and persists under
  dedicated `reviewer-protocol-diagnostics` via `atomicPublishBytes`
  (idempotent / conflict fail-closed; symlink/corrupt/I/O fail-closed;
  absence → null). Uses already-verified candidate bytes from the typed
  rejection — never catch-all artifact re-read downgrade.
- Closed classes: `malformed_json` | `schema_invalid`. Closed categories include
  distinct `task_identity` / `policy_version` / `verdict_invariant` (trusted-
  context invariants classified at the validation branch, not via message parse).
- Capability isolation: `reviewer-attempts` remains reviewer owner-only;
  report-validator RW only `reviewer-protocol-diagnostics`.
- Strict schema retained; render budget 2; pre-TA023 rejected Activity shape
  remains decodable; replay corpus green.
- No raw live reviewer JSON in Git; FORENSICS metadata + synthetic malformed
  helpers only.
- Old `ea0563b4…` T097 campaign remains paused/preserved; adopt a **new**
  product campaign from the post-TA023 HEAD (do not resume the old campaign).
  T097 from that campaign was never product-accepted.

### TA024 notes (plan.md)

**Status:** accepted (after correction pass #1).

- Assembler/validator contract parity for implementation reports.
- Retain known `RV-*` draft deviation rule ids only; omit freeform unknowns.
- Bounded Activity `protocolDiagnostic` on `implementation_report_invalid`
  (no new writable CAP; bytes already under `artifacts.validation`).
- Strict schema retained; pre-TA024 rejected Activity shape remains decodable;
  replay corpus green.
- No raw live assembled-report JSON in Git; forensic metadata + synthetic
  sanitized regressions only.
- Old `5d651568…` T097 campaign remains paused/preserved; adopt a **new**
  product campaign from the post-TA024 HEAD (do not resume).
  T097 from that campaign was never product-accepted.

### TA024 correction pass #1 (plan.md)

- Typed cross-field issue authority; delete implementation message→category
  mapper; decoder rejects diagnostic on non-protocol failure codes.
  Retained under accepted TA024.

### TA025 notes (plan.md)

**Status:** TA025 accepted.

- Root cause: CommitTask updates the checked-out target ref with plumbing
  (`commit-tree` + `update-ref` CAS) and did not synchronize the operator
  checkout index/worktree.
- Design: fail-closed post-commit sync protocol; split commit/ref settlement
  from checkout synchronization in the state machine; target-ref tip proof
  (`show-ref --verify --hash`) is mandatory for every successful sync/prove
  outcome (including zero-worktree `not_required`).
- Campaign: on sync failure after successful commit → retain completion →
  PAUSED (`checkout_synchronization_required`) → resume only after
  `proveCheckedOutTargetCoherent` bound to frozen CommitTask
  `sourceRepositoryKey` + `targetRef` + committed revision (Worker config drift
  → `checkout_configuration_mismatch`, remain PAUSED). Operator restores
  drifted refs/config externally; workflow never auto-rolls them.
  Cancel during settlement → TA017 cancelled-after-commit (not TA025 pause).
  Mixed-version: raw ABSENT `checkoutSynchronization` under TA025 patch is
  UNPROVEN (pause); explicit `not_required` advances; legacy decode synthesis
  remains replay-only (`hasExplicitCheckoutSynchronization`).
- Real Git + Temporal integration matrix; Temporal patch
  `ta025-checkout-target-sync-v1` for Workflow branching.
- Live T097 (`6ba51c30…`) and T098 (`ca3e374…`) retained; campaign intentionally
  paused; do not resume / rerun T097–T098 / start T099 from that campaign until
  trusted adoption baseline advancement is handled separately.
- Roadmap: TA014–TA025 accepted.

### TA026 notes (plan.md)

**Status:** accepted.

- Shared live freshness binder: `proveLiveDevelopmentRuntimeFreshness` for
  preflight + adopt + start (cannot bypass by skipping preflight).
- Runtime identity: `development-runtime-identity/1` (complete raw package.json
  bytes + lock + production tsconfig + fail-closed src walk + core roles + Node +
  repo bindings); supervisor schema `/3`; Workflow-safe canonical digest wire.
- Build snapshot fence before Worker spawn; late freshness re-proof before
  `workflow.start` on start/adopt.
- TOCTOU: freeze identity into DevelopmentRun input/memo; Continue-As-New
  checkpoint v3 preserves it exactly; Activity assert under
  `ta026-runtime-identity-v1` before every task cycle.
- Positive freshness requires fresh supervisor heartbeat (30s, no future skew) +
  PID/starttime + READY + required children + identity match.
  `runtimeInstanceId` is diagnostic.
- Coverage: `test/TA026-coverage.md` + `ta026-unit.test.ts` +
  `ta026-development-run.integration.test.ts`.
- Pre-TA026 campaigns (`318e5297…`, `380df163…`) were retired/terminated after
  forensic export — not resumable/reusable. Future product work requires a new
  TA026-protected campaign. Baseline remains through T098; T099 product
  acceptance is separate. Operator must restart `development:runtime` before
  new adopt (runtime currently stopped; Temporal left running).

## TA029 — Model runtime profiles

**Status:** accepted.

- Distinct concepts: role ≠ backend ≠ model ≠ reasoning effort.
- Codex and Cursor are peer backends. Grok 4.6 reviewer uses Cursor, not
  direct xAI.
- Versioned operator profile `model-runtime-profile/1` with deterministic
  digest bound into TA026 runtime identity.
- Operator CLI `development:models show|init|set|audit`. `init` writes the
  complete six-field profile after validating both roles. `set` updates one
  role of an existing complete profile only (no implicit other-role
  bootstrap). Both refuse while runtime is live; never auto-restart.
  Capability is proven before persist. `show` is read-only and works when the
  profile is absent.
- Cursor reviewer confinement is LEWO bubblewrap (development too), not Ask
  mode / help text. Cursor permission deny owns model-tool denial. Product
  snapshot pathnames are untrusted provider-control material; nested Cursor
  discovery means `subject/` prefix is insufficient. The reviewer sees a
  trusted passive projection plus original-path index. Per-physical-invocation
  provenance includes failed/timeout/cancelled reviewer attempts.
  Duplicate-spawn prevention remains owned by the physical-attempt journal.
  Future-task provenance audit is general; T100–T104 are only the forensic
  default. Missing provenance authority fails before model spawn. Real Cursor
  sandbox capability is proven without inference before Worker capability.
- Coverage: `test/TA029-coverage.md` + `ta029-unit.test.ts`.

## TA028 — Phase-bounded campaign execution & stop policy

**Status:** accepted.

TA029 remains accepted. This task does not redesign model runtime profiles.

- Extract canonical `phaseKey` (`phase-{n}`) from frozen Speckit
  enclosing ATX H2 `## Phase N: Title` at bind. Title is not identity.
  A peer non-phase H2 or H1 ends membership; H3+ stay nested. Phase-like
  malformed H2 (`## PHASE 2: …`) fail closed and cannot inherit the prior phase.
- Compact schema `task-plan/v2` includes `phaseKey` on every task; it
  participates in `planDigest`. New binds fail closed on missing/ambiguous/
  malformed phase membership. Pre-TA028 `task-plan/v1` rows remain replayable
  without manufactured phase-boundary proof.
- After CommitTask + TrustedTaskCompletion + TA025 checkout proof + any latched
  operator pause, `evaluateCampaignContinuationPolicy` compares the settled
  task's `phaseKey` with `selectEligibleTask`'s next task. Same phase →
  Continue-As-New. Different phase → PAUSED `phase_boundary` (zero next-phase
  RunTask until `development:resume`). No next task → campaign completed.
- At TA028 introduction, checkpoint schema stayed
  `development-run-checkpoint/1|2|3`; phase lived on the frozen snapshot. No
  new `patched()` marker was needed. Later windows use v5/v6 (see below).
- Adoption may start mid-phase or at a phase edge; stop policy applies between
  settlements only.
- Query exposes bounded `phaseBoundary` only while paused at the edge.
- Campaign invocation/token continuation budgets are TA030 (same boundary;
  resource pause precedes phase_boundary).
- Coverage: `test/TA028-coverage.md` + `ta028-unit.test.ts` +
  `integration/ta028-development-run.integration.test.ts`.
- Do not retrofit the live paused T100–T104 campaign.

## TA030 — Campaign token & model-invocation budget

**Status:** accepted.

TA028 remains accepted. TA029 remains accepted.

- Frozen `CampaignResourceBudgetPolicyV1` on DevelopmentRun input/checkpoint v4.
  Caps are campaign continuation authority, not plan/runtime-identity authority.
- CLI: `--max-provider-invocations`, `--max-total-tokens`; no silent defaults.
  `maxTotalTokens` fails closed unless every selected backend proves trusted
  per-invocation totals (Cursor executor + Codex reviewer currently do not).
- Physical `providerInvocationAttempts` from TA029 Activity/provenance.
  Unavailable tokens never count as zero. Budget-enabled settled RunTask
  results MUST carry `resourceUsage`; absence is `campaign_invariant_failed`
  (never synthesized as zero).
- Extra complete executor/reviewer pass at TA030 introduction: orchestration
  policy `1.1.0` (`maxCorrectionAttempts` 3 → 4; complete passes 4 → 5).
  Current `1.4.0` (9 corrections, 10 complete passes) is
  required by official new-start clients **and** native Workflow histories
  (`ta030-current-orchestration-policy-v1`). `1.0.0` is accepted only while
  replaying already-recorded histories/checkpoints. A fresh `workflow.start`
  is not replay.
- Continuation safety threshold: frozen `stopThresholdBasisPoints` (default
  8000 = 80%) evaluated only before the next product task. Hard cap remains
  absolute. Pause `resource_budget_threshold_reached` is distinct from
  exhaustion. Integer comparison only.
- Temporal Update `setDevelopmentRunBudgetCap` for absolute policy mutation
  (monotonic caps; bidirectional threshold). Update `resumeAllowed` matches
  Workflow eligibility (`accountingStatus=ok` AND no exhausted AND no
  threshold-reached dimensions); cap/threshold raises cannot clear unproven
  accounting and never auto-resume.
- `development:budget set-policy` is canonical; `set-cap` is the hard-cap
  alias; `sync-defaults` copies the Node config constant through Update.
  Editing the TypeScript default is not hot reload: rebuild/current
  control-plane freshness is required for new campaigns; running campaigns
  need explicit `sync-defaults` after the updated client is active.
- Coverage: `test/TA030-coverage.md`.

## Current implementation note: windows and interrupted-task handoff

`src/pure/development-run-continuation-policy.ts` evaluates resource stops,
then task-count, then frozen phase membership/phase-window. A configured
`maxPhasesPerRun` is positive and survives Continue-As-New in checkpoint v6;
the window resets on phase-boundary pause/resume. Checkpoint v5 carries the
optional task-count window. The default remains a one-phase run.

`RunTaskWorkflow` captures a task-continuation snapshot on non-ready terminal
paths and attaches eligible draft/validation bindings. `DevelopmentRunWorkflow`
passes the trusted recovery context to the retry child; restoration and reuse
are bound to the same task/base/definition/policy/scope. Capture or authority
failure is fail-closed, not an implicit restart from scratch.
