# Research: Agent Orchestration Capability

> Historical 2026-07-31 research. Its dependency versions and capability
> availability are not a current runbook. See
> [the orchestrator README](../../agent-orchestration/README.md).

**Feature**: `002-agent-orchestration`
**Date**: 2026-07-31
**Accessed date for external sources**: 2026-07-31
**Authority**: [spec.md](spec.md), `.agent/` policy package `1.0.0`, Lewo constitution, ADR conventions from feature `001`

This document resolves technology and platform choices for durable orchestration of the
developer workflow:

```text
task selection → executor draft → deterministic validation → assemble candidate report
→ trusted validateImplementationReport → independent reviewer candidate
→ trusted validateReviewResult → correction loop → accepted / blocked
→ post-acceptance commit
```

No runtime dependencies, Workers, Compose files, or Ansible roles are added in TA001.

## 1. Compatibility baseline (research only; pin deferred)

| Component | Observed stable at access | Pin policy |
|-----------|---------------------------|------------|
| Temporal Server | `v1.31.2` (GitHub `temporalio/temporal` release) | Pin exact tag/digest at TA003/TA013; never `latest` |
| TypeScript SDK (`@temporalio/*`) | `1.21.1` (npm `@temporalio/worker`) | Pin exact versions in orchestrator workspace at TA002; all `@temporalio/*` packages same version |
| Local Compose source of truth | `temporalio/samples-server` `compose/` | Not archived `temporalio/docker-compose` |
| Dev convenience | `temporal server start-dev` | Allowed for individuals; not production topology |
| Node.js | Orchestration workspace intentionally selects Node `>=26.5.0 <27` with npm `>=11.17.0 <12` (supersedes earlier Node-24 alignment research for this package) | Confirmed at TA009 toolchain correction (2026-08-04) |

Final version pins are **implementation-level** and belong to bootstrap/deployment tasks.
This research only records compatibility considerations.

## 2. Temporal primitives relevant to this capability

| Primitive | Role for Learning Words agent orchestration |
|-----------|-----------------------------------------------|
| Workflow | Deterministic durable orchestration of stages and correction loop |
| Activity | All side effects: LLM/Codex, shell validation, Git/worktree, artifact I/O via library |
| Worker | Isolated process(es) polling task queues with distinct permissions |
| Task Queue | Routing and isolation between orchestration / executor / validation / reviewer / commit |
| Event History | Source of truth for replay; must stay small (`ArtifactBinding` ref+digest + small metadata only) |
| Workflow Id | Application-level concurrency key for one active run per repository/task pair |
| Query / Signal / Update | Operator status and in-run control plane for open executions |
| Search Attributes | Indexed operational filters (non-sensitive) |
| Namespace | Deployment isolation from other Temporal uses |
| Temporal Run ID | Server-assigned execution identity; not used for domain decisions |

## 3. Determinism and replay

Workflow code is re-executed from history on resume. Therefore Workflows MUST NOT perform
nondeterministic side effects: network, filesystem, shell, LLM calls, wall-clock time via
ordinary APIs, randomness, or secret reads. Side effects belong in Activities; results are
recorded once and reused on replay.

Release process must include replay tests against stored histories before Worker
deployment (future TA005).

## 4. Activity retries, timeouts, heartbeats, cancellation

Temporal Activity Retry Policies are infrastructure-oriented. Domain outcomes (failed
tests, `changes_required`, schema-invalid reports) MUST be returned as successful Activity
results with typed payloads, not as retryable Activity failures.

Long-running executor/validation Activities MUST heartbeat so cancellation can be observed
promptly. Cancellation triggers best-effort cleanup through a non-cancellable/detached
cleanup scope (exact TypeScript SDK API spelling deferred to TA004); automatic acceptance
after cancellation is forbidden.

`commitAcceptedRevision` (TA012) is a short synchronous Git transition and MUST NOT
declare `heartbeatTimeout` without actual heartbeat progress. It uses
`startToCloseTimeout` only.

### At-least-once external side effects

Temporal retries Activity Executions after Worker/process/network failures. That is
**not** absolute exactly-once semantics for external provider calls:

- a timeout may occur after the provider accepted a request but before the Worker persisted
  the response;
- a repeated model call is sometimes inevitable;
- when the provider supports an idempotency key, Activities MUST use it;
- otherwise Activities MUST apply budget controls, attempt artifacts, provider request IDs,
  and duplicate-call telemetry;
- a completed local artifact for the same idempotency key MUST be reused (no second
  logical side-effect set);
- infrastructure Activity retries MUST NOT increment the correction-attempt counter.

## 5. Identifier model

### Canonical keys

| Key | Rules |
|-----|-------|
| `repositoryKey` | Issued by trusted repository registry/config; canonical lowercase; MUST NOT contain `:`; allowlisted charset; strict length limit; secrets/URLs/filesystem paths forbidden |
| `taskKey` | Canonical task identifier; MUST NOT contain `:`; strict grammar + length limit |

Caller never supplies a ready-made Workflow ID as authority. Trusted Client computes it;
CLI/server boundary recomputes and verifies:

```text
workflowId = lewo:v1:<repositoryKey>:<taskKey>
```

Collision-freedom: distinct `(repositoryKey, taskKey)` pairs MUST produce distinct
Workflow IDs. Delimiter-containing and Unicode inputs MUST be rejected by key validation
(collision tests required at TA004/TA005).

### Separated identifiers

| Identifier | Assigned by | Stability | Allowed uses | Forbidden uses |
|------------|-------------|-----------|--------------|----------------|
| `workflowId` | Trusted Client from validated keys | Stable concurrency key | At-most-one active run; audit | Filesystem path segment; Temporal Run ID; caller-supplied authority |
| `requestCorrelationId` | Trusted Client (canonical UUIDv4) | Immutable per authorized start; new each start | Audit, artifact metadata, uniqueness check | Reuse for another Temporal execution of same Workflow ID; Temporal Run ID; raw path segment |
| `temporalRunId` | Temporal Service | Per Workflow Execution | Observability / Temporal APIs | Domain branching; sole artifact directory authority |
| `firstExecutionRunId` | Temporal Service | Chain-stable when applicable | CommitTaskWorkflow source binding; audit chain | Current-run domain decisions; path segments |
| `artifactDirectoryKey` / `ExecutionScopeKey` | Derived hash | Per (namespace, workflowId, requestCorrelationId) | Filesystem root + local idempotency namespace | Replacing uniqueness validation; Workflow ID alone insufficient for reruns |

```text
ExecutionScopeKey = artifactDirectoryKey =
  base32(sha256(namespace + "\0" + workflowId + "\0" + requestCorrelationId))
```

`ExecutionScopeKey` is nominal and authoritative: derived by the trusted start boundary or
Workflow from trusted Temporal context — not a caller-controlled `RunTaskInput` field.
Exact SDK spelling is deferred to TA004.

All local idempotency keys begin with `<execution-scope-key>`. Side-effect Activities store
`LocalIdempotencyRecord` with `canonicalInputDigest`; same key with a different input digest
fails closed (`orchestration_invariant_failed`). Authorized reruns with a new
`requestCorrelationId` create a new scope and MUST NOT reuse run-local handles/results.
`SnapshotObjectRef` MAY still reuse globally by content address.

If the derived artifact directory already belongs to another Temporal execution:

```text
FAILED / WorkflowFailureCode.correlation_id_reused
```

Semantics (API spelling deferred to SDK pin at TA004):

- At most one **active** execution per Workflow ID.
- Duplicate start while running attaches to existing execution or returns typed conflict
  (Workflow ID Conflict Policy).
- After terminal state, a new authorized attempt is a **Client start** operation
  (`authorizeRerun`, **TA014**) with Workflow ID Reuse Policy, new Temporal Run ID,
  new UUIDv4 `requestCorrelationId` generated by trusted code (caller MUST NOT
  supply/reuse), audit linkage to the previous execution, and `baseRevision`
  equal to the current tip of the configured trusted commit target ref. Tip
  resolution uses read-only `readRefCommit` + configured
  `LEWO_REPOSITORY_KEY` / `LEWO_REPOSITORY_ROOT` / `LEWO_COMMIT_TARGET_REF`
  (Client MUST NOT gain broad Git mutation rights). Caller MUST NOT supply
  arbitrary SHA or alternate target ref. Ordinary `workflow:start` remains
  `REJECT_DUPLICATE` after closed executions.
- Current Temporal Run ID MUST NOT drive domain/orchestration decisions.

## 6. Task queues

| Queue | Purpose |
|-------|---------|
| `agent-orchestration` | `RunTaskWorkflow` and `CommitTaskWorkflow` (Workflow-only; no Activities) |
| `agent-workspace` | `loadTaskContext`, `prepareWorkspace`, `measureWorkspaceRevision` → `WorkspaceRevisionMeasurement`, `prepareReviewSnapshot`, `cleanupWorkspace` (`WorkspaceRef`; SnapshotObject store; per-attempt ReviewSnapshotRef auth; ExecutionScopeKey paths). Production Workers MUST inject `GitBoundTaskContextProvider` (TA020); default remains fail-closed `UnavailableTaskContextProvider` when unwired. `loadTaskContext` carries compact `taskDefinitionAuthority` and re-proves Git-bound definition before returning `TrustedTaskContext`. |
| `agent-executor` | `runExecutor`, `runCorrection` (mutable worktree; **no TreeRevision in ExecutionStageResult**; no snapshot auth authority) |
| `agent-validation` | `runValidation`, `assembleImplementationReport` → discriminated `ImplementationReportCandidateEnvelope` (artifact R/W; worktree RO/exec; no model creds) |
| `agent-report-validator` | `validateImplementationReport` (compose trusted `ReviewerEvidenceSet`), `validateReviewResult` evidence/scope checks (artifact RO; no workspace/repo/snapshot mount; Temporal only; no model/Git creds) |
| `agent-reviewer` | `runReviewer` → verify Temporal scope + authorization payload rehash + evidence-set items/digest → authorized `ReviewSnapshotRef` / SnapshotObject RO → atomic review publish → `ReviewCandidateEnvelope` (bindings + evidence/scope) |
| `agent-commit` | `CommitTaskWorkflow` Activities only (`commitAcceptedRevision`; Activity-only Worker; local Git commit of exact accepted TreeRevision; no Workflow definitions) |

Snapshot / scope reuse:

```text
SnapshotObjectRef MAY reuse identical TreeRevision/contentDigest (including across scopes)
ReviewSnapshotRef MUST be new for every logical review attempt and MUST NOT cross ExecutionScopeKey
AuthorizationDigest hashes ReviewSnapshotAuthorizationPayloadV1 only (no self-reference)
ReviewerEvidenceSet is produced by agent-report-validator; Workflow only forwards it
ImplementationSourceProvenance is validation | executor_blocked (no fake validation-result binding)
```

### Role-specific egress (not literal network-off)

Temporal Workers require Temporal Service connectivity for polling, heartbeat, and
completion. Production Worker→Temporal uses TLS/mTLS.

```text
agent-orchestration       Temporal Service only
agent-workspace           Temporal Service only; external egress denied
agent-validation          Temporal Service only; external egress denied by default
agent-report-validator    Temporal Service only; all non-Temporal egress denied
agent-executor            Temporal Service; model-provider allowlist only
agent-reviewer            Temporal Service; reviewer model-provider allowlist only
agent-commit              Temporal Service; local Git only (no push); remote mutation still future
```

Ownership: TA003 local connectivity/egress stubs; TA004 acceptance tests; TA013.1
production mTLS connection substrate; TA013.2 host allowlists / nftables / mounts.

### TA013.1 filesystem capability roots (substrate)

Production Workers MUST NOT treat a shared `LEWO_STORAGE_ROOT` as filesystem authority.
Independently mountable capability roots (env `LEWO_CAP_*`) distinguish at least:

```text
artifacts.{workspace,executor,validation,reviewer}
idempotency.{workspace,executor,validation,reviewer,commit}
workspaces / workspace-registry / workspace-cleanup
snapshot-authorizations / snapshot-objects
executor-attempts / reviewer-attempts / reviewer-views / reviewer-provider-state
```

Development may derive these under `LEWO_STORAGE_ROOT/cap/…`. Production fails closed
if only the legacy broad root is supplied.

### TA013.1 Git/worktree authority split (honest account for TA013.2)

Do **not** collapse these into the phrase ".git access". They are distinct
filesystem authorities:

```text
common Git object DB mutation
Git worktree metadata mutation
mutable worktree files
refs/reflogs CAS
```

| Role | Needs | Must NOT require |
| --- | --- | --- |
| `agent-workspace` | configured repository metadata READ; Git worktree-management metadata WRITE narrowly for linked-worktree lifecycle (`git worktree add --detach` / `git worktree remove`); owned workspaces lifecycle; private temporary Git index/object storage for TreeRevision measurement | generic write to repository refs, packed-refs, common Git object DB merely for measurement, or remote credentials |
| `agent-executor` | mutable owned worktree content; repository/common Git metadata read as needed by worktree Git operations | repository refs/object DB mutation; worktree-management metadata authority (model child gets a narrower OS sandbox in TA013.2) |
| `agent-validation` | execute/read and, where validation commands require it, controlled worktree write; repository Git metadata read-only; private temporary index/object DB | common object/ref mutation authority (TreeRevision mutation detection remains the semantic authority for unexpected validation workspace changes) |
| `agent-commit` | accepted snapshot/artifact reads; trusted Git object creation/import required for the accepted tree/commit; target ref CAS; required ref lock/reflog paths | model credentials; push credentials; mutable implementation workspace |

Trusted TreeRevision measurement (workspace + validation) uses:

```text
GIT_INDEX_FILE=<private tmp>/index
GIT_OBJECT_DIRECTORY=<private tmp>/objects
GIT_ALTERNATE_OBJECT_DIRECTORIES=<trusted common repo objects>
```

so `git add` / `git write-tree` never write measurement blob/tree objects into the
common repository object DB. `prepareReviewSnapshot` archives via
`measureAndArchiveWorktreeTree` while the private tree object is still available;
it does not assume prior measurement persisted objects into the common DB.
TA012 `agent-commit` still reconstructs/verifies the accepted tree from the
retained SnapshotObject before trusted commit/ref mutation.

`git worktree add --detach` / `git worktree remove` are the only accepted reason
for `agent-workspace` repository metadata mutation (expected under
`.git/worktrees/**`; not `refs/heads/*` CAS and not measurement-side object
creation). Evidence: executable worktree metadata mutation regression in
`ta013-unit.test.ts`.

No Git remote credentials are introduced.

### TA013.2 deployment contract — global capability-root map validation

Runtime role loaders can only compare capability roots visible to that role.
Cross-role aliases such as `idempotency.workspace == idempotency.commit` cannot
always be detected by an individual Worker process. Do **not** broaden Worker
environment visibility just to detect this.

TA013.2: the central Ansible deployment model validates the complete
capability-root map globally (`capability_map_validate.py`) and rejects aliases /
forbidden ancestor-descendant relationships before installing or restarting
services. That validation is executable and idempotent.

### TA013.2 Temporal server authorization

Production uses the pinned Temporal Server package (`go.temporal.io/server@v1.31.2`)
through a minimal LEWO authorization wrapper (`agent-orchestration/temporal-server`),
rather than the unextended upstream container, because the stock `noopAuthorizer`
cannot enforce the TA013 trust identities.

```text
mTLS authenticates transport/client certificate
+
ClaimMapper derives trusted identity/claims from certificate DN
+
Authorizer restricts API calls (Worker / Operator / Admin allowlists)
```

Distinct mTLS certificates alone do **not** provide Temporal authorization.
Single-VPS topology remains explicitly non-HA.

## 7. Testing

Primary sources emphasize test environments with time-skipping, mock Activities, and
replay. Strategy for this capability:

1. Pure unit tests for ID formatting, retry classification, path validation, state helpers,
   `artifactDirectoryKey` derivation.
2. Temporal integration tests with test server + mock Activities (main suite).
3. Replay tests against stored histories.
4. Local e2e with stub executor/reviewer and filesystem artifact store (no external LLM).

## 8. Versioning

Workflow Definitions are long-lived contracts. Compatible changes use Temporal patching /
Worker Versioning. Incompatible reorder/add/remove of command-producing operations without
a versioning strategy is forbidden. Pin Worker build metadata; retain histories needed for
rollback paths.

## 9. Self-hosting and single-VPS residual risk

Official guidance: Temporal hosts must not be exposed to the open Internet; treat like a
database. Production uses `temporalio/server` (not auto-setup as production model),
manual/controlled schema updates via admin-tools matching release tags, dedicated
persistence, Visibility store, and private UI access.

Local Compose baseline: `temporalio/samples-server` compose examples (PostgreSQL +
Visibility options). Separate Temporal DB lifecycle from Learning Words product PostgreSQL.

Single-VPS consequences (explicit):

- Temporal recovers Worker/process failures via Event History replay after services return.
- One VPS is **not** an HA deployment.
- Loss of the VPS can stop Temporal Service and Workers simultaneously.
- Durability under host loss depends on backup/restore, not automatic host failover.
- Production baseline: RPO ≤ 24 hours; RTO ≤ 4 hours (**target** until Temporal+mTLS
  recovery drill PASSes); encrypted off-host restic backup
  on a schedule that guarantees ≤24h RPO with operational margin (twice-daily);
  restore drill at least monthly (TA013.3 **accepted as implementation**; live VPS
  apply and empirical RTO evidence remain separate).
- Self-hosting MUST NOT be described as automatic host-level failover.
- Backup is restore durability — never described as HA/failover.
- Failure classes are distinguished: process/Worker failure, Temporal service restart,
  host loss, corrupted local durable state, failed application deployment, failed
  Temporal/schema upgrade (see `agent-orchestration/src/lifecycle/recovery-model.ts`).

## 10. Security (platform)

- Private network / VPN or authenticated reverse proxy for UI and Frontend.
- TLS/mTLS for Worker ↔ Temporal in production (all Worker roles).
- Role-specific egress: Temporal always allowed; non-Temporal denied or allowlisted by role.
- Namespace + authorization boundary.
- No product DB credentials on orchestration Worker by default.
- Secrets never in Event History, Search Attributes, or artifact filenames.
- Trusted `TreeRevision`, `WorkspaceRef`, `WorkspaceRevisionMeasurement`, `SnapshotObjectRef`,
  `ReviewSnapshotRef`, `ArtifactBinding` digests, and candidate envelope metadata never taken
  from LLM output. Producing Activities compute digests after atomic publish; Workflow never
  digests or reads artifact bytes.
- Reviewer never mounts mutable executor worktree; SnapshotObject is remeasured before model
  invocation; ReviewSnapshotRef authorization is per logical review attempt and execution scope.
- After executor blocked, `measureWorkspaceRevision` always returns
  `WorkspaceRevisionMeasurement` on `agent-workspace`.
- Temporal Task Tokens are ephemeral and MUST NOT be persisted in Workflow state, Event
  History payloads, artifacts, logs, or audit records. Async Activity Completion is out of
  scope for the first vertical slice; introducing it later requires a separate security
  decision. Safe correlation uses Activity ID + Workflow ID and sanctioned SDK APIs.

Ansible remains the production management boundary (ADR 0006 precedent for VPS ops).

## 11. Visibility and Search Attributes (design)

Custom attributes (non-sensitive):

```text
RepositoryKey, TaskKey, AgentPolicyVersion, OrchestrationPolicyVersion,
RunOutcome, CurrentStage, CorrectionAttempt
```

Naming is aligned with domain identifiers `repositoryKey` / `taskKey` (not RepositoryId /
TaskId).

`.agent policyVersion` (`AgentPolicyVersion`) and `orchestrationPolicyVersion` are distinct
and both indexed when non-sensitive. Callers select `OrchestrationPolicyVersion` only;
numeric budgets are immutable per version (`1.0.0` ⇒ correction 3 / executor render 2 /
review render 2). Agent-policy version problems use `StartRejectionCode` /
`WorkflowFailureCode`, never `ExternalWorkflowBlockCode`.

## 12. Official samples and local topology

- Prefer `temporalio/samples-server` for committed future Compose (TA003).
- `temporal server start-dev` for individual developer convenience only.
- Archived `temporalio/docker-compose` is not an authority for new topology.

## 13. TypeScript SDK choice

| Driver | Assessment |
|--------|------------|
| Team competence | Repository already uses TypeScript for web/contracts tooling; orchestration is a separate developer-platform service, not Rust product domain |
| Temporal SDK model | Mature Worker/Workflow/Activity split with typed interfaces and `@temporalio/testing` |
| Typed contracts | Design-level TS interfaces for `RunTaskInput` / `RunTaskResult` and Activity I/O |
| Codex/OpenAI boundary | Explicit Activities isolate provider SDKs; Workflow state machine stays provider-agnostic |
| Maintainability | Keeps durable orchestration out of the Rust modular monolith and product DB lifecycle |

Rust Temporal SDK is not selected: product Rust workspace must remain free of orchestration
runtime coupling; TypeScript matches agent/tooling ecosystem for this capability.

## 14. OpenAI / Codex integration options

| Option | Decision |
|--------|----------|
| Explicit Activities calling Codex CLI/SDK or other model APIs | **Selected foundation** |
| Temporal OpenAI Agents / experimental integrations | Spike only; not required foundation |
| Provider payloads in Workflow history | Forbidden; store as artifacts written by producing Activities |
| Shared executor/reviewer session | Forbidden; fresh independent contexts |

Future items: TA008 (Codex executor), TA010 (independent reviewer).

## 15. Alternatives considered (developer-agent workflow fit)

Comparison dimensions (every option fills every field): durability, replay model,
long-running state, retries, human gates, self-hosting, TypeScript support, operational
cost, security isolation, fit for correction loops, decision.

Primary sources consulted for this matrix: Temporal docs (Workflows, Activities,
self-hosted deployment, TypeScript SDK); Apache Airflow docs; Prefect docs; n8n docs;
Inngest docs (self-host / compare-to-temporal); Restate docs. Secondary blogs were not
used as architectural authority.

### Temporal

| Dimension | Assessment |
|-----------|------------|
| Durability | Strong; Event History + Workers; recover process failures after services return |
| Replay model | First-class deterministic Workflow replay from Event History |
| Long-running state | Years-scale executions supported with timers/Signals |
| Retries | Configurable Activity Retry Policies; domain results returned as typed values |
| Human gates | Signals/Updates/Queries for in-run control; Client starts for post-terminal actions |
| Self-hosting | Official self-host guide; fits single-VPS Ansible ops (not HA by itself) |
| TypeScript support | Official `@temporalio/*` SDK |
| Operational cost | Extra Temporal Service + dedicated DB + Workers; acceptable for developer platform |
| Security isolation | Task queues + separate Workers + private network controls |
| Fit for correction loops | Natural Workflow loop with attempt counters and fresh Activities |
| Decision | **Selected** |

### Custom PostgreSQL state machine

| Dimension | Assessment |
|-----------|------------|
| Durability | Possible only by inventing persistence, lease, and crash recovery |
| Replay model | Must invent deterministic resume; no first-class history replay |
| Long-running state | Manual timers, workers, and orphan recovery |
| Retries | Custom classification and backoff |
| Human gates | Custom signal/auth tables and APIs |
| Self-hosting | Uses existing Postgres; high risk of mixing with product DB lifecycle |
| TypeScript support | Custom; no platform SDK contract |
| Operational cost | Lower infra count initially; higher long-term engineering and incident cost |
| Security isolation | Easy to blur agent roles with product DB roles |
| Fit for correction loops | Ad hoc loops without replay/test tooling |
| Decision | **Rejected** — duplicates Temporal; threatens product DB boundary |

### n8n

| Dimension | Assessment |
|-----------|------------|
| Durability | Workflow-automation persistence; not Temporal-class durable execution for code contracts |
| Replay model | Visual/node execution history; not deterministic code replay as release contract |
| Long-running state | Possible with waits/webhooks; weak for multi-day agent correction with Worker isolation |
| Retries | Node-level retries; limited typed domain-vs-infra separation for agent stages |
| Human gates | Form/wait nodes exist; not designed as audited Client start / commit workflow boundary |
| Self-hosting | Strong OSS self-host story; not aligned to task-queue Worker security model |
| TypeScript support | JS function nodes; not a first-class typed Workflow/Activity SDK for this service |
| Operational cost | Another automation stack plus credential surface |
| Security isolation | Not designed for privileged executor vs read-only reviewer Worker separation |
| Fit for correction loops | Weak for code-as-contract agent stages and `.agent` report assembly |
| Decision | **Rejected** |

### Airflow

| Dimension | Assessment |
|-----------|------------|
| Durability | DAG run metadata in metastore; batch-oriented |
| Replay model | Task retries/clear; not interactive deterministic Workflow replay for agent loops |
| Long-running state | Schedule/DAG-run oriented; poor fit for interactive correction gates |
| Retries | Task retries common; domain test failures easy to conflate with infra retries |
| Human gates | Sensors/manual tasks exist but awkward for per-task review/correction budgets |
| Self-hosting | Mature; heavier Python/data-platform footprint than needed |
| TypeScript support | Primary ecosystem Python; no first-class TS Workflow SDK |
| Operational cost | Scheduler/webserver/metastore ops disproportionate for this capability |
| Security isolation | Worker pools possible; not natural for executor/validation/reviewer secret split |
| Fit for correction loops | Poor fit for bounded fresh-executor/fresh-reviewer loops |
| Decision | **Rejected** |

### Prefect

| Dimension | Assessment |
|-----------|------------|
| Durability | Stronger than plain scripts; flow-run persistence |
| Replay model | Flow/task retries and state; not Temporal-class deterministic Workflow replay |
| Long-running state | Good for data/AI pipelines; less natural for multi-Worker security topology |
| Retries | Task retries first-class; domain-vs-infra still app-defined |
| Human gates | Pauses/approvals exist; weaker match to Temporal Signal/Client-start audit model |
| Self-hosting | Available; ops model oriented to Prefect server/cloud |
| TypeScript support | Python-first; TypeScript not the primary orchestration SDK |
| Operational cost | Another orchestration control plane beside product and Temporal-like needs |
| Security isolation | Work pools help; still data-pipeline oriented rather than agent Worker roles |
| Fit for correction loops | Possible but not the best fit for `.agent` report/review contracts |
| Decision | **Rejected** for this control plane |

### Inngest

| Dimension | Assessment |
|-----------|------------|
| Durability | Event/step functions with step memoization |
| Replay model | Step replay/memoization without Temporal-style whole-Workflow deterministic replay |
| Long-running state | Supported via steps/sleeps; serverless-friendly |
| Retries | Per-step retries; good DX; domain classification still app-owned |
| Human gates | Wait-for-event patterns; less native audited VPS Worker isolation story |
| Self-hosting | Possible (SSPL server licensing considerations); weaker fit vs Temporal self-host docs for this VPS |
| TypeScript support | Strong TypeScript DX |
| Operational cost | Lower if cloud/HTTP-invoked; self-host + security isolation still non-trivial |
| Security isolation | Weaker established multi-Worker filesystem/secret isolation for executor vs reviewer |
| Fit for correction loops | Usable for agent steps; weaker match to private Temporal + Ansible VPS control plane |
| Decision | **Rejected** |

### Restate

| Dimension | Assessment |
|-----------|------------|
| Durability | Competitive durable execution via journaled invocations |
| Replay model | Journal/replay of durable steps; conceptually close to durable execution |
| Long-running state | Supported; virtual objects / durable handlers |
| Retries | Durable step retries |
| Human gates | Durable promises/awaits possible; smaller ecosystem for operator audit patterns here |
| Self-hosting | Single-binary appeal; less operational precedence on this project's VPS/Ansible path |
| TypeScript support | SDKs available; smaller ecosystem vs Temporal TS for this team |
| Operational cost | Potentially lower runtime footprint; higher adoption/training cost today |
| Security isolation | Feasible but fewer established samples for multi-queue agent Workers here |
| Fit for correction loops | Technically capable; less fit given Temporal samples-server + TS maturity |
| Decision | **Rejected for now**; re-evaluate only if Temporal ops cost becomes a measured blocker |

**Conclusion**: Temporal with TypeScript SDK is confirmed. No normative blocker found in
primary documentation for self-hosted, private-network deployment managed by Ansible.
Single-VPS topology remains a residual availability risk, not an HA claim.

## 15b. Local-first primary operating model (post-TA013)

After TA013 acceptance, the conceptual center of the product is a **single-user
developer workstation**, not a mandatory VPS:

```text
developer laptop / workstation
  → local CLI
  → local Temporal stack
  → local LEWO Workers
  → local repository / worktrees / capability roots
  → executor + validator + reviewer + explicit commit
```

| Concern | Network requirement |
|---------|---------------------|
| Control plane / orchestration | None beyond local Temporal + local Workers |
| Model provider (executor/reviewer) | Provider-specific; may require Internet |
| Remote Git push/PR | Optional future (`003` / TA018); not required for local autonomy |

Optional Ansible/VPS production remains a supported secondary profile. Trust
boundaries for untrusted AI processes are **not** weakened by single-user
operation. Plan/campaign orchestration is designed in
`specs/003-agent-development-control-plane/` and must not be folded into
`RunTaskWorkflow`.

No additional application/control-plane database is introduced: durable
orchestration state remains Temporal Workflow history; trusted local records use
existing capability-root / artifact / local-idempotency filesystem mechanisms.

## 16. External primary sources

| Title | Publisher / repository | Section or subject | Accessed | Decision supported |
|-------|------------------------|--------------------|----------|--------------------|
| TypeScript SDK developer guide | Temporal docs (`docs.temporal.io`) | Core application, Workflows, Activities, Workers, testing, versioning, integrations | 2026-07-31 | TS SDK selection; Activity/Workflow boundary; testing; OpenAI integration as optional |
| Temporal Workflow concepts | Temporal docs | Workflow Execution, Event History, replay, determinism | 2026-07-31 | Determinism rules; history size discipline |
| Failures and error handling | Temporal docs | Application vs platform failures; retries; timeouts | 2026-07-31 | At-least-once Activity retries; domain vs infra failures |
| Deploying a Temporal Service | Temporal docs self-hosted guide | Docker Compose via samples-server; no public Internet exposure; admin-tools schema | 2026-07-31 | Local/prod topology; security; no auto-setup production |
| `temporalio/samples-server` | GitHub Temporal | `compose/` Docker Compose examples | 2026-07-31 | Future Compose authority |
| `temporalio/temporal` releases | GitHub Temporal | Latest server tag `v1.31.2` | 2026-07-31 | Compatibility research baseline |
| `@temporalio/worker` | npm Registry | Package version `1.21.1` | 2026-07-31 | SDK compatibility research baseline |
| `temporalio/sdk-typescript` | GitHub Temporal | README package layout, Node support | 2026-07-31 | Monorepo package pinning rule |
| Temporal CLI development server | Temporal docs / CLI | `temporal server start-dev` | 2026-07-31 | Local convenience vs production |
| Apache Airflow documentation | Apache Airflow | DAG/scheduler model | 2026-07-31 | Alternatives matrix — Airflow rejection |
| Prefect documentation | Prefect | Flows/tasks/work pools | 2026-07-31 | Alternatives matrix — Prefect rejection |
| n8n documentation | n8n | Workflow automation product model | 2026-07-31 | Alternatives matrix — n8n rejection |
| Inngest documentation | Inngest | Steps, self-host, compare-to-temporal | 2026-07-31 | Alternatives matrix — Inngest rejection |
| Restate documentation | Restate | Durable handlers / journal model | 2026-07-31 | Alternatives matrix — Restate deferral |
| Lewo constitution | `.specify/memory/constitution.md` | Principles V, VII, IX–XII, XIV | 2026-07-31 | Separation from product monolith; AI untrusted; security; testing; containers |
| Agent policy package | `.agent/` `1.0.0` | Policies + report schemas | 2026-07-31 | Process-policy authority; report validation after evidence |
| ADR 0006 (feature 001) | `specs/001-.../adrs/0006-...` | Single-VPS + Ansible ops boundary | 2026-07-31 | Production management via Ansible; private network |

Secondary blogs/tutorials were not used as architectural authority.
