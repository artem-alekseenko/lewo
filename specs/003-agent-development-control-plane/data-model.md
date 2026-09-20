# Data Model: Agent Development Control Plane

> This model accumulates historical TA decisions. Earlier T099/T100 and policy
> `1.1.0` claims are time-scoped. The current new-start policy is `1.4.0`;
> current checkpoint contracts are in `agent-orchestration/src/contracts/`.

**Feature**: `003-agent-development-control-plane`
**Date**: 2026-08-10
**Status**: TA015–TA019 accepted; TA028 phaseKey on TrustedPlanTask (accepted)
**Authoritative inputs**: [spec.md](spec.md), [plan.md](plan.md),
`002` RunTask/Commit contracts

Logical model only. Prefer Temporal Workflow state. Do not invent a control-plane
database for v1.

## TrustedPlanSnapshot (compact authority manifest)

Immutable campaign authority produced by trusted code at bind time from
Speckit-style plan files stored in Git. This is a **compact manifest** for
Temporal history/checkpoint — not a copy of human-readable task bodies.

For repository-backed v1 campaigns, Git source binding fields are **required**.

```ts
interface TrustedPlanSnapshot {
  planDigest: Sha256Digest<"task-plan">;
  sourceRepositoryKey: string;
  /** Exact full Git commit id that freezes plan/task definitions. */
  planSourceRevision: string;
  /** Path/locator of the plan file(s) within that revision (e.g. tasks.md). */
  sourcePlanLocator: string;
  tasks: readonly TrustedPlanTask[];
}

interface TrustedPlanTask {
  taskKey: string; // aligns with 002 workflowId taskKey where applicable
  definitionDigest: Sha256Digest<"task-definition">;
  /** Dependency taskKeys that must be trusted-completed first; empty = free. */
  dependsOn: readonly string[];
  /** Stable order hint from source plan when dependencies are equal/absent. */
  ordinal: number;
  /**
   * Frozen source-plan phase identity (`phase-{n}`). Required on TA028-native
   * `task-plan/v2` snapshots; absent only on pre-TA028 `task-plan/v1` replay
   * rows. Mixed presence is forbidden.
   */
  phaseKey?: string;
}
```

### No `planId`

`planDigest` plus `(sourceRepositoryKey, planSourceRevision, sourcePlanLocator)`
already identify campaign plan authority. A separate `planId` is **not** part of
the authoritative model (no plan registry). A later UI display label MUST NOT
become a second plan authority.

### Rules

- `planDigest` hashes a versioned canonical serialization of the snapshot body
  (excluding self-referential digest fields).
- `definitionDigest` hashes the canonical task definition bytes required for
  execution (not decorative checkbox state, if canonicalization excludes it).
- After bind, mutable working-tree `tasks.md` is **not** live authority.
- Full task bodies are **not** stored in the snapshot/checkpoint; they remain
  resolvable from `planSourceRevision` + `sourcePlanLocator` + `taskKey`.

### Exact execution definition proof (required before RunTaskWorkflow)

```text
TrustedPlanSnapshot
  → taskKey + definitionDigest
  → trusted resolve of exact canonical task definition from
      (sourceRepositoryKey, planSourceRevision, sourcePlanLocator, taskKey)
  → prove digest(canonical definition) == TrustedPlanTask.definitionDigest
  → only then authorize / supply definition into RunTaskWorkflow path
```

Fail closed before execution if the proof cannot be made. The AI executor MUST
NOT receive a newer mutable `tasks.md` definition merely because `taskKey`
matches.

Task-definition content drift relative to the bound snapshot requires a future
explicit trusted rebind/replan (not designed in detail here). v1 fails closed.

### TA015 runtime encoding (implementation complete; accepted)

| Item | Encoding |
|------|----------|
| Canonical task definition | JSON `task-definition/speckit-v1` (checkbox omitted) |
| `definitionDigest` | `sha256:` + SHA-256 of canonical UTF-8 |
| Compact plan body | JSON `task-plan/v1` (legacy, no phaseKey) or `task-plan/v2` (TA028, every task has `phaseKey`; no `planDigest` field in preimage) |
| `planDigest` | `sha256:` + SHA-256 of compact plan body |
| Speckit → taskKey | `T123` → `t123` |
| Bind request | `{ repositoryKey, planSourceRevision, sourcePlanLocator }` |
| Git read | `git cat-file` on `<planSourceRevision>:<sourcePlanLocator>` blob |
| Compact bounds | 512 tasks / 64 depends / 256 KiB serialized / 2 MiB source file |

No `planId`. No DB. Full task bodies remain only in Git at `planSourceRevision`.

### `planSourceRevision` vs `executionBaseRevision`

| Field | Authority |
|-------|-----------|
| `planSourceRevision` | Freezes campaign/task **definitions** for the bound plan |
| `executionBaseRevision` | Git base on which **implementation** runs (`002` `RunTaskInput.baseRevision`) |

They MUST NOT be conflated. A long-running campaign may legitimately have:

```text
planSourceRevision = A          # definition authority frozen at bind
executionBaseRevision = D       # tip / workspace base after later commits B/C/D
```

TA014 rerun continues to resolve `executionBaseRevision` from the configured
trusted commit target-ref tip (caller SHA forbidden).

## TrustedTaskCompletion (canonical)

Minimal proof that an authorized plan task reached a trusted successful commit.
Aligned with `002`: current Temporal Run ID MUST NOT drive domain/orchestration
decisions; preserve source-first-execution-run identity (never fall back from
canonical `sourceFirstExecutionRunId` / `sourceRunTaskFirstExecutionRunId` to
the current Workflow execution Run ID).

```ts
interface TrustedTaskCompletion {
  planDigest: Sha256Digest<"task-plan">;
  taskKey: string;
  definitionDigest: Sha256Digest<"task-definition">;
  /** Exact accepted TreeRevision that was committed. */
  acceptedRevision: string;
  /** Resulting commit id from successful CommitTaskWorkflow. */
  committedRevision: string;
  sourceRunTaskWorkflowId: string;
  sourceRunTaskFirstExecutionRunId: string;
  /** Only if deterministic CommitTaskWorkflow identity is required by 002 binding. */
  commitWorkflowId: string;
}
```

**Removed from canonical authority:**

- `commitRunId` — MUST NOT determine eligibility; omit from canonical record
  (observational/audit logs may still mention Run IDs outside this type).
- `completedAtUtc` — diagnostics/audit only; omit from canonical record; MUST
  NOT participate in completion equality or next-task eligibility.

Non-authority (MUST NOT alone complete a task):

- executor success claims
- validation passed
- reviewer `accepted`
- `ReadyForCommitResult` without successful commit
- Markdown `[x]` edits
- current Temporal Run ID of any Workflow

## TrustedDevelopmentCompletionBaselineV1 (TA019 legacy adoption)

Explicit human-reviewed adoption of work completed **before** DevelopmentRun
existed. Distinct from `TrustedTaskCompletion` — never synthesizes RunTask /
CommitTask / acceptedRevision / committedRevision.

Source artifact (`development-completion-baseline/1`):

```ts
interface DevelopmentCompletionBaselineSourceV1 {
  schemaVersion: "development-completion-baseline/1";
  completedSourceTaskIds: readonly string[]; // e.g. T001…T096
}
```

Trusted bound form (`trusted-development-completion-baseline/1`):

```ts
interface BaselineTaskCompletion {
  taskKey: string;
  definitionDigest: Sha256Digest<"task-definition">; // from bound plan only
  sourceTaskId: string; // Speckit id
}

interface TrustedDevelopmentCompletionBaselineV1 {
  schemaVersion: "trusted-development-completion-baseline/1";
  sourceRepositoryKey: string;
  planSourceRevision: string; // same exact revision as plan
  sourcePlanLocator: string;
  planDigest: Sha256Digest<"task-plan">;
  baselineSourceLocator: string;
  baselineDigest: Sha256Digest<"task-plan">;
  tasks: readonly BaselineTaskCompletion[];
}
```

Eligibility uses the union of baseline projections + TA017 `completed[]`.
Campaign completed results may optionally expose `completionBaseline` for
provenance; `completed` remains TA017-only.

## DevelopmentRunCheckpoint (Workflow)

Compact supervisor checkpoint and Continue-As-New carry payload only.

**v1** (pre-TA019 / replay):

```ts
interface DevelopmentRunCheckpointV1 {
  schemaVersion: "development-run-checkpoint/1";
  plan: TrustedPlanSnapshot; // compact manifest only
  completed: readonly TrustedTaskCompletion[];
  executionBaseRevision: string;
  orchestrationPolicyVersion: string;
  policyVersion: string;
  status: "running";
}
```

**v2** (TA019):

```ts
interface DevelopmentRunCheckpointV2 {
  schemaVersion: "development-run-checkpoint/2";
  plan: TrustedPlanSnapshot;
  completed: readonly TrustedTaskCompletion[]; // TA017 only
  completionBaseline: TrustedDevelopmentCompletionBaselineV1 | null;
  executionBaseRevision: string;
  orchestrationPolicyVersion: string;
  policyVersion: string;
  status: "running";
}
```

**v3** (TA026):

```ts
interface DevelopmentRunCheckpointV3 {
  schemaVersion: "development-run-checkpoint/3";
  // v2 fields, plus:
  requiredRuntimeIdentity: DevelopmentRuntimeIdentityDigest;
}
```

Canonical wire grammar for `DevelopmentRuntimeIdentityDigest`:

```text
development-runtime-identity/1:sha256:<64 lowercase hex>
```

Pre-TA026 v1/v2 checkpoints omit `requiredRuntimeIdentity` (replay-compatible
absence). A v3 checkpoint MUST carry a canonical digest; decode/build fail
closed on missing, empty, wrong-version, wrong-length, uppercase-hex, or
otherwise non-canonical values (never silently synthesize null).

At a Continue-As-New boundary: `completed.length > 0`, no `activeTaskKey`,
both RunTask and CommitTask children terminal, and
`executionBaseRevision === completed[completed.length - 1].committedRevision`.
Serialized size is an explicit derived bound covering every TA015-valid
compact plan plus worst-case `TrustedTaskCompletion[]` (see
`DEVELOPMENT_RUN_CHECKPOINT_MAX_BYTES`, including TA026 identity overhead).
Capacity is proven at **initial**
campaign start before the first RunTask/CommitTask/Git side effect; the
Continue-As-New builder retains a fail-closed size assertion as defense in
depth. Fail closed — never truncate.

No `awaiting_manual_commit`. TA016 does not remain open awaiting external commit.

Eligibility (TA017/TA019): task in snapshot, not accounted by baseline∪completed,
all `dependsOn` present in that union with matching digests, sequential v1
(one trusted-completed autonomous task per Workflow Run).

### Event History / payload discipline

MAY contain: `planDigest`, repository/source revision identity, plan locator,
task keys, definition digests, dependency/order edges, compact completion proofs.

MUST NOT contain: full human-readable task bodies, full commit reports, or other
large convenience payloads. TA015 MUST fail closed before Workflow start if the
compact manifest cannot safely satisfy Temporal payload/history limits.

Continue-As-New carries only this compact checkpoint — not full definitions or
commit reports.

### Commit settlement + cancellation (TA017)

Once ReadyForCommit is accepted and autonomous CommitTask settlement begins,
that settlement is an irreversible supervisor boundary: DevelopmentRunWorkflow
MUST NOT close until the exact CommitTask child is terminal. Campaign
cancellation cannot abandon an in-flight CommitTask.

After successful settlement under cancellation:

- retain canonical `TrustedTaskCompletion`
- set `executionBaseRevision` to `committedRevision`
- close as `outcome: cancelled`, `kind: after_commit`
- never Continue-As-New; never start another RunTask

Cancellation before settlement begins closes via the pre-commit RunTask await
path without starting CommitTask.

## Identifiers

| ID | Role |
|----|------|
| Campaign Workflow ID | At-most-one active campaign per chosen binding (exact spelling deferred) |
| `002` `workflowId` | Still `lewo:v1:<repositoryKey>:<taskKey>` per task execution |
| `planDigest` + Git source binding | Plan authority (no separate planId / registry) |
| `sourceRunTaskFirstExecutionRunId` | Canonical RunTask source chain identity (002) |
| Publication Workflow ID | `lewo:publication:v1:<repositoryKey>:<planDigestHex>:<revision>:<mode>` (TA018) |

## Optional remote publication (TA018)

Local DevelopmentRun completion is authoritative. Remote publication is an
optional post-completion capability.

Trusted Client loads a closed `DevelopmentRunCampaignCompletedResult` only after
proving trusted Temporal execution provenance on the exact described source
execution: Workflow Type must be `DevelopmentRunWorkflow` (from `describe().type`,
never inferred from Workflow ID or result shape), task queue must be the canonical
orchestration queue `agent-orchestration` (from `describe().taskQueue`), the
execution must be closed (RUNNING/PAUSED/open rejected immediately; unclassifiable
statuses fail closed), and that exact closed execution's Run ID is bound before
`result()` is read. Temporal Run ID is observational binding only — not publication
domain authority. The Client then requires `outcome === "completed"` and proves
`sourceDevelopmentRunWorkflowId` equals the canonical DevelopmentRun Workflow ID
derived from `sourceRepositoryKey` + `planDigest`. A compatible result payload under
a DevelopmentRun-shaped Workflow ID is **not** sufficient if the Temporal execution
is a different Workflow Type. Publication revision comes exclusively from
`executionBaseRevision` (must equal last trusted `committedRevision`). Operator
cannot supply revision/remote/PR/credential/`publicationMode` overrides — mode
comes only from trusted Client runtime configuration. Destination authority comes
from publisher Worker configuration; `RemotePublicationExecutionAuthorityV1` is
bound before the first network mutation and includes GitHub API provider identity +
endpoint digest for `github_pr` (production API base is hard-coded
`https://api.github.com`; no production env redirection of the bearer token).

Publication state is **not** part of `DevelopmentRunCheckpoint` or
`TrustedTaskCompletion`.

## Persistence map

| Data | Home |
|------|------|
| Checkpoint / completed set | Temporal Workflow state (+ Continue-As-New) |
| Canonical task definition bytes | Immutable Git object at `planSourceRevision` |
| Task execution artifacts | Existing `002` ExecutionScopeKey stores |
| Product PostgreSQL / new SQLite / ArtifactStore for plan text | **Not used** for v1 plan authority |

## Explicitly omitted entities

No `planId`, plan registry, completion repository, campaign DB, User,
Organization, Tenant, Session, OAuthClient, ProjectBoard, Sprint,
RemoteIssueAdapter, SchedulerLease, or task-definition ArtifactStore (Git source
sufficient for v1).


### TA020 notes (data-model.md)

**Status:** accepted.

- Production `TaskContextProvider` = Git-bound TA015 authority (`GitBoundTaskContextProvider`).
- Campaign RunTask child identity = `buildDevelopmentRunTaskWorkflowId` (replay-gated).
- `taskNamedCommands` authority source = `task-named-commands/lewo-sparse-v1` (TA027; superseded `empty-v1`).

### TA027 notes (data-model.md)

**Status:** accepted.

- Trusted validation selects LEWO backend Rust family gates only when proven
  `repositoryKey === "lewo"` and paths match `touchesLewoBackendRustFamily`
  (nested `backend/` surface → `backend/Cargo.toml` via `--manifest-path`).
- Sparse per-task additions (e.g. t100 `profile_audit_outbox_t100`) live under
  `task-named-commands/lewo-sparse-v1`.
- Executor command history remains non-authoritative (RV-TEST-009 deviations only).
- At TA027, product baseline was T001–T099; blocked pre-TA027 T100 campaign is forensic
  history — do not resume.
- Reviewer probe root = `reviewerProviderStateRoot/reviewer-runtime/…` (not OS tmp).
- Local runtime role grouping: explicit `DEVELOPMENT_CAMPAIGN_ACTIVITY_WORKER_ROLES` (+ orchestration); publisher optional.

### TA026 notes (data-model.md)

**Status:** accepted.

- `development-runtime-identity/1` — Workflow-safe canonical digest
  `development-runtime-identity/1:sha256:<64 lowercase hex>` (not product HEAD).
- `development-runtime-supervisor/3` — adds `runtimeIdentity`, `repositoryKey`,
  `repositoryRoot`, `nodeVersion` to the existing PID+starttime supervisor
  lease under `LEWO_STORAGE_ROOT/runtime/supervisor.json` (mode `0600`).
- Ephemeral `runtimeInstanceId` remains correlational only; ownership requires
  process identity fencing. Dead-process / PID-reuse artifacts fail closed.
- `DevelopmentRunInput.requiredRuntimeIdentity` — optional frozen client proof
  typed as `DevelopmentRuntimeIdentityDigest` (absent on pre-TA026 histories).
  Workflow memo mirrors the same value for operators. Activity
  `assertDevelopmentRuntimeIdentity` compares to `LEWO_RUNTIME_IDENTITY`.
- Continue-As-New checkpoint `development-run-checkpoint/3` carries the exact
  frozen canonical `requiredRuntimeIdentity` across every hop. Pre-TA026 v1/v2
  checkpoints remain replay-compatible without the field. A v3 checkpoint
  cannot silently synthesize null / erase TA026 authority; non-canonical
  digests fail closed.
- Identity preimage binds complete **raw** `package.json` bytes, `package-lock.json`,
  production `tsconfig.json`, fail-closed `src/**` walk, core role manifest,
  Node version, and repository bindings. `runtimeInstanceId` is diagnostic only.
- Positive `live_current` also requires a fresh supervisor heartbeat
  (`DEFAULT_HEARTBEAT_FRESH_MS` = 30s; age in `[0, window]`, future timestamps
  fail closed) in addition to PID/starttime fencing and READY/child readiness.
- Canonical wire digest is Workflow-safe
  `development-runtime-identity/1:sha256:[0-9a-f]{64}` on all trusted boundaries.
- Identity preimage also binds the canonical `model-runtime-profile/1` digest
  (TA029). Credentials/session tokens must never enter identity.
- `development:runtime` fences build snapshot: identity before build === after
  build before spawning Workers.
- start/adopt re-prove freshness immediately before `workflow.start`.
- No new database; local-first only.

### TA029 notes (data-model.md)

**Status:** accepted.

- Schema `model-runtime-profile/1` — exact decoder; unknown keys fail closed.
  Path: `LEWO_STORAGE_ROOT/model-runtime-profile/profile.json` (file `0440`,
  dir `0700`). Canonical JSON is explicit key order + trailing newline. Digest:
  `model-runtime-profile/1:sha256:<64 lowercase hex>`.
- Role selection: `{ backend, model, reasoningEffort }`. No `provider` field.
  Forbidden: credentials, URLs, executable paths, shell snippets.
- Target reviewer: `cursor` / `grok-4.6` / `high` → Cursor CLI
  `--model cursor-grok-4.6-high`. `--mode ask --print` is defense-in-depth.
  Filesystem isolation is the LEWO bubblewrap reviewer sandbox. Cursor
  permission deny owns model-tool denial (credential/shell/web/MCP). Product
  snapshot pathnames are untrusted provider-control material. Nested Cursor
  AGENTS/rules/skills/MCP discovery means a `subject/` prefix is insufficient.
  The reviewer sees a trusted passive projection (`subject-index.json` +
  opaque `subject-data/` objects); original product rules/config/instructions
  remain reviewable DATA and never become Cursor configuration authority.
- Target executor (current proven Codex): `codex` / `gpt-5.6-terra` / `high`.
- Per-invocation provenance `model-invocation-provenance/1` stores requested
  model/effort, control-plane `invocationModel` pin, and observed model/effort
  separately. Observed fields are proven only from backend-owned structured
  metadata — never from model stdout/stderr. Observed null remains unproven.
  Never stores prompts, hidden reasoning, or tokens. Missing post-TA029
  provenance authority fails closed before model spawn. Persist failure
  refuses trusted settlement. Failed, timeout, cancelled, and spawn_error
  physical reviewer invocations persist provenance before the typed
  orchestration error is propagated. Duplicate-spawn prevention remains owned
  by the established physical-attempt journal; the provenance store owns the
  immutable invocation audit record.
- Historical audit: durable provenance is authoritative for any canonical
  taskKey. T100–T104 are only the no-argument forensic default. Codex session
  reconstruction without provenance stays restricted to that corpus and
  physical execution windows. Git commit proximity is not task identity.
- Real Cursor sandbox capability is proven without inference (`--version`,
  `status`, `models`) before a Cursor reviewer Worker is considered capable.
- `development:preflight` exposes `modelRuntime` and keeps
  `modelInference: "not_invoked"`.
- `development:runtime:status` exposes `models.executor` / `models.reviewer`.

### TA028 notes (data-model.md)

**Status:** accepted.

- `TrustedPlanTask.phaseKey` is frozen `phase-{n}` from the enclosing source
  ATX H2 `## Phase N: Title`. A peer non-phase H2 or H1 ends membership;
  nested H3+ remain inside the Phase. Phase-like malformed H2 headings fail
  closed and cannot inherit the previous phase.
  Required on `task-plan/v2`; absent only on pre-TA028 `task-plan/v1` replay rows.
- `planDigest` binds phase membership. Tampering fails integrity / resolve.
- `DevelopmentRunPauseReason` includes `phase_boundary`.
- Query field `phaseBoundary: { completedPhaseKey, nextPhaseKey, nextTaskKey } | null`
  is non-null only while `pauseReason=phase_boundary`. Pre-TA028 payloads omit it
  (decode defaults null).
- No second unbound "phase digest". TA028 itself needed no new checkpoint
  schema: phase traveled inside the frozen `TrustedPlanSnapshot` already
  carried by `development-run-checkpoint/1|2|3`. Later task/phase windows use
  v5/v6 (see current extension below).
- Checkpoint/input/resume forbid operator injection of `nextPhaseKey` /
  `nextTaskKey` / `phaseBoundary`.
- Campaign resource budgets are TA030 (`development-run-checkpoint/4`).

### TA030 notes (data-model.md)

**Status:** accepted.

- `CampaignResourceBudgetPolicyV1` (`campaign-resource-budget/1`): optional
  `maxProviderInvocationAttempts` (1..1_000_000) and/or `maxTotalTokens`
  (1..10_000_000_000). At least one dimension required. Unknown fields fail
  closed. Operator input cannot inject consumed usage.
- Digest `campaign-resource-budget/1:sha256:<hex>` is status/audit only — not
  `planDigest` and not TA026 identity.
- `CampaignResourceBudgetStateV1` is checkpoint v4 internal state: initial
  vs current policy, `policyRevision`, usage, `lastCountedChild`.
- `RunTaskResourceUsageV1` / `ModelInvocationResourceUsageV1`: attempts ≥ 0
  safe integers; tokenAccounting trusted|unavailable; unknown never zero.
  Budget-enabled campaigns require the field on each newly settled RunTask;
  absence is a supervisor invariant, not a zero consumption record.
- Provenance `model-invocation-provenance/2` adds `resourceUsage`. v1 remains
  readable and does not invent totals.
- Pause reasons: `resource_budget_exhausted`, `resource_accounting_unproven`,
  `resource_budget_threshold_reached`.
- Query `resourceBudget` is null/absent on pre-TA030 payloads.
- Frozen policy includes `stopThresholdBasisPoints` (1..10000). Default for
  new campaigns is 8000 (80%) from
  `DEFAULT_CAMPAIGN_RESOURCE_BUDGET_STOP_THRESHOLD_BPS`. Digest binds hard
  caps and the threshold. Changing 8000→7500 changes budget digest, not
  planDigest / TA026 identity.
- TA030-introduction orchestration policy `1.1.0`: `maxCorrectionAttempts=4`
  (complete passes=5). Current `1.4.0` (9 corrections, 10 complete passes) is
  required by official new-start clients **and** native
  Workflow histories (`ta030-current-orchestration-policy-v1`). `1.0.0` is
  accepted only while replaying already-recorded histories/checkpoints
  (complete passes=4). A fresh Temporal `workflow.start` is not replay.

## Current extension: phase window and continuation scope

- Optional `maxPhasesPerRun` on campaign start/adoption creates a
  `CampaignPhaseWindowStateV1` (`maxPhasesPerRun`, `completedPhasesInRun`).
  Checkpoint `development-run-checkpoint/6` carries that state through
  Continue-As-New. A pause at the configured phase edge resets its count.
  Checkpoint `/5` separately carries the optional task-count window.
- `TaskRecoveryContext` may carry `TaskContinuationScope` with source scope,
  base/tree revisions, task and definition identity, agent policy, a durable
  snapshot, and optional paired draft and validation bindings. These are
  evidence for a new scope, not permission to change frozen plan authority.
