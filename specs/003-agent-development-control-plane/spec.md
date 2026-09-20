# Feature Specification: Agent Development Control Plane

> This specification records decisions at successive acceptance points.
> Historical T099/T100 incidents and policy `1.1.0` are not current campaign
> authority. New starts require orchestration policy `1.4.0`; the accepted
> product frontier comes from the committed `development-baseline.json`, not
> from an ordinal in this document. Current operations are in
> [the orchestrator README](../../agent-orchestration/README.md).

**Feature Branch**: `main` (capability package `003-agent-development-control-plane`)
**Created**: 2026-08-10
**Status**: Architecture design (post-TA013 baseline; correction pass); **TA015
accepted**; **TA016 accepted**; **TA017 accepted**; **TA018 accepted**; **TA019
accepted**; **TA020 accepted**; **TA021 accepted**; **TA022 accepted**; **TA023
accepted**; **TA024 accepted**; **TA025 accepted**; **TA026 accepted**;
**TA027 accepted**;
**TA028 accepted**;
**TA029 accepted**;
**TA030 accepted**
**Depends on**: Stable Task Execution Plane `002-agent-orchestration` (through TA014
accepted)

## Problem statement

`002-agent-orchestration` can durably execute **one authorized task** through
validation, review, correction, `ReadyForCommit`, and explicit local commit. It does
not authorize a development campaign, select the next eligible task, or treat
mutable `tasks.md` as unrestricted ongoing authority.

Operators still need a **local-first** way to advance through a trusted task plan
on a single developer workstation without a SaaS control plane, web UI, multi-user
identity, or mandatory VPS.

## Capability boundary

```text
002-agent-orchestration = Task Execution Plane
  authorized single task → workspace → executor → validate → review → correct
  → ReadyForCommit → explicit CommitTaskWorkflow → trusted local Git commit

003-agent-development-control-plane = Development Campaign Plane
  trusted Task Plan → choose eligible task → prove exact definition digest
  → invoke 002 primitives → (TA017) trusted completion → next eligible task
```

`RunTaskWorkflow` MUST remain an execution unit for one authorized task. Plan
scheduling and project-management semantics MUST NOT move into it.

## Users / operators

| Actor | Role |
|-------|------|
| Single developer-operator | Starts/resumes/pauses one local development campaign; inspects status via CLI |
| DevelopmentRunWorkflow (trusted) | Selects eligible tasks, invokes execution plane, advances only on trusted completion |
| Executor / reviewer agents (untrusted) | Same isolation as `002`; no completion/plan authority |

## Local-first operating model

Primary topology (required for normal operation):

```text
developer laptop / workstation
  → local CLI
  → local Temporal stack
  → local LEWO Workers (002 + 003)
  → local repository / worktrees / capability roots
```

Must support a machine that:

- is operated by one human;
- has no multi-user or tenant requirements;
- may have no inbound network connectivity;
- may be offline except when a chosen model provider requires network access;
- works against repositories stored locally;
- does not require GitHub/GitLab or another remote Git provider;
- does not require a web UI;
- does not require a continuously running server outside the workstation.

Optional VPS/Ansible production remains a **secondary** profile owned by existing
`002` deployment material. It MUST NOT be required for local autonomous development.

### Offline semantics

| Layer | Network |
|-------|---------|
| Control plane / Temporal / Workers / local Git | No Internet required |
| Model provider (executor/reviewer) | Provider-specific; may require Internet |
| Remote publication (push/PR) | Optional TA018; not required for local loop |

Do not claim cloud-backed model execution works offline. A future local model
provider MAY plug in without changing core Workflow contracts (implementation
out of scope).

## Scope

### In scope (design)

- Trusted immutable Task Plan snapshot / compact manifest bound to exact Git
  `planSourceRevision` for Speckit-style `tasks.md`
- Exact task-definition resolution + digest equality before execution
- Trusted task-completion bound to successful trusted commit (TA017)
- Durable `DevelopmentRunWorkflow` supervisor for one campaign
- Sequential invocation of `RunTaskWorkflow` (TA016) and later `CommitTaskWorkflow` (TA017)
- Local CLI lifecycle for start/resume/inspect/stop
- Roadmap TA015–TA018 (TA018 optional)

### Out of scope

- Implementing runtime in this architecture pass
- User accounts, orgs, tenants, human RBAC, OAuth/OIDC
- Web application / REST control service merely to drive local runs
- Kubernetes, service discovery, distributed queues other than Temporal
- New application/control-plane database (including SQLite)
- Plan registry / `planId` as second authority; task-definition ArtifactStore when
  immutable Git source is sufficient
- Signals/polling/ledgers for temporary manual-commit synchronization
- Remote Git as authority; push/PR credentials in executor/reviewer
- Generalized project-management schema; Jira/GitHub adapters (future adapters only
  behind the same plan-authority boundary, if ever)
- High-throughput parallel task scheduling; multi-operator leader election
- Weakening `002` trust boundaries because there is one human user

## Functional requirements

| ID | Requirement |
|----|-------------|
| FR-DCP-001 | Control plane MUST treat `002` `RunTaskWorkflow` / `CommitTaskWorkflow` as the only task execution/commit primitives. |
| FR-DCP-002 | Control plane MUST NOT fold plan selection into `RunTaskWorkflow`. |
| FR-DCP-003 | Campaign authority MUST bind to a trusted plan snapshot (compact manifest + digests) from exact Git `planSourceRevision`, not repeatedly to mutable current `tasks.md` after each AI run. |
| FR-DCP-004 | Only tasks authorized by trusted plan state MAY be selected. |
| FR-DCP-005 | AI executor/reviewer MUST NOT mark tasks completed, select arbitrary future tasks, rewrite completion history, or mutate trusted plan authority. |
| FR-DCP-006 | A task MUST NOT become completed merely because executor reports success, validation passes, reviewer accepts, `ReadyForCommitResult` exists, or an agent flips `[ ]`→`[x]` in Markdown. |
| FR-DCP-007 | For the autonomous path (TA017), trusted completion MUST be causally bound to successful trusted commit of the exact accepted revision (`CommitTaskWorkflow` success). Current Temporal Run ID MUST NOT drive completion or next-task eligibility. |
| FR-DCP-008 | `DevelopmentRunWorkflow` MUST survive Worker restart via Temporal and MUST stop/pause on blocked/failure/security-invariant cases instead of guessing. |
| FR-DCP-009 | v1 MUST support one active development campaign per repository/plan binding and sequential task execution. |
| FR-DCP-010 | Durable campaign state MUST prefer Temporal Workflow state/history; no new control-plane DB. Canonical task definition bytes remain in immutable Git at `planSourceRevision`. |
| FR-DCP-011 | Event History MUST carry only compact deterministic metadata; Continue-As-New only between completed tasks with no active child, carrying compact checkpoint only. |
| FR-DCP-012 | Local CLI MUST be sufficient to start/adopt/pause/resume/inspect a campaign without a network listener accessible from another machine. Resume MUST NOT accept caller-supplied taskKey, plan digests, completions, executionBaseRevision, correlation ids, or child Workflow IDs. |
| FR-DCP-018 | Pre-control-plane legacy completions MAY be adopted only via an explicit human-reviewed baseline artifact bound at the same exact `planSourceRevision` as the plan. Markdown checkbox state is NOT completion authority. Baseline entries MUST NOT be synthesized as `TrustedTaskCompletion`. |
| FR-DCP-019 | Retry-safe blocked/failed RunTask outcomes MUST enter a durable resumable PAUSED campaign state that preserves plan/baseline/TA017 completions. Security and orchestration-invariant failures MUST remain terminal. |
| FR-DCP-013 | Optional remote publication (TA018) MUST use a separate credential/trust boundary and MUST NOT be required for local autonomy. |
| FR-DCP-014 | TA016 MUST close with a typed ReadyForCommit (or non-success) campaign result and MUST NOT remain open awaiting external commit. TA017 adds supervisor-invoked commit + next-task advancement. |
| FR-DCP-015 | Before `RunTaskWorkflow`, trusted code MUST resolve the exact canonical task definition from the bound Git plan source and prove `digest(definition) == TrustedPlanTask.definitionDigest`; otherwise fail closed. |
| FR-DCP-016 | `planSourceRevision` (definition freeze) MUST remain distinct from `executionBaseRevision` (implementation base). |
| FR-DCP-017 | Plan authority identity is `planDigest` + Git source binding; no authoritative `planId`. |
| FR-DCP-020 | After a task is trusted-settled (CommitTask success, TrustedTaskCompletion, required checkout-synchronization proof), the campaign MAY Continue-As-New into the next eligible task only when its frozen `phaseKey` matches or a configured phase window still permits crossing this boundary. Otherwise a different next-phase task MUST pause with `pauseReason=phase_boundary` and MUST NOT start `RunTaskWorkflow` until explicit operator resume. Resume MUST NOT inject taskKey/phaseKey. Missing/ambiguous phase membership on a TA028-native plan MUST fail closed. Pre-TA028 snapshots without frozen phaseKey MUST NOT manufacture phase-boundary proof. TA030 resource continuation and an optional task-count limit are evaluated at the same post-settlement boundary and take precedence over `phase_boundary`. |

### Single-task atomicity (operational clarification of FR-DCP-009)

The autonomous campaign MAY know and inspect the whole product plan, surrounding
phases, dependencies, previous tasks, and future tasks for **context**.

However each execution / review / commit cycle owns **exactly one** selected
task (`taskKey` + `definitionDigest`). There is no phase-level execution
authority, no taskKey array, and no multi-task ReadyForCommit /
TrustedTaskCompletion / CommitTask.

```text
select one eligible task
  → one RunTaskWorkflow
  → one accepted revision
  → one CommitTaskWorkflow settlement
  → one TrustedTaskCompletion
  → Continue-As-New / safe boundary
  → only then may the next eligible task start
```

The campaign MAY continue automatically to the next task after a successful
commit. No human stop between every successful task is required. The invariant
is atomicity, not manual advancement.

Context (including neighboring/future task text) does not grant execution
authority. Previously accepted code MAY be modified when necessary for the
current task when the change is minimal, justified in existing implementation
evidence fields, and regression-safe; unjustified cross-task work is a
reviewer scope violation. Broad regression validation commands remain evidence
for the current task only and do not imply multi-task completion.

## Task-definition authority

```text
TrustedPlanSnapshot
    ↓
taskKey + definitionDigest
    ↓
trusted resolution from (sourceRepositoryKey, planSourceRevision, sourcePlanLocator, taskKey)
    ↓
digest equality proof
    ↓
RunTaskWorkflow authorization/input
```

Checkbox-only edits may remain non-authoritative when canonicalization excludes
checkbox state. Content drift of a future task’s definition requires future
explicit trusted rebind/replan; v1 fails closed.

### TA015 implementation decisions (implementation complete; accepted)

| Topic | Decision |
|-------|----------|
| Supported syntax | Speckit single-line `- [ ] Tnnn [P]? [USn]? … (depends: …)` only |
| taskKey mapping | Speckit `T123` → orchestration `t123` (existing KEY_PATTERN) |
| Canonicalization | `task-definition/speckit-v1`; checkbox excluded; `[P]`/story/instruction/dependsOn included |
| Plan digest | `task-plan/v1` (legacy, no phaseKey) or TA028 `task-plan/v2` (every task carries frozen `phaseKey`); no `planDigest` in preimage |
| Git seam | argv `git cat-file` on `<commit>:<locator>`; never working-tree post-bind |
| Dependencies | Explicit `(depends:)` only; document ordinal as stable order; cycles fail closed |
| Bounds | max 512 tasks, 64 depends/task, 512 locator bytes, 2 MiB source, 256 KiB compact manifest |
| Persistence | None in TA015 — binder returns `TrustedPlanSnapshot` to trusted caller |
| Module | `agent-orchestration/src/plan/` (pure/domain + trusted Git adapter) |

## Completion invariant (TA017 autonomous path)

```text
authorized task execution (002)
  → ReadyForCommit
  → CommitTaskWorkflow (supervisor-invoked; irreversible settlement scope)
  → successful trusted commit
  → canonical TrustedTaskCompletion
  → checkout synchronization proof (TA025, when required)
  → continuation stop policy (TA028 phase boundary; operator pause first)
  → next-task eligibility | phase_boundary pause | campaign completed | cancelled-after-commit
```

Canonical completion fields: see [data-model.md](data-model.md). `commitRunId` and
`completedAtUtc` are not completion authority.

**Completion provenance (TA019):** two distinct sources feed eligibility and MUST
NOT be conflated:

| Source | Created by | Authority for |
|--------|-----------|----------------|
| `TrustedTaskCompletion` | Successful `CommitTaskWorkflow` inside this campaign (TA017) | Autonomous next-task eligibility; campaign `completed[]` |
| `TrustedDevelopmentCompletionBaselineV1` (legacy adoption) | Human-reviewed `development-completion-baseline/1` bound at the adopt-time `planSourceRevision` (`development:adopt`) | Eligibility projection only — never appears in `completed[]`, never a synthesized `TrustedTaskCompletion` |

Eligibility for the next task is the **union** of the baseline projection and
`completed[]`; campaign `completed[]` and any returned `completionBaseline`
provenance field remain visibly distinct in every campaign result.

**Commit settlement cancellation:** once ReadyForCommit is accepted and autonomous
CommitTask settlement begins, DevelopmentRunWorkflow MUST NOT close until that
exact CommitTask child is terminal. Campaign cancellation cannot abandon an
in-flight CommitTask. After successful settlement under cancellation, the
campaign closes as `cancelled` / `kind: after_commit` retaining
TrustedTaskCompletion — never Continue-As-New, never another task.

## TA016 terminal behavior

```text
TrustedPlanSnapshot
  → select one eligible task
  → exact definition proof (TrustedTaskExecutionAuthority)
  → RunTaskWorkflow (campaign-authorized child)
  → typed terminal (incl. ReadyForCommit)
  → DevelopmentRunWorkflow closes with typed campaign result
     (ReadyForExplicitCommitResult when ReadyForCommit)
```

TA016 does not commit.
TA016 does not advance to the next task.
TA016 does not wait for manual commit.

External/manual `CommitTaskWorkflow` may still be used by the operator after
TA016 (`workflow:commit` with `sourceRunTaskWorkflowId` /
`sourceRunTaskFirstExecutionRunId`), but the supervisor does **not** observe it
via Signals, polling, or a temporary ledger.

## Acceptance criteria (design)

| ID | Criterion |
|----|-----------|
| AC-DCP-001 | Spec separates execution plane (`002`) from campaign plane (`003`). |
| AC-DCP-002 | Trusted plan snapshot is a compact Git-bound manifest; Speckit-`tasks.md`-first. |
| AC-DCP-003 | Exact definition digest proof required before execution. |
| AC-DCP-004 | Completion invariant rejects agent Markdown checkbox edits and current Run ID as authority. |
| AC-DCP-005 | Supervisor design is sequential, single-campaign, local-first; TA016 closes at ReadyForCommit. |
| AC-DCP-006 | Roadmap TA015–TA018 is explicit; TA018 optional. |
| AC-DCP-007 | Explicitly excludes SaaS multi-user control-plane components and second planId authority. |
| AC-DCP-008 | No new database; no manual-commit sync protocol in TA016. |

## Non-goals reminder

This pass establishes authority only. No Workflows, Activities, package
dependencies, Ansible changes, or VPS access are performed here.


## TA020 — Real Product Campaign Runtime Readiness

**Status:** accepted.

Accepted TA014–TA019 remain unchanged. TA020 closes real-runtime gaps discovered
by the first Learning Words DevelopmentRun campaign and defines the normal local
operating model:

- Production workspace Workers MUST inject `GitBoundTaskContextProvider` (fail-closed `UnavailableTaskContextProvider` remains the default when unwired).
- `loadTaskContext` receives compact `TrustedTaskExecutionAuthority`; `reportTaskId` comes only from proven `canonical.sourceTaskId`.
- DevelopmentRun children use campaign-scoped Workflow IDs (`lewo:development-task:v1:…`) under patch `ta020-campaign-run-task-id-v1` so a failed legacy `lewo:v1:…` execution cannot permanently block a later campaign for the same logical task.
- Reviewer Codex capability probes MUST place the positive readable view under the reviewer capability root (never OS `/tmp`), preserving `:tmpdir` / `:slash_tmp` deny.
- Ordinary local operation is **one runtime terminal** (`development:runtime`) plus **one operator/client terminal** — not eight manual Worker tabs.
- Core campaign Workers are the explicit set: orchestration, workspace, executor, validation, report-validator, reviewer, commit. Publisher remains optional (`--with-publisher`).
- Operators SHOULD run baseline-aware `development:preflight` (same trusted plan + baseline bind as `development:adopt`) before `development:adopt` (no model inference).

## TA021 — Local Development Operator CLI Defaults Parity

**Status:** accepted.

TA014–TA020 remain accepted. TA021 is a post-acceptance correction: the first
real post-TA020 operator run showed `development:preflight` applied non-secret
local defaults while `development:adopt` did not, failing closed on
`LEWO_REPOSITORY_KEY` before Workflow start.

- Local operator CLIs MUST share one composition boundary (`applyDevelopmentOperatorEnvironment`) so preflight/start/adopt/pause/resume/query/result resolve identical non-secret defaults when mode is absent or `development`.
- `LEWO_RUNTIME_MODE=production` MUST NOT receive synthesized development repository/storage/backend/commit defaults; missing production configuration fails closed.
- Explicit non-empty environment values MUST win over local defaults.
- Config/environment resolution remains before Temporal DevelopmentRun start (invalid config → no Workflow start, no model call, no Git mutation).
- Product authority (plan/baseline/T097) is unchanged by TA021.

## TA022 — Executor Outcome Contract Parity & Render Diagnostics

**Status:** accepted (after correction pass #1 and correction pass #2).

TA014–TA022 are accepted. TA022 is a post-acceptance correction discovered by
the first real T097 product campaign: both Codex renders wrote syntactically
valid `draft_ready` outcome files, but production prompt empty-array guidance
allowed string shorthand in `requirementMapping` / `deviations` while the strict
decoder required structured objects → `render_invalid` → `execution_draft_invalid`.
Human acceptance followed only after correction passes #1 and #2.

- Production executor and correction instructions MUST share one canonical
  protocol-description builder (`buildExecutorOutcomeProtocolDescription`) that
  states exact nested shapes for `executor-agent-outcome/2` /
  `executor-draft-report-content/1` (including a complete non-empty example).
- The populated production example MUST be built from the assigned `taskKey`
  (no foreign-task / product-specific contamination across tasks).
- The example MUST be policy-semantically valid: generatedArtifacts are
  generator-produced only; repository-mandatory gates (e.g. `git diff --check`
  when textual changes exist) MUST NOT be shown as `not_run` in a draft_ready
  example (`not_run` only on explicitly optional synthetic commands).
- Contract-parity proofs MUST decode the example **extracted from the actual
  production prompt**, not only a standalone constant.
- The strict decoder MUST NOT be weakened to accept scalar/string shorthand.
- Soft protocol failures MUST expose a closed class:
  `outcome_missing` | `malformed_json` | `schema_invalid`.
- Bounded diagnostics (attempt ids, class, byte length, SHA-256, optional closed
  decoder category) MAY appear on `render_invalid` Activity results and durable
  storage; raw outcome JSON / stdout / secrets / prompts MUST NOT be persisted.
- Durable diagnostic persistence MUST be same-byte idempotent and conflict /
  corrupt fail-closed (no silent last-writer-wins overwrite).
- Diagnostic read MUST distinguish genuine absence (`null`) from corrupted or
  untrusted diagnostic storage (containment/symlink/path-integrity / I/O →
  fail closed; never collapse unsafe storage to absent).
- Canonical protocol example commands other than repository-global policy
  examples (e.g. `git diff --check`) MUST be synthetic placeholders; production
  prompts MUST NOT embed unrelated concrete subsystem commands.
- Pre-TA022 `{ kind: "render_invalid" }` Event History MUST remain replayable.
- Old paused `aaecdefe…` campaign MUST be preserved and MUST NOT be resumed after
  main advances; a new campaign must be adopted from the post-TA022 HEAD.
- Out of scope: `development:query` CLI flag inconsistency; publication; T097
  product content; Temporal history reset.

### Correction pass #1

Addresses blocking production-prompt defects: task-specific canonical example
contamination, invalid generatedArtifacts teaching (`manual` / migration), and
invalid draft_ready `git diff --check` = `not_run`. Required before acceptance.

### Correction pass #2

- Diagnostic read: only genuine absence returns `null`; containment/symlink/
  path-integrity failures, corruption, and unexpected I/O fail closed (never
  collapsed to absent).
- Canonical protocol example commands (other than repository-global policy
  examples such as `git diff --check`) are synthetic placeholders only — no
  unrelated concrete subsystem commands (e.g. `npm --prefix agent-orchestration
  run test:unit`).
- Required before acceptance; TA022 is now **accepted**.

## TA023 — Reviewer Result Contract Parity & Runtime Protocol Diagnostics

**Status:** accepted (after correction pass #1 and correction pass #2).

TA014–TA022 remain accepted. TA023 is a post-acceptance correction discovered by
the next real T097 product campaign after TA022: both reviewer renders returned
syntactically valid JSON with `verdict=accepted` and empty findings, but nested
`commands_reviewed` / `residual_risks` shapes violated the authoritative schema
→ `review_result_invalid` (not an implementation rejection). T097 itself was
**not** accepted as a product task.

- Production reviewer instructions MUST share one canonical protocol-description
  builder (`buildReviewerResultProtocolDescription`) that states exact nested
  shapes for review-result schema `1.0.0`, including complete populated examples
  for **accepted**, **changes_required**, and **blocked**.
- Populated examples MUST use the current report `task_id` / `policy_version`
  only (no foreign-task / product-specific contamination).
- Contract-parity proofs MUST validate examples **extracted from the actual
  production prompt** via `validateReviewResultBytes`.
- The strict schema/validator MUST NOT be weakened to accept `basis` / `source`
  aliases, `reported_passed`, residual-risk string shorthand, or missing field
  synthesis; `additionalProperties: false` remains; review render budget remains 2.
- On every `review_result_invalid` Activity outcome, the report-validator MUST
  derive and return a bounded `protocolDiagnostic` (and persist it under the
  dedicated `reviewer-protocol-diagnostics` capability — **not**
  `reviewer-attempts`) keyed by `executionScopeKey` + `logicalReviewAttempt` +
  `renderAttempt`. Diagnostics MUST use closed failure classes
  (`malformed_json` | `schema_invalid`) and closed `decoderCategories` (including
  distinct `task_identity`, `policy_version`, and trusted-context
  `verdict_invariant`). Classification MUST come from the exact validation branch
  (plus raw schema inspection), never free-form rejection message parsing.
- `reviewer-attempts` MUST remain reviewer-owned / owner-only (spawn claims).
  report-validator MUST NOT receive RW on `reviewer-attempts`.
- Diagnostic derivation MUST use the already-verified candidate bytes from the
  typed rejection; it MUST NOT catch-all re-read artifact bytes and downgrade
  digest/containment/I/O failures into `review_result_invalid`.
- Durable diagnostic persistence MUST be same-byte idempotent and conflict /
  corrupt / symlink / unexpected-I/O fail-closed; genuine absence returns null.
- Pre-TA023 `{ kind: "rejected", code }` Activity results MUST remain decodable;
  old Event Histories remain replayable; optional diagnostics MUST NOT alter
  render retry admission.
- Verbatim live reviewer payloads MUST NOT be committed as Git fixtures; forensic
  metadata-only records are allowed.
- Old paused `ea0563b4…` campaign MUST be preserved and MUST NOT be resumed after
  main advances; a new campaign must be adopted from the post-TA023 HEAD.
  (T097 from that campaign remains historical candidate/reviewer evidence only —
  not product-accepted.)
- Out of scope: executor protocol (TA022); publication; T097 product content;
  Temporal history reset; increasing review render budget.

## TA024 — Implementation Report Assembly Contract Parity & Runtime Diagnostics

**Status:** accepted (after correction pass #1).

TA014–TA023 remain accepted. TA024 is a post-acceptance control-plane correction
discovered by the first real post-TA023 T097 campaign (`5d651568…`): executor
`draft_ready` and deterministic validation `passed`, but
`validateImplementationReport` rejected the assembler output with
`implementation_report_invalid` before reviewer/CommitTask. T097 from that
campaign remains **not** product-accepted / not committed.

### Accepted invariants

- Production assembler and `validateImplementationReportBytes` have contract
  parity for completed / blocked_external / executor_blocked sources.
- Untrusted draft `deviations[].rule_id` MAY be freeform narrative; final
  `.agent` reports retain `rule_id` only when it is a known production
  `RV-*` policy id (omit unknown ids). Schema remains strict.
- Final `.agent commands[]` trust-bearing fields derive from trusted
  ValidationGateEvidence, not executor `commandsAttempted` narrative.
- Cross-field diagnostic categories are branch-typed
  (`ImplementationCrossFieldIssue { category, message }`); no implementation
  message→category parser. AJV categories use structured keyword/instancePath.
- `implementation_report_invalid` MAY carry bounded
  `implementation-report-protocol-diagnostic/1` (metadata only; no second
  artifact read; no raw payload in Temporal).
- Strong failure precedence preserved (`artifact_digest_mismatch`,
  `review_revision_mismatch`, `orchestration_invariant_failed`,
  `agent_policy_version_mismatch`, containment/I/O fail-closed).
- Activity decoder accepts `protocolDiagnostic` only when
  `code == implementation_report_invalid`; pre-TA024 `{ kind, code }` remains
  decodable; replay corpus green.
- Verbatim live assembled-report JSON MUST NOT be committed as Git fixtures.
- Campaigns `5d651568…`, `ea0563b4…`, `aaecdefe…` remain preserved and MUST
  NOT be resumed; next real campaign MUST be newly adopted from post-TA024 HEAD.
- Out of scope (separate): CLI `development:result` vs RunTask type confusion.

### Correction pass #1 (retained)

Cross-field diagnostic categories MUST be branch-typed
(`ImplementationCrossFieldIssue { category, message }`), never derived from
free-form rejection message text. `implementationCategoryFromCrossFieldMessage`
is removed for the implementation path. Activity decoder MUST reject
`protocolDiagnostic` when `code !== "implementation_report_invalid"`.

## TA025 — Checked-out Target Ref Synchronization after Autonomous Commit

**Status:** TA025 accepted.

TA014–TA024 remain accepted. TA025 is a post-acceptance control-plane correction
discovered after the first successful real autonomous product commit:

- Campaign: `lewo:development:v1:lewo:318e5297416a1c20361ed48b267e9ef220e418cf05999482d3522defcf4ab506`
- T097 product-accepted and committed at `6ba51c30bf06503c6cd583698fbafd28dcbf4d20`
  (`chore(agent): apply t097`)
- T098 product-accepted and committed at `ca3e374387b4d5273506d17fa6bfa0fb2a409179`
  (`chore(agent): apply t098`) — same stale-checkout pattern recurred before
  TA025 landed
- TA023 / TA024 live PASS; TA024 commit tip before T097:
  `376b63a1d5c00bfbf4c4b12ba10349b906266a27`
- After CommitTask: `refs/heads/main` / HEAD advanced while the primary
  checkout index/worktree remained at the pre-commit tree. Not operator
  modification.
- No operator data was lost. The campaign was intentionally operator-paused at a
  safe boundary before further autonomous advancement. Do **not** resume it,
  rerun T097/T098, or start T099 from that campaign as next-task authority
  until trusted adoption baseline advancement is completed separately.

### Accepted invariants (implementation)

- Commit authority remains `git commit-tree` of the exact accepted TreeRevision
  + `git update-ref` CAS. Never `git add && git commit`. Never derive the
  trusted tree from index/worktree.
- After successful target-ref settlement, CommitTask observes checkout sync via
  structured Git plumbing (`git show-ref --verify --hash` for target-ref
  settlement authority, then `git worktree list --porcelain`, `diff-index`,
  `diff-files`, `read-tree -u -m OLD NEW`) — never free-form `git status` text.
- Sync outcomes are typed: `not_required` | `synchronized` | `failed{failureCode}`.
- Every successful sync outcome and every `coherent: true` resume proof implies
  configured `targetRef ==` the committed / expected revision. Zero matching
  worktrees alone never grants success when the ref drifted
  (`checkout_target_ref_mismatch`) or is absent (`checkout_unavailable`).
  Production workflows never auto-roll the target ref backwards to repair drift.
- Resume prove Activity input freezes CommitTask semantic authority:
  `sourceRepositoryKey` (plan), `targetRef` (exact `CommittedResult.targetRef`),
  `expectedCommitRevision` (completion). Current Worker config must match those
  fields or return `checkout_configuration_mismatch` (campaign remains PAUSED).
  Worker ambient `targetRef` must never silently substitute for the frozen
  input. Resume signals remain authority-free.
- Under patch `ta025-checkout-target-sync-v1`, ABSENT `checkoutSynchronization`
  on a successful CommittedResult is UNPROVEN (not positive `not_required`):
  retain TrustedTaskCompletion, advance executionBaseRevision, PAUSE
  `checkout_synchronization_required`, resume via prove. Explicit
  `synchronized` / `not_required` may advance; explicit `failed` pauses.
  Pre-TA025 decode may still synthesize `not_required` for replay/cache
  compatibility only (`hasExplicitCheckoutSynchronization` on the raw wire).
- Successful commit + failed sync MUST NOT fabricate commit failure, roll the
  target ref backwards, or retry ambiguous ref mutation. TrustedTaskCompletion
  is retained; DevelopmentRun (patch `ta025-checkout-target-sync-v1`) enters
  application PAUSED with `pauseReason=checkout_synchronization_required` and
  MUST NOT start the next RunTask until resume-time coherence proof succeeds.
  If parent cancellation was requested during irreversible settlement,
  TA017 cancelled-after-commit closes instead of entering the TA025 pause loop.
- Never `reset --hard` over unproven dirty checkouts; never delete untracked
  files; never overwrite operator changes. TOCTOU: `read-tree` refuses dirty /
  conflicting paths under the index lock.
- Multi-worktree: synchronize the unique worktree whose `branch == targetRef`,
  or fail closed on ambiguous / prunable / containment-unsafe identity.
- Pre-TA025 histories retain prior deterministic behavior (Temporal patch gate).
  Pre-TA025 `CommittedResult` without `checkoutSynchronization` remains
  decodable.
- Out of scope for the TA025 correction itself: resuming the live paused
  campaign; product task content; publication; Temporal history rewrite;
  advancing the trusted development completion baseline past T096.

## TA026 — Development Runtime Identity & Freshness Gate

**Status:** accepted.

TA014–TA025 remain accepted. TA026 closes the post-T099 control-plane defect:
`development:preflight` could return `ok: true` with `workerLiveness =
"not_claimed"` while a stale live `development:runtime` (loaded before later
control-plane commits such as TA025) executed the campaign. The T099 product
commit is retained and valid; checkout settlement used pre-TA025 Worker code.

**Historical vs current disposition:** immediately after T099 the affected
campaign was application-PAUSED (`after_commit_before_next`). After forensic
export, the operator retired/terminated both remaining pre-TA026 DevelopmentRun
executions (`318e5297…` / `380df163…`) with reason
`retire_pre_ta026_campaign_after_forensic_export`. Those campaigns MUST NOT be
resumed or reused. Future product work MUST use a new TA026-protected campaign.
T099 product acceptance and baseline advancement past T098 remain separate.

- A versioned deterministic **runtime identity** (`development-runtime-identity/1`)
  MUST be derived from control-plane implementation authority (agent-orchestration
  `src/`, package/lock authority, core role queues, Node version, repositoryKey,
  repositoryRoot) — not file mtimes, not product-only HEAD.
- `development:runtime` MUST bind that identity to the **live** supervisor
  generation (supervisor state schema `development-runtime-supervisor/3`,
  PID+starttime fencing, `LEWO_RUNTIME_IDENTITY` injection, READY only when all
  required core roles are ready; revoke positive READY on required child loss).
- `development:preflight`, `development:adopt`, and `development:start` MUST
  share the same fail-closed freshness proof. Successful executable preflight
  MUST report `workerLiveness = "live_current"` (never `not_claimed`).
- Typed rejection codes MUST distinguish absent / stale / incomplete /
  configuration mismatch / unreadable / identity unverifiable cases.
- Campaign start MUST freeze the proven identity into DevelopmentRun input (and
  memo) and Activity-assert it under Temporal patch `ta026-runtime-identity-v1`
  without nondeterministic filesystem checks inside Workflow code. Every
  Continue-As-New hop of a TA026 campaign MUST carry the exact frozen identity
  in checkpoint `development-run-checkpoint/3` and re-assert before task work.
- Positive live freshness MUST require a fresh supervisor heartbeat in addition
  to PID/starttime fencing, READY, required children, and identity match.
- Stale supervisor artifacts from dead processes MUST fail closed.
- Out of scope: resuming/reusing retired pre-TA026 campaigns; advancing baseline
  past T098; starting T100; product task content; redesigning CommitTask
  checkout semantics.

## TA027 — Trusted Validation Gate Authority

**Status:** accepted.

TA014–TA026 remain accepted. TA027 closes the real T100 campaign defect where
trusted validation selected only `git diff --check` while executor-run Cargo
checks remained unmatched descriptive history (RV-TEST-009), producing an
unsatisfiable correction loop (`correction_limit_exceeded`).

**Product state at TA027 acceptance:** T099 was accepted; trusted baseline was T001–T099;
product T100 is **not** accepted; no T100 product commit exists. The blocked
pre-TA027 T100 campaign (`d91f4a405a6a206c…`) is forensic history and MUST NOT
be resumed, adopted, or reused.

### Normative requirements

- Trusted validation command authority MUST be **repository-bound**. LEWO
  backend Rust family gates that target `backend/Cargo.toml` MAY be
  auto-selected only when the proven configured `repositoryKey === "lewo"` and
  changed paths belong to the explicit LEWO `backend/` authority surface.
  Missing `repositoryKey` MUST NOT default to `"lewo"`. Foreign repositories
  MUST NOT receive LEWO nested-backend Cargo gates merely because paths look
  like Rust workspaces.
- For LEWO backend Rust path changes, trusted validation MUST select
  scope-appropriate family gates (formatter check, compilation/check, Clippy
  with warnings denied, architecture regression filter) against the nested
  backend workspace without shell `cd`.
- Sparse exact task gates (for example t100 `profile_audit_outbox_t100`) MUST
  come only from repository-owned taskNamedCommands authority
  (`task-named-commands/lewo-sparse-v1`), never from model/task prose parsing.
- Validator-executed gates MUST become `ValidationResult.gates[]` and
  `ImplementationReport.commands[]` with durable digest-bound logs.
  Executor/model command history remains diagnostic/deviation evidence only
  (RV-TEST-009) and MUST NOT replace trusted gate authority.
- Cargo command grammar MUST be a closed typed parser: fail closed on shell
  metacharacters, absolute/`../` manifests, symlink escape, environment-prefix
  injection, and unsupported required identities.
- Preflight/task-context observability MUST expose the trusted authority
  version and sparse taskNamedCommands for operators (not a model-controlled
  command surface).
- Out of scope for TA027: accepting product T100; advancing the baseline beyond
  T099; resuming the retired pre-TA027 T100 campaign; starting Temporal /
  development runtime; product source changes under `backend/`.

## TA029 — Model runtime profiles

**Status:** accepted.

Role, backend, model, and reasoning effort are distinct:

| Concept | Meaning |
|---------|---------|
| role | `executor` \| `reviewer` |
| backend | `codex` \| `cursor` (peer backends; Cursor is not "provider=xai") |
| model | backend-specific logical identifier (e.g. `grok-4.6`, `gpt-5.6-terra`) |
| reasoningEffort | backend/model-compatible effort (`high` for the trusted Grok pin) |

Trusted operator profile `model-runtime-profile/1` lives under
`LEWO_STORAGE_ROOT/model-runtime-profile/profile.json` (mode `0440`). It contains
no credentials, URLs, executable paths, or shell snippets. The canonical digest
`model-runtime-profile/1:sha256:<hex>` participates in TA026 runtime identity.

Target reviewer configuration (after human `development:models init`):

- backend = `cursor`
- model = `grok-4.6`
- reasoningEffort = `high`
- Cursor CLI catalog pin = `--model cursor-grok-4.6-high`
- `--mode ask` is documented read-only exploration (defense-in-depth).
  Filesystem safety is the LEWO bubblewrap reviewer sandbox (required in
  development too): sealed reviewer view RO, bounded output RW, no repository /
  HOME / storage-root mount. Ask-mode help text is not a readable-root proof.
- Cursor permission deny (installed grammar `Shell(*)` / `Write(*)` /
  `WebFetch(*)` / `Mcp(*:*)` / `Read(<auth-file>)`) owns model-tool denial on
  top of bubblewrap. Provider process network is retained for Cursor API
  transport and is distinct from model WebFetch/shell/MCP.
- Project Cursor configuration cannot become provider authority: reviewer
  `--workspace` is a trusted passive projection (`subject-index.json` +
  opaque `subject-data/` objects + `evidence/`). Nested Cursor auto-discovery
  (AGENTS.md at any depth, CLAUDE.md, `.cursor/rules|skills`, `.agents` /
  `.claude` / `.codex` skills, project/nested MCP and cli-config) means a
  `subject/` prefix alone is insufficient. Product snapshot pathnames are
  untrusted provider-control material and never become physical Cursor
  workspace paths. Original product rules/config/instructions remain
  reviewable DATA via the trusted index. Installed CLI 2026.08.25-3e8eec8
  does not document `--disable-project-configs`.
- Per-physical-invocation provenance includes failed, timeout, cancelled, and
  spawn_error reviewer attempts. Provenance is persisted after process
  settlement and before typed error mapping or trusted review publication.
  Duplicate-spawn prevention remains owned by the physical-attempt journal,
  not the provenance store.
- Real Cursor sandbox capability (`agent --version`, `agent status`,
  `agent models`) is proven without inference before a Cursor reviewer Worker
  is considered capable.
- Post-TA029 model invocations require provenance authority before spawn.
  Persistence failure refuses trusted settlement. `development:models audit
  --task-key <canonical>` audits any future task via durable provenance;
  T100–T104 are only the no-argument forensic default. Codex session
  reconstruction without provenance stays restricted to that forensic corpus.

Grok 4.6 is routed **through Cursor**. There is no direct xAI backend,
`XAI_API_KEY`, `api.x.ai`, or Codex xAI custom provider.

Codex remains a first-class backend for both roles. Executor may later select
Cursor through the same schema.

Operator interface:

```text
npm --prefix agent-orchestration run development:models -- show
npm --prefix agent-orchestration run development:models -- init \
  --executor-backend codex --executor-model gpt-5.6-terra \
  --executor-reasoning-effort high \
  --reviewer-backend cursor --reviewer-model grok-4.6 \
  --reviewer-reasoning-effort high
npm --prefix agent-orchestration run development:models -- set \
  --role reviewer --backend cursor --model grok-4.6 --reasoning-effort xhigh
npm --prefix agent-orchestration run development:models -- audit
```

`show` works before initialization (legacy/unproven only; never writes).
Role-specific `set` refuses if the profile is absent or corrupt.
Capability is proven against only the selected backends before persist.

Model changes require: runtime stopped → `development:models init|set` → new runtime
identity → `development:runtime` → `development:preflight` → campaign action.
`init`/`set` never restart the runtime.

Campaigns freeze TA026 `runtimeIdentity` (Continue-As-New preserves it), which
transitively freezes backend+model+effort per role. Historical audit reports
requested vs observed; observed values come only from backend-owned structured
metadata (never model stdout). Unproven effort stays unproven. Default-high is not
trusted authority for reproducibility. Durable `model-invocation-provenance/1`
is authoritative for any canonical taskKey. Codex sessions without durable
provenance are bound only inside a physical executor/correction window for the
legacy T100–T104 forensic corpus — never by proximity after `apply tN` commits.

## TA028 — Phase-bounded campaign execution & stop policy

**Status:** accepted.

TA014–TA027 remain **accepted**. TA029 remains **accepted**.

At TA028 introduction, a DevelopmentRun campaign could continue autonomously
only **within the same frozen trusted phase**, then paused before the first task
of the next phase. The later optional phase window described below permits a
bounded number of trusted phase crossings without changing task eligibility.

Phase membership is Task Plan Authority, not a diagnostic:

- Extracted at bind from the authorized Speckit source. A Phase is the
  enclosing valid ATX H2 `## Phase N: Title` → canonical `phaseKey` `phase-{n}`.
  A peer non-phase H2 or H1 terminates membership. Nested H3+ headings remain
  inside the Phase. Phase-like malformed H2 headings fail closed and cannot
  inherit the previous phase.
- The human title is not identity (titles may collide).
- `phaseKey` participates in `task-plan/v2` canonicalization and therefore in
  `planDigest`.
- Never accepted from executor/reviewer/model output, working-tree HEAD,
  resume CLI, or environment variables.
- Missing, ambiguous, or malformed phase membership on a TA028-native plan
  fails closed. Mixed v1/v2 task rows fail closed.

Stop-policy evaluation occurs only after:

```text
RunTask (exactly one selected task)
  → ReadyForCommit
  → CommitTask success / TrustedTaskCompletion
  → TA025 checkout-synchronization proof (when required)
  → latched operator pause (when requested)
  → selectEligibleTask(next)
  → campaign resource-budget check (TA030; skipped when no next task)
  → evaluateCampaignContinuationPolicy
```

Resource-budget exhaustion/unproven takes precedence over `phase_boundary`
when both would apply. The budget is a **continuation** budget: the current
task may overshoot; no next task starts.

Out of scope for TA028 itself: dollar/time/per-role/hard-request budgets.
TA030 implements campaign invocation/token continuation budgets at this
boundary.

Precedence (stronger states win; `phase_boundary` does not rewrite them):

1. hard terminal / cancel-after-commit / orchestration invariant
2. blocked / retry-safe failed pause
3. `checkout_synchronization_required`
4. explicit operator pause (`after_commit_before_next` / `operator_requested`)
5. `resource_accounting_unproven` (TA030)
6. `resource_budget_exhausted` (TA030)
7. `phase_boundary` (TA028 default; later bounded by the phase window)
8. same-phase Continue-As-New
9. campaign completed when no next eligible task exists

The list above records TA028's original precedence. Current task-window and
phase-window ordering is specified in the post-TA030 extension below.

While paused at a phase edge, query status exposes:

- `campaignStatus=paused`, `stage=PAUSED`, `pauseReason=phase_boundary`
- `activeTaskKey=null`, `resumeAllowed=true`
- bounded `phaseBoundary: { completedPhaseKey, nextPhaseKey, nextTaskKey }`
  from the frozen snapshot only

Existing `development:resume` (workflow-id only) authorizes continuation into
the already frozen next phase. No separate "continue phase" command. No
taskKey/phaseKey injection.

Adoption/start may begin mid-phase or at a phase edge: the operator-selected
first task starts. Phase-boundary policy applies **between** autonomous
settlements, not retroactively before the campaign's first selected task.

Pre-TA028 campaigns/checkpoints without frozen `phaseKey` remain replayable and
MUST NOT be claimed to have TA028 phase-boundary protection. The live paused
T100–T104 campaign is not retrofitted.

Out of scope: dollar/cost/time/quota/context/task-count/daily budgets;
TA029 redesign; product T100–T104 acceptance. Campaign invocation/token
continuation budgets are TA030.

Coverage: `agent-orchestration/test/TA028-coverage.md`.

## TA030 — Campaign token & model-invocation budget

**Status:** accepted.

TA028 remains **accepted**. TA029 remains **accepted**.

Intended mixed runtime profile for capability analysis (not the reversed
TA029 fixture):

- executor = Cursor / grok-4.6 / high (Grok is Cursor-only; no xAI backend)
- reviewer = Codex / gpt-5.6-terra / high

The campaign resource budget is DevelopmentRun continuation authority. It does
not participate in `task-plan/v2`, `planDigest`, task definition digest, or
`phaseKey`. Changing caps does not change TA026 runtime identity. Changing
orchestration pass-limit **source** under `agent-orchestration/src/` does,
because TA026 hashes that tree.

Continuation budget, not a mid-task kill switch:

- Dimensions: `maxProviderInvocationAttempts`, `maxTotalTokens` (one or both).
- Evaluated after the current RunTask has settled and a next eligible task
  exists.
- Hard cap and continuation safety threshold are different things.
- Default continuation threshold is 80% (`stopThresholdBasisPoints=8000`)
  from `DEFAULT_CAMPAIGN_RESOURCE_BUDGET_STOP_THRESHOLD_BPS`.
- A current task is never killed because the threshold or hard cap was
  crossed; the threshold is evaluated only before starting another product
  task.
- Integer comparison: `consumed * 10000 >= hardCap * stopThresholdBasisPoints`.
- Pause reasons, in resource-policy order:
  `resource_accounting_unproven`, `resource_budget_exhausted`,
  `resource_budget_threshold_reached`.
- Hard-cap exhaustion takes precedence over threshold reached.
- Resource threshold takes precedence over `phase_boundary`.
- If there is no next eligible task, the campaign completes even if the final
  task crossed the continuation threshold.
- Changing the source constant is **not hot reload**. The new TypeScript
  default is observed only after it is built/deployed into the current local
  Node/client control-plane. Because that source is executable control-plane
  code, TA026 identity/freshness must be re-proven before starting a **new**
  campaign under the changed tree.
- Existing campaigns ignore a source edit. After the updated Node/client is
  active, `development:budget sync-defaults --workflow-id …` records the new
  threshold through Temporal Update. Workflow never reads the constants file,
  process.env, or filesystem for threshold authority.
- Threshold may be raised or lowered by absolute Temporal Update.
- Policy Update never auto-resumes; explicit `development:resume` is required
  after resource eligibility becomes true.

Physical invocation counting uses TA029 provenance / Activity results
(`providerInvocationAttempts`), including failed/timeout/cancelled/spawn_error
attempts and the extra executor/reviewer pass. Never from model prose.

Trusted token totals require backend-owned structured metadata. The accepted
Cursor `--print --output-format text` path and Codex `exec --ephemeral` path
do **not** currently prove per-invocation totals without inference, so
`maxTotalTokens` **fails closed** for this mixed profile. Invocation-only
budgets remain usable. Unavailable usage is never treated as zero; a token cap
plus unproven usage pauses `resource_accounting_unproven` (`resumeAllowed=false`).
Cap-update `resumeAllowed` uses the same eligibility rule as Workflow state
(`accountingStatus === "ok"` and no exhausted or threshold-reached dimensions).
Raising caps cannot clear unproven accounting. Raising caps or the stop
threshold can restore resource eligibility while the campaign remains paused.

Budget-enabled campaigns require each newly settled RunTask to carry
TA030-native `resourceUsage`. Absence is a supervisor `campaign_invariant_failed`
(unknown invocation count is never recorded as zero). No-budget and pre-TA030
results may omit the field.

Executor/reviewer complete passes at TA030 introduction: policy `1.0.0` allowed
4 (1 initial + 3 corrections). Policy `1.1.0` allowed **5** (exactly +1).
Current policy `1.4.0` allows **10** complete passes (1 initial + 9 corrections)
and 7 executor/reviewer render attempts. New-start authority is `1.4.0` on
**both** official clients and native Temporal Workflow
histories (`patched("ta030-current-orchestration-policy-v1")`). `1.0.0` is
accepted only while replaying already-recorded historical Workflow
authority/checkpoints. A fresh direct Temporal `workflow.start` is not replay
and cannot select `1.0.0`. Old histories that froze `1.0.0` keep 4 passes.
The additional passes are fully resource-accounted.

Checkpoint `development-run-checkpoint/4` carries frozen budget state (null
when disabled). Pre-TA030 campaigns are not retrofitted.

Operator surface:

- `development:start|adopt --max-provider-invocations N --max-total-tokens N`
  `[--budget-stop-threshold-percent 1..100]` (default 80)
- `development:budget show --workflow-id …`
- `development:budget set-policy --workflow-id …` (canonical; caps and/or
  `--stop-threshold-percent`)
- `development:budget set-cap` remains a hard-cap-only alias
- `development:budget sync-defaults --workflow-id …` copies the current
  control-plane default threshold through Temporal Update
- Sufficient cap/threshold raise sets `resumeAllowed=true`; operator must
  `development:resume`

Post-settlement ordering (after hard terminal / blocked / checkout / operator
pause):

1. `resource_accounting_unproven`
2. `resource_budget_exhausted`
3. `resource_budget_threshold_reached`
4. `task_count_limit` when a task window is configured
5. `phase_boundary` when the configured phase window is exhausted (or when no
   multi-phase window was requested)
6. same-phase or in-window Continue-As-New

No-next-task completion precedes continuation pausing; finishing the final task
must not leave an empty campaign paused at a budget or phase boundary.

Out of scope: dollar/currency, wall-clock, calendar quota, context-window,
hard per-request cap, mid-inference cancel, per-role/per-model token budgets,
GPU/CPU/RAM, phase redesign, product T100–T104 acceptance.

Coverage: `agent-orchestration/test/TA030-coverage.md`.

## Current continuation extensions (post-TA030)

- A campaign may set a positive `--max-tasks-per-run` and/or
  `--max-phases-per-run` at start/adoption. Task-count pause takes precedence
  over a coincident phase boundary. With a phase window of N, the first N−1
  frozen phase boundaries continue, and the Nth pauses before any task in the
  next phase. The default remains one phase. Resume crosses the already-frozen
  boundary and resets the phase window; it cannot inject a task or phase.
- Task-window state uses checkpoint `development-run-checkpoint/5`; phase-window
  state uses checkpoint `/6` through Continue-As-New. Older checkpoints remain
  replayable under their frozen authority and are not silently upgraded.
- An interrupted or retryable campaign child may return a trusted
  `TaskContinuationScope` containing a durable workspace snapshot and, when
  eligible, its executor draft and validation evidence. A new child restores
  it only after matching previous scope, task, base revision, definition digest,
  and agent policy. Draft/validation reuse is separately guarded; an invalid
  report or correction-limit outcome does not authorize blindly accepting the
  previous draft. Failure to capture the handoff preserves the worktree and
  fails closed rather than inviting a fresh model run without evidence.
