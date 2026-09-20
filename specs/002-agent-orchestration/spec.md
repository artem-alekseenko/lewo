# Feature Specification: Agent Orchestration Capability

> Historical design record (TA001–TA014). Status, policy versions, and
> deferred-work statements below describe their original acceptance points,
> not the current operator surface. For live commands and supported new-start
> policy, use [the orchestrator README](../../agent-orchestration/README.md)
> and the [quickstart](quickstart.md).

**Feature Branch**: `main` (capability package `002-agent-orchestration`)
**Created**: 2026-07-31
**Status**: TA001–TA014 accepted as repository implementation; live VPS evidence
remains separate.
**Input**: Durable Temporal orchestration for the Learning Words developer-agent workflow

## Authority status (post-TA014 baseline)

| Layer | Status |
|-------|--------|
| TA001–TA012 | Complete / accepted |
| TA013.1 containment | Accepted as implementation |
| TA013.2 OS/network/self-hosting | Accepted as implementation |
| TA013.3 repository lifecycle/recovery | Accepted as implementation |
| Live VPS apply | **Not performed** — separate operator evidence |
| Empirical `RTO <= 4h` | **Target** until Temporal+mTLS recovery drill PASSes |
| TA014 `authorizeRerun` | **Accepted** (repository test evidence in `agent-orchestration/test/TA014-coverage.md`) |
| Plan scheduling / next-task / autonomous loop | Out of this capability; implemented in `003-agent-development-control-plane` |

**Primary deployment profile is local-first** (single-user developer workstation).
Optional VPS/Ansible production remains a supported secondary profile (FR-ORCH-027)
and must not be treated as required for normal operation.

## Problem statement

Manual or ad-hoc agent runs lack durable recovery, duplicate-run protection, isolated
review, bounded correction, and enforceable separation between orchestration, execution,
validation, and commit. The repository already has a normative `.agent/` policy package
(`1.0.0`) and report schemas, but no durable orchestrator. Product feature
`001-language-profile-onboarding` must remain untouched by this capability’s runtime.

Implementation reports may come from completed validation, validation external blockers, or
executor blockers that never entered validation — so provenance must be a discriminated
source union, not a mandatory validation-result binding. Authorized reruns reuse Workflow ID,
so local idempotency must be execution-scoped by correlation.

## Users / operators

| Actor | Role |
|-------|------|
| Developer-platform operator | Starts/cancels/reruns tasks, inspects status, manages Workers and Temporal |
| Executor agent (untrusted) | Implements a single authorized task inside an isolated workspace |
| Reviewer agent (untrusted, independent) | Issues accept / changes_required / blocked against an authorized immutable snapshot |
| Validation worker | Runs deterministic gates and assembles candidate report envelopes |
| Report validator worker | Read-only trusted schema/policy validation of candidates |
| Workspace worker | Worktree prep/cleanup, `WorkspaceRevisionMeasurement`, SnapshotObject + ReviewSnapshotRef |
| Commit operator/system | Post-acceptance explicit `CommitTaskWorkflow` (exact accepted TreeRevision; no push) |

## Scope

### In scope (capability design)

- Durable orchestration ending at `READY_FOR_COMMIT` for the first vertical slice
  (`RunTaskWorkflow`); explicit `CommitTaskWorkflow` (TA012) for trusted local commit.
- Temporal + TypeScript SDK (architecture only in TA001; subsequently implemented).
- Discriminated `ImplementationSourceProvenance` and candidate envelopes.
- `ExecutionScopeKey` idempotency isolating authorized reruns.
- Full ReadyForCommit / ExternalBlocked terminal provenance invariants.
- `SnapshotObjectRef` vs per-attempt `ReviewSnapshotRef`; closed enums consistency.
- Roadmap through TA014 (execution-plane closure) with handoff to capability `003`
  (not `tasks.md` for this package).

### Non-goals / out of scope

**Original TA001 non-goals (historical):** Installing Temporal, dependencies, Workers,
Compose, Ansible, CI, Codex code; automatic commits/push/PRs; product code; feature
`001`; T096+; editing `.agent/`; starting TA002+ implementation in the architecture
pass.

**Subsequently implemented inside this capability (still distinct from “automatic”
supervisor commit):**

- Explicit operator/system `CommitTaskWorkflow` (TA012) — trusted local Git commit of
  the exact accepted TreeRevision; `RunTaskWorkflow` still does **not** auto-commit.
- Optional production containment / Ansible / lifecycle (TA013) as a **secondary**
  deployment profile.

**Still out of scope for `002-agent-orchestration`:**

- Supervisor-driven automatic commit / next-task advancement (capability `003`).
- `git push` / PR creation (optional later publication; never required for local-first).
- Plan/campaign scheduling, project-management schemas, multi-user control plane.
- Weakening executor/reviewer isolation merely because the operator is a single human.

## User journeys

1. Happy path → `ReadyForCommitResult` with full implementation/review/snapshot provenance.
2. Worker crash recovery with local artifact reuse; LLM at-least-once.
3. Validated `changes_required` → correction; new `ReviewSnapshotRef` after re-validation.
4. Domain validation failure → correction; no implementation report.
5. Executor blocker → `WorkspaceRevisionMeasurement` → blocked impl + snapshot + review.
6. Validation external blocker → blocked_external source → blocked path.
7. Correction limit → `CorrectionLimitBlockedResult`.
8. Cancellation → `CancelledResult`.
9. Authorized rerun with new UUIDv4 correlation → new ExecutionScopeKey; no run-local reuse.
10. Stale candidates / wrong source branch / wrong snapshot authorization rejected.
11. Cross-scope ReviewSnapshotRef / changed evidence set / same-key different input digest fail closed.

## Functional requirements

| ID | Requirement |
|----|-------------|
| FR-ORCH-001 | System MUST orchestrate context → workspace → executor → (validation or executor-blocked measurement) → assemble candidate envelope → trusted validate implementation → prepare logical ReviewSnapshotRef → review candidate envelope → trusted validate review → correction loop → typed terminal `RunTaskResult`. |
| FR-ORCH-002 | Temporal MUST be the durable orchestrator; not an AI-agent framework or product-requirements authority. |
| FR-ORCH-003 | `.agent/` MUST remain process-policy authority for executor/reviewer behavior and report schemas. |
| FR-ORCH-004 | Orchestration MUST be separate from product feature `001-language-profile-onboarding`. |
| FR-ORCH-005 | Workflow code MUST be deterministic; all side effects MUST run in Activities. |
| FR-ORCH-006 | System MUST implement `RunTaskWorkflow` with ADR contracts including discriminated `RunTaskResult` and discriminated `Validated*` / candidate envelopes. |
| FR-ORCH-007 | System MUST enforce the named state machine in [plan.md](plan.md), including validating states and `REVIEW_SNAPSHOT_PREPARING`. |
| FR-ORCH-008 | Workflow ID MUST be `lewo:v1:<repositoryKey>:<taskKey>` computed from validated keys by the trusted Client and re-checked at the CLI/server boundary. |
| FR-ORCH-009 | Duplicate start MUST NOT create a second parallel active execution. |
| FR-ORCH-010 | Rerun after terminal MUST require auditable Client start (`authorizeRerun`), not a Signal on a closed Workflow. |
| FR-ORCH-011 | Task queues MUST isolate orchestration, workspace, executor, validation writers, report validators, reviewer, and commit Workers with the permission matrix in [plan.md](plan.md). |
| FR-ORCH-012 | Reviewer Worker MUST be read-only via authorized `ReviewSnapshotRef` / immutable `SnapshotObjectRef`, MUST NOT mount the mutable executor worktree, and MUST NOT receive executor private conversation history. |
| FR-ORCH-013 | Reviewer MUST run as a fresh independent context each review attempt. |
| FR-ORCH-014 | Correction loop MUST use fresh correction executor and fresh reviewer; budgets from orchestration policy only; after each successful re-validation a **new** `ReviewSnapshotRef` MUST be issued within the same ExecutionScopeKey (underlying `SnapshotObject` MAY be reused for identical TreeRevision/contentDigest). |
| FR-ORCH-015 | Exhausted correction budget MUST yield `CorrectionLimitBlockedResult`; reviewer MUST NOT produce this reason; branch MUST NOT carry external-blocker evidence. |
| FR-ORCH-016 | Validation test failures MUST be `failed_domain` / `VALIDATION_FAILED`, not infra retries, not `ReviewVerdict.changes_required`, and not `ExternalBlocker`; `failed_domain` MUST NOT create an implementation report. |
| FR-ORCH-017 | Invalid-output policy MUST be exact: schema-invalid assembled report → `implementation_report_invalid`; otherwise-valid impl `policyVersion` ≠ expected → `agent_policy_version_mismatch`; executor render budget 2 → `execution_draft_invalid`; reviewer render budget 2 → `review_result_invalid`. Malformed LLM output MUST NOT map to `ReviewVerdict.blocked`. |
| FR-ORCH-018 | Side-effect Activities MUST define execution-scoped idempotency keys for local effects; external LLM calls are at-least-once. |
| FR-ORCH-019 | Large payloads MUST live in ArtifactStore; Event History stores refs/digests/enums/counts/small metadata only; no `storeArtifact` Temporal Activity accepting bytes; raw filesystem paths MUST NOT enter Workflow history. |
| FR-ORCH-020 | Candidates MUST be validated by `validateImplementationReport` / `validateReviewResult` before transitions; Workflow Worker MUST NOT read artifact contents or run the verifier. |
| FR-ORCH-021 | `RunTaskWorkflow` MUST stop at `READY_FOR_COMMIT` without automatic commit. Explicit `CommitTaskWorkflow` (TA012) is a separate trusted Workflow and does not violate this boundary. Supervisor-driven commit and next-task advancement belong to capability `003`, not `RunTaskWorkflow`. |
| FR-ORCH-022 | Cancellation MUST use non-cancellable/detached cleanup for mutable worktree and snapshot object/handle records, MUST forbid automatic acceptance, and MUST NOT change terminal acceptance results. |
| FR-ORCH-023 | Open Workflow MUST expose Queries: `getRunStatus`, `getCurrentStage`, `getArtifactRefs`, `getAttemptSummary`; `getArtifactRefs` results are observational/non-authoritative and MUST NOT be used for Workflow transitions. |
| FR-ORCH-024 | Open `RunTaskWorkflow` MUST design only `requestCancellation` among Signals/Updates. Explicit `CommitTaskWorkflow` (TA012) MUST NOT expose `requestCancellation` — commit is a short irreversible operation. |
| FR-ORCH-025 | Operator-significant actions MUST be auditable. |
| FR-ORCH-026 | Local topology MUST follow samples-server guidance; `start-dev` is convenience only. |
| FR-ORCH-027 | Production MUST be self-hosted, Ansible-managed, privately networked, TLS/mTLS, pinned versions; single-VPS MUST NOT be claimed as HA. |
| FR-ORCH-028 | Temporal persistence lifecycle MUST be separate from product database lifecycle. |
| FR-ORCH-029 | Production MUST NOT use Temporal `auto-setup` as the deployment model. |
| FR-ORCH-030 | Temporal UI MUST NOT be publicly Internet-exposed. |
| FR-ORCH-031 | Workers MUST run non-root with least privilege; orchestration Worker MUST NOT mount artifact filesystem. |
| FR-ORCH-032 | Executor MUST NOT receive Git push credentials. |
| FR-ORCH-033 | Docker socket MUST NOT be mounted into generic Workers. |
| FR-ORCH-034 | Network egress MUST follow role-specific policy with Temporal always reachable; production Worker→Temporal MUST use TLS/mTLS. |
| FR-ORCH-035 | Secrets MUST NOT appear in Workflow history, Search Attributes, or artifact filenames. |
| FR-ORCH-036 | Replay tests MUST gate Worker deployments that change Workflow definitions. |
| FR-ORCH-037 | Search Attributes MUST include RepositoryKey, TaskKey, AgentPolicyVersion, OrchestrationPolicyVersion, RunOutcome, CurrentStage, CorrectionAttempt without sensitive values. |
| FR-ORCH-038 | Core architecture MUST NOT depend on pre-release Temporal OpenAI Agents integration. |
| FR-ORCH-039 | Provider-specific payloads MUST NOT enter the core Workflow contract. |
| FR-ORCH-040 | Infra retry, render attempt, correction attempt, and workflow rerun MUST be distinct; only correction attempts increment the correction counter. |
| FR-ORCH-041 | Workflow MAY transition on reports only via `ValidatedImplementationReport` / `ValidatedReviewResult`. |
| FR-ORCH-042 | Identifier model MUST separate workflowId, requestCorrelationId, ExecutionScopeKey, temporalRunId, firstExecutionRunId per [research.md](research.md). |
| FR-ORCH-043 | Artifact directories MUST use hashed `artifactDirectoryKey` / `ExecutionScopeKey`; raw user IDs MUST NOT be path components. |
| FR-ORCH-044 | `ActivityExecutionRef` MUST NOT store Temporal Task Tokens. |
| FR-ORCH-045 | Closed enums MUST define ReviewVerdict, ValidationStatus, ExternalWorkflowBlockCode, WorkflowBlockCode, WorkflowFailureCode, StartRejectionCode in ADR contracts; `RunTaskResult`, `ValidatedImplementationReport`, `ValidatedReviewResult`, and implementation candidate envelopes MUST be discriminated unions without open `| string` reason codes. |
| FR-ORCH-046 | System MUST distinguish ReviewVerdict.blocked, WorkflowOutcome.blocked, ValidationStatus.*, and FAILED with forbidden mappings in [plan.md](plan.md). |
| FR-ORCH-047 | `runReviewer` inputs MUST be `RunReviewerInput` with `evidenceSet: ReviewerEvidenceSet` (not a bare binding array) plus `executionScopeKey`; `runCorrection` inputs MUST be `ArtifactBinding` / `CorrectionTrigger` / small trusted metadata only. |
| FR-ORCH-048 | Production consequences MUST document Worker recovery vs single-VPS host-loss residual risk; RPO/RTO belong to TA013. |
| FR-ORCH-049 | Validators MUST run exclusively on `agent-report-validator` with artifact RO, workspace/repo/snapshots not mounted, Temporal-only egress, and no model/Git credentials. |
| FR-ORCH-050 | External blockers MUST produce `ValidatedBlockedImplementationReport` + `ValidatedBlockedReview` with exact non-empty code equality across source/implementation/review/result and permitted blocked source before `ExternalBlockedResult`. |
| FR-ORCH-051 | `CorrectionTrigger` MUST be the ADR discriminated union. |
| FR-ORCH-052 | `repositoryKey` / `taskKey` MUST be canonical, delimiter-safe, length-limited, and collision-tested. |
| FR-ORCH-053 | `requestCorrelationId` MUST be canonical UUIDv4, new per authorized start; reuse MUST fail closed with `correlation_id_reused`. |
| FR-ORCH-054 | Domain validation failure MUST NOT create a `status: completed` implementation report. |
| FR-ORCH-055 | Blocked implementation reports MUST preserve attempted/`not_run` commands, blocker category, evidence refs, and `git.commit_created: false`. |
| FR-ORCH-056 | `ExternalBlocker` and `WorkflowTerminationReason` MUST remain separate entities. |
| FR-ORCH-057 | `runReviewer` MUST atomically publish the review artifact, return `ReviewCandidateEnvelope` with `review: ArtifactBinding`, `sourceImplementationReport` copied from `implementation.report`, `reviewedEvidenceSetDigest` copied from `implementation.reviewerEvidenceSet.digest` only after evidence-set equality succeeds, and `sourceExecutionScopeKey` from trusted input scope, after authorized snapshot open, Temporal-context scope checks, authorization payload rehash, exact `input.evidenceSet == implementation.reviewerEvidenceSet`, evidence-set item+payload verification, remeasurement, and non-writable confirmation; model MUST NOT choose binding/evidence/scope metadata; `validateReviewResult` MUST bind exact expected implementation/evidence/scope/snapshot/attempts per ADR. |
| FR-ORCH-058 | `implementation.status == blocked` combined with `review.verdict == accepted` MUST be `review_result_invalid`; `changes_required` MAY be allowed when remediable. |
| FR-ORCH-059 | `RunTaskInput` MUST NOT accept numeric safety budgets; it MUST accept `orchestrationPolicyVersion` selecting immutable `OrchestrationPolicyV1` (3/2/2); unknown version MUST fail closed. |
| FR-ORCH-060 | `ReadyForCommitResult` MUST satisfy the full ADR terminal invariant set (executionScopeKey equality across result/impl/review/authorization/current Workflow, task/correlation equality, completed+accepted, current attempts, validation/passed source, reviewedImplementationReport/evidence-set/digest/revision/snapshot/policy equalities); mismatch MUST use the exact terminal failure-code classifier and precedence in FR-ORCH-095 / ADR. |
| FR-ORCH-061 | `TreeRevision` MUST be computed by trusted Git/workspace code only; successful validation carries `validatedTreeRevision`; blocked_external may carry `measuredTreeRevision` only under ADR invariants. |
| FR-ORCH-062 | Agent-policy / orchestration-policy problems MUST use the exact ADR single-outcome table; MUST NOT fabricate `ReviewVerdict.blocked`. |
| FR-ORCH-063 | Reviewer idempotency keys MUST be execution-scoped and include logical attempt, implementation-report digest, evidence-set digest, tree revision, snapshot authorization digest, and render attempt. |
| FR-ORCH-064 | Compile-time/type tests and runtime decoders MUST reject impossible unions (including accepted review with codes, blocked review without codes, completed impl with codes, blocked impl without codes, executor result containing revision, completed candidate with executor-blocked source, blocked candidate with validation/passed source). |
| FR-ORCH-065 | Explicit `CommitTaskWorkflow` MUST receive the exact `acceptedRevision` from the source `ReadyForCommitResult` (trusted Client loads that terminal result; caller MUST NOT override acceptedRevision / target ref / message / author). |
| FR-ORCH-066 | `ExternalWorkflowBlockCode` MUST be only `external_prerequisite`, `environment_unavailable`, `normative_conflict`. |
| FR-ORCH-067 | Worker network acceptance MUST prove Temporal reachability and non-Temporal deny for report-validator and validation Workers. |
| FR-ORCH-068 | Multiple external block codes MUST be preserved as canonical sorted deduplicated non-empty arrays with exact equality across blocked source provenance, blocked implementation, blocked review, and `ExternalBlockedResult`. |
| FR-ORCH-069 | `prepareReviewSnapshot` MUST accept `PrepareReviewSnapshotInput` with exact `implementationReport: ArtifactBinding` and `executionScopeKey`, verify current trusted scope, create/reuse immutable `SnapshotObjectRef`, form `ReviewSnapshotAuthorizationPayloadV1`, compute `authorizationDigest` from that payload only, atomically persist the authorization record, and return `ReviewSnapshotRef`. |
| FR-ORCH-070 | `ReviewSnapshotRef` MUST be `{ authorization: ReviewSnapshotAuthorizationPayloadV1, authorizationDigest }` where the payload binds objectRef, sourceImplementationReport, createdForExecutionScopeKey, task/correlation, and logical review attempt; `authorizationDigest` MUST NOT be inside the digestable payload; object remeasurement MUST equal `objectRef.treeRevision`. |
| FR-ORCH-071 | Before model invocation, trusted reviewer wrapper MUST derive expected `ExecutionScopeKey` from Temporal Activity context, verify scope against input/authorization/implementation, rehash authorization payload vs `authorizationDigest`, verify evidence-set items and payload digest, recompute observed tree revision, ensure non-writable, then pass contents to the model; model MUST NOT be invoked on any mismatch. |
| FR-ORCH-072 | `ReviewSnapshotRef` MUST NOT be reused across logical review attempts or ExecutionScopeKey values; `SnapshotObjectRef` MAY be reused globally for identical TreeRevision/contentDigest. |
| FR-ORCH-073 | `ValidatedImplementationReport` MUST be completed \| blocked with `ValidatedImplementationProvenance` carrying `report: ArtifactBinding`, discriminated `source` (not mandatory validation bindings), and non-empty codes only on blocked. |
| FR-ORCH-074 | After any `ExecutionStageResult.kind == blocked`, Workflow MUST call `measureWorkspaceRevision` on `agent-workspace` returning `WorkspaceRevisionMeasurement`; executor results MUST carry `blockerEvidence: ArtifactBinding` and `externalBlockCodes`, MUST NOT carry TreeRevision, and MUST be rejected by decoder if they carry revision. |
| FR-ORCH-075 | Trusted implementation candidate envelope observed SemVer `policyVersion` ≠ expected closed `AgentPolicyVersion` MUST always yield `agent_policy_version_mismatch` via the validate boundary after structural decode (raw `.agent` implementation JSON is not policy-version authority; decode MUST NOT require supported equality so the mismatch remains reachable); schema-invalid implementation MUST always yield `implementation_report_invalid`. |
| FR-ORCH-076 | Observability MUST expose `REVIEW_SNAPSHOT_PREPARING`. |
| FR-ORCH-077 | Accepted snapshot objects/handles MAY be retained until TA012/retention; cleanup MUST NOT alter terminal acceptance. |
| FR-ORCH-078 | `assembleImplementationReport` MUST return a discriminated `ImplementationReportCandidateEnvelope` (`Completed*` \| `Blocked*`) with `report: ArtifactBinding`, constructed by trusted Activity code; raw `.agent` JSON MUST NOT choose envelope metadata; status MUST be typed against source branch. |
| FR-ORCH-079 | `validateImplementationReport` MUST accept `ValidateImplementationReportInput` with `expectedSource: ImplementationSourceProvenance` and `expectedExecutionScopeKey` from current trusted Workflow scope (not derived from candidate metadata), re-verify actual bytes for all applicable `ArtifactBinding`s, and verify exact source-branch equality (ref+digest+codes), TreeRevision, task/correlation, logical attempt, scope equalities per FR-ORCH-115, raw report status/task compatibility, and trusted candidate `policyVersion` equality against `expectedAgentPolicyVersion` (raw `.agent` implementation JSON MUST NOT supply policy-version authority). |
| FR-ORCH-080 | `WorkspaceRef` MUST be an opaque typed identifier, not a plain string path. |
| FR-ORCH-081 | `SnapshotObjectRef` MUST be distinct from `ReviewSnapshotRef`. |
| FR-ORCH-082 | `prepareReviewSnapshot` idempotency key MUST be `<execution-scope-key>:snapshot:<logical-review-attempt>:<implementation-report-digest>:<tree-revision>`; infra retry with same key and same `canonicalInputDigest` returns same payload/digest; new logical attempt or new ExecutionScopeKey returns a new handle. |
| FR-ORCH-083 | `ValidateReviewResultInput` MUST carry `expectedImplementationReport`, `expectedEvidenceSetDigest`, `expectedReviewSnapshotRef`, `expectedExecutionScopeKey`, and expected logical/render/context fields; validator MUST verify candidate review bytes, evidence digest, scope, and exact implementation binding equalities per ADR. |
| FR-ORCH-084 | `ValidatedReviewResult` MUST be `ValidatedAcceptedReview \| ValidatedChangesRequiredReview \| ValidatedBlockedReview` with `ValidatedReviewProvenance.review` exactly equal to `ReviewCandidateEnvelope.review` (validator MUST NOT mint a new binding), `reviewedImplementationReport: ArtifactBinding`, `reviewedEvidenceSetDigest`, `executionScopeKey`, typed snapshot/authorization digests, and attempt identities; reviewed implementation/evidence/scope MUST equal current implementation provenance. |
| FR-ORCH-085 | Ready/ExternalBlocked paths MUST reject stale implementation/review evidence whose attempts, source, or snapshot authorization do not match the current Workflow iteration. |
| FR-ORCH-086 | `ImplementationSourceProvenance` MUST be `PassedValidationImplementationSource \| BlockedExternalValidationImplementationSource \| ExecutorBlockedImplementationSource` with the ADR status mappings; executor-blocked implementations MUST NOT require a validation-result binding; completed source MUST forbid `externalBlockCodes`. |
| FR-ORCH-087 | `measureWorkspaceRevision` MUST return `WorkspaceRevisionMeasurement` with `measurement: ArtifactBinding` and `executionScopeKey` bound to workspace/tree/task/correlation/logical implementation attempt. |
| FR-ORCH-088 | System MUST derive nominal `ExecutionScopeKey` from namespace + workflowId + requestCorrelationId via trusted start boundary or Workflow Temporal context (not caller-controlled `RunTaskInput`); all local idempotency keys MUST begin with that scope; authorized reruns with new correlation MUST NOT reuse run-local records. |
| FR-ORCH-089 | `ExternalBlockedResult` MUST satisfy the full ADR terminal invariant set (executionScopeKey/evidence/implementation-binding equalities, task/correlation equality, blocked+blocked, current attempts, permitted blocked source, digest/snapshot provenance, exact externalBlockCodes equality across source/implementation/review/result). |
| FR-ORCH-090 | ADR contract listing MUST include closed enums `ValidationStatus` and `WorkflowBlockCode` alongside other closed enums required by this specification. |
| FR-ORCH-091 | `validatedTreeRevision` MUST equal the tree revision embedded in the implementation source branch. |
| FR-ORCH-092 | System MUST define nominal `Sha256Digest<Kind>` (`^sha256:[0-9a-f]{64}$`) with kinds `ArtifactDigest`, `SnapshotContentDigest`, `AuthorizationDigest`, `SourceBindingDigest`, `EvidenceSetDigest`, `ActivityInputDigest`, and `ArtifactBinding { ref, digest }`; plain `string` and cross-kind assignment are forbidden without decoder/constructor; architecture MUST NOT assume `ArtifactRef` embeds a digest. |
| FR-ORCH-093 | Every provenance-critical producing Activity MUST return `ArtifactBinding` after atomic publish covering published bytes; Workflow MUST NEVER compute artifact digests or read artifact bytes; trusted consumers MUST re-verify bytes against `binding.digest`. |
| FR-ORCH-094 | `ExecutionStageResult` and `ValidationStageResult` MUST return `ArtifactBinding` fields (`executionDraft`/`workspaceChange`/`blockerEvidence`/`validationResult`); executor `blocked` MUST include decoder-checked `externalBlockCodes` that remain untrusted until blocked implementation validation and `ValidatedBlockedReview`. |
| FR-ORCH-095 | Terminal failure classification MUST use exactly: `artifact_digest_mismatch` for digest-bound byte re-reads (`ArtifactBinding`, `SnapshotContentDigest`, authorization payload rehash ≠ `AuthorizationDigest`, evidence item bytes, evidence payload rehash ≠ `EvidenceSetDigest`); `review_revision_mismatch` only for TreeRevision predicates; `orchestration_invariant_failed` for executionScopeKey mismatches, evidence digest metadata mismatches when payload rehash matches its own digest, same idempotency key with different `canonicalInputDigest`, and remaining cross-object mismatches; multi-failure precedence MUST be digest > revision > invariant; softened alternative-choice wording is forbidden. |
| FR-ORCH-096 | validate-impl idempotency MUST use `<scope>:validate-impl:<report-digest>:<source-binding-digest>:<logical-implementation-attempt>` where `sourceBindingDigest = sha256(versioned deterministic canonical serialization of ImplementationSourceProvenance)`. |
| FR-ORCH-097 | Candidate envelopes and validated reports MUST use `report: ArtifactBinding` (not parallel `reportRef`+`reportDigest`); `ImplementationReportCandidateEnvelope` completed/blocked branches MUST bind to `PassedValidationImplementationSource` / blocked sources respectively. |
| FR-ORCH-098 | Stage-result externalBlockCodes MUST equal source provenance codes for both validation and executor blocked paths before candidate acceptance; completed validation source MUST NOT contain codes. |
| FR-ORCH-099 | `RunReviewerInput.evidenceSet` MUST be `ReviewerEvidenceSet`; trusted producer is `validateImplementationReport` / `agent-report-validator`; before artifact-byte checks and model invocation the wrapper MUST enforce exact structural equality `input.evidenceSet == implementation.reviewerEvidenceSet` (mismatch → `orchestration_invariant_failed`); then re-hash payload and verify item bytes (mismatch → `artifact_digest_mismatch`); duplicate bindings and bare `ArtifactRef` MUST fail; Workflow MUST NOT compose or re-digest the set. |
| FR-ORCH-100 | `ReviewCandidateEnvelope` MUST use `review: ArtifactBinding` and `sourceImplementationReport: ArtifactBinding` (no parallel ref+digest fields) with `reviewedEvidenceSetDigest`, `sourceExecutionScopeKey`, and typed `SnapshotContentDigest` / `AuthorizationDigest` snapshot fields. |
| FR-ORCH-101 | validate-review idempotency MUST use `<scope>:validate-review:<candidate.review.digest>:<candidate.sourceImplementationReport.digest>:<candidate.reviewedEvidenceSetDigest>:<snapshot-id>:<authorization-digest>:<render-attempt>` constructed from envelope bindings without Workflow artifact reads; reviewer key MUST include evidence-set digest so changed evidence changes identity; same key + same `canonicalInputDigest` infra retry MUST reuse the same review binding; new render attempt MUST mint a new review binding. |
| FR-ORCH-102 | `FailedResult.failureEvidence` MUST be optional `ArtifactBinding` (absent when unpublished); bare `failureEvidenceRef` is forbidden; failure evidence without digest binding MUST fail decode. |
| FR-ORCH-103 | `ValidatedReviewProvenance.review` MUST equal `ReviewCandidateEnvelope.review`; validator MUST NOT create a new independent binding. |
| FR-ORCH-104 | Authoritative review/terminal/transition inputs MUST NOT use bare `ArtifactRef`; bare refs are allowed only for observational non-authoritative navigation such as `getArtifactRefs` Query results. |
| FR-ORCH-105 | `CorrectionTrigger` MUST continue to use `ArtifactBinding` fields exclusively for correction evidence. |
| FR-ORCH-106 | Nominal digest types MUST be `Sha256Digest<Kind>` with compile-time tests proving plain-string and cross-kind assignment failures, and runtime decoders rejecting uppercase, short, and non-hex digests. |
| FR-ORCH-107 | `AuthorizationDigest` MUST hash only versioned deterministic canonical serialization of `ReviewSnapshotAuthorizationPayloadV1`; self-referential hashing of a structure containing `authorizationDigest` is forbidden; changing any payload field MUST change the digest. |
| FR-ORCH-108 | `ExecutionScopeKey` MUST be nominal (`string & { readonly __brand: "ExecutionScopeKey" }`) and MUST appear on `WorkspaceRevisionMeasurement`, `ImplementationReportCandidateBase`, `ValidatedImplementationProvenance`, review authorization payload, `RunReviewerInput`, `ReviewCandidateEnvelope`, `ValidateImplementationReportInput.expectedExecutionScopeKey`, `ValidateReviewResultInput`, `ValidatedReviewProvenance`, and all terminal `RunTaskResult` variants. |
| FR-ORCH-109 | Trusted `ReviewerEvidenceSet` MUST be produced by `validateImplementationReport` / `agent-report-validator` per source-branch composition policy; Workflow MUST only forward the validated set; item order is identity; duplicates forbidden. |
| FR-ORCH-110 | Every side-effect Activity local idempotency record MUST be `LocalIdempotencyRecord` with `canonicalInputDigest: ActivityInputDigest` (semantic-input identity, not artifact/evidence byte provenance); cache hit with same key and different input digest MUST fail closed as `orchestration_invariant_failed` and MUST NOT be classified as `artifact_digest_mismatch`. |
| FR-ORCH-111 | Failed/Cancelled/CorrectionLimit terminal results MUST carry `executionScopeKey` equal to the current Workflow ExecutionScopeKey. |
| FR-ORCH-112 | Reviewer and validate-review idempotency identities MUST include `EvidenceSetDigest`; a changed evidence set MUST NOT reuse a prior review under the same logical attempt. |
| FR-ORCH-113 | Authorization payload rehash mismatch MUST classify as `artifact_digest_mismatch` before model invocation; cross-scope ReviewSnapshotRef or same task/correlation with different trusted scope MUST classify as `orchestration_invariant_failed` before model invocation. |
| FR-ORCH-114 | Validated review provenance MUST retain exact `reviewedImplementationReport: ArtifactBinding` and `reviewedEvidenceSetDigest`; terminal Ready/ExternalBlocked paths MUST reject stale evidence digests and cross-scope reviews. |
| FR-ORCH-115 | `ValidateImplementationReportInput.expectedExecutionScopeKey` MUST equal current trusted Workflow scope; validator MUST reject when `candidate.executionScopeKey` or executor-blocked `workspaceMeasurement.executionScopeKey` differs; `ValidatedImplementationProvenance.executionScopeKey` MUST be set only after these checks and MUST equal `expectedExecutionScopeKey`; candidate MUST NOT become validated-scope authority. |
| FR-ORCH-116 | Before artifact-byte checks and model invocation, trusted `runReviewer` wrapper MUST require exact structural equality `RunReviewerInput.evidenceSet == implementation.reviewerEvidenceSet` (schemaVersion, ordered items, each binding ref+digest, EvidenceSetDigest); inequality → `orchestration_invariant_failed` and model MUST NOT be invoked; `reviewedEvidenceSetDigest` MUST be copied from `implementation.reviewerEvidenceSet.digest` only after equality succeeds. |

## Acceptance criteria

| ID | Criterion | Covers |
|----|-----------|--------|
| AC-ORCH-001 | Happy path yields `ReadyForCommitResult` with full provenance invariants. | FR-ORCH-001,060 |
| AC-ORCH-002 | Worker restart resumes without duplicate local effects. | FR-ORCH-005,018 |
| AC-ORCH-003 | One validated `changes_required` cycle can accept; new `ReviewSnapshotRef` after re-validation. | FR-ORCH-014,072 |
| AC-ORCH-004 | Three failed corrections → `CorrectionLimitBlockedResult`. | FR-ORCH-015 |
| AC-ORCH-005 | Transient executor transport retry; correction unchanged. | FR-ORCH-017,040 |
| AC-ORCH-006 | Validation exit ≠ 0 → `VALIDATION_FAILED`; no implementation report. | FR-ORCH-016,054 |
| AC-ORCH-007 | Duplicate start does not create second active run. | FR-ORCH-008,009 |
| AC-ORCH-008 | Cancel during executor → `CancelledResult` + cleanup. | FR-ORCH-022 |
| AC-ORCH-009 | Cancel during validation → `CancelledResult` + cleanup evidence. | FR-ORCH-022 |
| AC-ORCH-010 | Stale review digest cannot authorize commit. | FR-ORCH-021,057 |
| AC-ORCH-011 | Schema-invalid assembled report → `implementation_report_invalid`. | FR-ORCH-017,075 |
| AC-ORCH-012 | Two malformed reviewer candidates → `review_result_invalid`. | FR-ORCH-017 |
| AC-ORCH-013 | Policy problems classify exactly per ADR single-outcome table. | FR-ORCH-062,075 |
| AC-ORCH-014 | Artifact digest mismatch → `artifact_digest_mismatch` per exact classifier. | FR-ORCH-019,092,093,095 |
| AC-ORCH-015 | Replay against compatible Worker succeeds. | FR-ORCH-036 |
| AC-ORCH-016 | Reviewer cannot write repository files / mutable worktree. | FR-ORCH-012 |
| AC-ORCH-017 | Executor lacks push credentials. | FR-ORCH-032 |
| AC-ORCH-018 | Event History fixtures exclude raw bytes/secrets/raw FS paths. | FR-ORCH-019,035 |
| AC-ORCH-019 | Queries return stage, outcome, refs, attempts. | FR-ORCH-023 |
| AC-ORCH-020 | No approve/reject/authorizeRerun Signal handlers on first-slice Workflow. | FR-ORCH-024 |
| AC-ORCH-021 | Local topology cites samples-server. | FR-ORCH-026 |
| AC-ORCH-022 | Production forbids public UI and auto-setup model. | FR-ORCH-027,029,030 |
| AC-ORCH-023 | Temporal DB ≠ product DB. | FR-ORCH-028 |
| AC-ORCH-024 | OpenAI Agents experimental integration non-foundational. | FR-ORCH-038 |
| AC-ORCH-025 | Correction counter independent of infra retry and render attempts. | FR-ORCH-040 |
| AC-ORCH-026 | Workflow ID never contains secrets/URLs/paths. | FR-ORCH-008,052 |
| AC-ORCH-027 | Private network boundary documented. | FR-ORCH-027,030 |
| AC-ORCH-028 | TA002–TA014 roadmap present with handoff to capability `003`. | roadmap |
| AC-ORCH-029 | TA001 has no runtime implementation/deps. | scope |
| AC-ORCH-030 | Feature `001` unchanged. | FR-ORCH-004 |
| AC-ORCH-031 | Audit includes cancel, authorizeRerun, terminals. | FR-ORCH-010,025 |
| AC-ORCH-032 | Search Attributes omit secrets; include RepositoryKey, TaskKey, both policy attrs. | FR-ORCH-037 |
| AC-ORCH-033 | Completed report only after validation passed. | FR-ORCH-054 |
| AC-ORCH-034 | Malicious IDs cannot escape artifact root. | FR-ORCH-043 |
| AC-ORCH-035 | Correlation ID ≠ Temporal Run ID; ExecutionScopeKey binds both. | FR-ORCH-042,053,088 |
| AC-ORCH-036 | No durable Task Tokens. | FR-ORCH-044 |
| AC-ORCH-037 | `CHANGES_REQUIRED` only after Validated changes_required. | FR-ORCH-046 |
| AC-ORCH-038 | At-least-once LLM side effects documented. | FR-ORCH-018 |
| AC-ORCH-039 | Non-cancellable cleanup scope for worktree and snapshot records. | FR-ORCH-022 |
| AC-ORCH-040 | Single-VPS non-HA documented. | FR-ORCH-027,048 |
| AC-ORCH-041 | Workflow does not read report artifacts. | FR-ORCH-020,031 |
| AC-ORCH-042 | Candidate impl cannot drive transition pre-validation. | FR-ORCH-020,041,078 |
| AC-ORCH-043 | Candidate review cannot drive transition pre-validation. | FR-ORCH-020,041 |
| AC-ORCH-044 | Reviewer blocked with correction-limit reason rejected. | FR-ORCH-015,046 |
| AC-ORCH-045 | `validation_failed` cannot be ExternalBlocker. | FR-ORCH-016,056 |
| AC-ORCH-046 | Executor external blocker → WorkspaceRevisionMeasurement → blocked impl. | FR-ORCH-050,074,086,087 |
| AC-ORCH-047 | Validation environment blocker → blocked_external source → blocked impl. | FR-ORCH-050,086 |
| AC-ORCH-048 | Malformed reviewer regeneration does not increment correction count. | FR-ORCH-040 |
| AC-ORCH-049 | Workflow ID delimiter collision impossible / keys rejected. | FR-ORCH-052 |
| AC-ORCH-050 | Noncanonical repository/task key rejected. | FR-ORCH-052 |
| AC-ORCH-051 | Reused correlation ID → `correlation_id_reused`. | FR-ORCH-053 |
| AC-ORCH-052 | CorrectionTrigger disallows mixed refs. | FR-ORCH-051 |
| AC-ORCH-053 | Validators have RO artifact, no workspace/snapshots, Temporal-only egress. | FR-ORCH-049,034 |
| AC-ORCH-054 | Result/candidate unions discriminated; impossible combos rejected. | FR-ORCH-006,045,064,078 |
| AC-ORCH-055 | Validator Activity cannot be dispatched to write Worker. | FR-ORCH-011,049 |
| AC-ORCH-056 | `assembleImplementationReport` cannot be dispatched to RO validator Worker. | FR-ORCH-011 |
| AC-ORCH-057 | Review validation binds exact snapshot identity + attempts + implementation digest. | FR-ORCH-057,083 |
| AC-ORCH-058 | Blocked implementation + accepted review → `review_result_invalid`. | FR-ORCH-058 |
| AC-ORCH-059 | Caller cannot set correction limit > 3. | FR-ORCH-059 |
| AC-ORCH-060 | Caller cannot increase render budgets. | FR-ORCH-059 |
| AC-ORCH-061 | Unknown orchestration policy version rejected at start. | FR-ORCH-059,062 |
| AC-ORCH-062 | Replay preserves orchestration policy version budgets. | FR-ORCH-036,059 |
| AC-ORCH-063 | Report-validator can poll/complete via Temporal. | FR-ORCH-034,067 |
| AC-ORCH-064 | Report-validator cannot reach arbitrary external endpoint. | FR-ORCH-034,067 |
| AC-ORCH-065 | Validation Worker can reach Temporal but not Internet. | FR-ORCH-034,067 |
| AC-ORCH-066 | Review envelope links snapshot authorization + implementation; model cannot choose metadata. | FR-ORCH-057,078 |
| AC-ORCH-067 | Review candidate from previous correction iteration rejected. | FR-ORCH-072,083 |
| AC-ORCH-068 | Correct taskKey but different implementation digest rejected. | FR-ORCH-057 |
| AC-ORCH-069 | Correct digest but different tree revision rejected. | FR-ORCH-057,061 |
| AC-ORCH-070 | Different requestCorrelationId rejected. | FR-ORCH-057,079 |
| AC-ORCH-071 | Repeated reviewer render for same exact source reuses idempotency semantics within scope. | FR-ORCH-063,088 |
| AC-ORCH-072 | Workspace changed after validation does not alter published SnapshotObject. | FR-ORCH-072 |
| AC-ORCH-073 | Stale review used after correction rejected. | FR-ORCH-072,083 |
| AC-ORCH-074 | `acceptedRevision` ≠ `reviewedTreeRevision` → `review_revision_mismatch` (TreeRevision-only class). | FR-ORCH-060,061,095 |
| AC-ORCH-075 | Explicit CommitTaskWorkflow receives exact accepted revision from source ReadyForCommitResult. | FR-ORCH-065 |
| AC-ORCH-076 | `ExternalBlockedResult` requires blocked impl + `ValidatedBlockedReview` + permitted source. | FR-ORCH-050,089 |
| AC-ORCH-077 | Multiple external codes preserved with exact equality. | FR-ORCH-068 |
| AC-ORCH-078 | Policy mismatch not masked as external reviewer blocker. | FR-ORCH-062,075 |
| AC-ORCH-079 | Search Attributes use RepositoryKey / TaskKey. | FR-ORCH-037 |
| AC-ORCH-080 | Reviewer receives authorized ReviewSnapshotRef / SnapshotObject, not mutable worktree. | FR-ORCH-012,069 |
| AC-ORCH-081 | Snapshot tree hash remeasured before model invocation. | FR-ORCH-071 |
| AC-ORCH-082 | Snapshot revision ≠ expected → model not invoked. | FR-ORCH-071 |
| AC-ORCH-083 | Prior-iteration ReviewSnapshotRef rejected for later logical attempt. | FR-ORCH-072 |
| AC-ORCH-084 | Correct impl digest + wrong snapshot authorization rejected. | FR-ORCH-083 |
| AC-ORCH-085 | Correct content digest + wrong observed tree revision rejected. | FR-ORCH-071 |
| AC-ORCH-086 | Executor blocked path always measures revision on agent-workspace. | FR-ORCH-074,087 |
| AC-ORCH-087 | Validation blocked_external path obtains trusted measured revision under invariants. | FR-ORCH-061 |
| AC-ORCH-088 | Blocked implementation without external codes fails decode. | FR-ORCH-073,064 |
| AC-ORCH-089 | Completed implementation with external codes fails decode. | FR-ORCH-073,064 |
| AC-ORCH-090 | Implementation policy mismatch always → `agent_policy_version_mismatch`. | FR-ORCH-075 |
| AC-ORCH-091 | Schema-invalid implementation always → `implementation_report_invalid`. | FR-ORCH-075 |
| AC-ORCH-092 | `REVIEW_SNAPSHOT_PREPARING` visible in diagrams. | FR-ORCH-076 |
| AC-ORCH-093 | Implementation candidate from previous iteration rejected. | FR-ORCH-079,085 |
| AC-ORCH-094 | Implementation candidate with wrong source digest rejected. | FR-ORCH-079,085 |
| AC-ORCH-095 | Implementation candidate with wrong logical attempt rejected. | FR-ORCH-079,085 |
| AC-ORCH-096 | Physical SnapshotObject reused for same tree is allowed. | FR-ORCH-069,081 |
| AC-ORCH-097 | ReviewSnapshotRef reused across logical attempts is rejected. | FR-ORCH-072,082 |
| AC-ORCH-098 | Same tree after correction gets new ReviewSnapshotRef authorization. | FR-ORCH-014,082 |
| AC-ORCH-099 | Wrong snapshotId with correct content digest rejected. | FR-ORCH-083 |
| AC-ORCH-100 | Wrong authorizationDigest with correct SnapshotObject rejected. | FR-ORCH-083 |
| AC-ORCH-101 | Wrong logicalReviewAttempt rejected. | FR-ORCH-083 |
| AC-ORCH-102 | Wrong renderAttempt rejected. | FR-ORCH-083 |
| AC-ORCH-103 | Accepted review with externalBlockCodes fails decode. | FR-ORCH-084,064 |
| AC-ORCH-104 | Blocked review with empty externalBlockCodes fails decode. | FR-ORCH-084,064 |
| AC-ORCH-105 | Executor result containing revision is rejected by decoder. | FR-ORCH-074,064 |
| AC-ORCH-106 | Blocked↔completed implementation candidate status/source swap rejected. | FR-ORCH-078,079,064 |
| AC-ORCH-107 | Executor-blocked candidate does not require a validation-result binding. | FR-ORCH-086,079 |
| AC-ORCH-108 | Completed candidate with executor-blocked source rejected. | FR-ORCH-078,064 |
| AC-ORCH-109 | Blocked candidate with validation `passed` source rejected. | FR-ORCH-078,064 |
| AC-ORCH-110 | Validation blocked candidate with wrong validation kind rejected. | FR-ORCH-079,086 |
| AC-ORCH-111 | Workspace measurement from another correlation rejected. | FR-ORCH-087,079 |
| AC-ORCH-112 | Workspace measurement from another logical implementation attempt rejected. | FR-ORCH-087,079 |
| AC-ORCH-113 | Ready result with stale accepted review rejected. | FR-ORCH-060,085 |
| AC-ORCH-114 | Ready result with correct digest but wrong snapshot authorization rejected. | FR-ORCH-060,085 |
| AC-ORCH-115 | External blocked result with review from another logical attempt rejected. | FR-ORCH-089,085 |
| AC-ORCH-116 | Authorized rerun does not reuse run-local idempotency records from prior correlation; same logical attempt/tree/digest in different scopes do not collide; infra retry within one scope returns same handle; SnapshotObject may reuse across scopes while authorization handle must not; stale executor/validation/assemble results from past correlation are not reused. | FR-ORCH-088,082 |
| AC-ORCH-117 | Validation source digest is available to Workflow from Activity result binding without reading artifact bytes. | FR-ORCH-092,093,094 |
| AC-ORCH-118 | Executor blocker evidence digest is available to Workflow from Activity result binding without reading artifact bytes. | FR-ORCH-092,093,094 |
| AC-ORCH-119 | Validation result actual bytes ≠ binding.digest → `artifact_digest_mismatch`. | FR-ORCH-093,095 |
| AC-ORCH-120 | Executor blocker evidence actual bytes ≠ binding.digest → `artifact_digest_mismatch`. | FR-ORCH-093,095 |
| AC-ORCH-121 | Validation blocked source codes ≠ stage-result codes → candidate rejected. | FR-ORCH-068,094,098 |
| AC-ORCH-122 | Executor blocked source codes ≠ decoded executor-result codes → candidate rejected. | FR-ORCH-068,094,098 |
| AC-ORCH-123 | Blocked implementation codes ≠ source codes → implementation report invalid. | FR-ORCH-050,068,089 |
| AC-ORCH-124 | Reviewer codes ≠ implementation/source codes → terminal ExternalBlockedResult not created. | FR-ORCH-050,068,089 |
| AC-ORCH-125 | Tree revision mismatch always → `review_revision_mismatch`. | FR-ORCH-061,095 |
| AC-ORCH-126 | Snapshot authorization-record digest mismatch with matching revision → `artifact_digest_mismatch`. | FR-ORCH-060,089,095 |
| AC-ORCH-127 | Artifact digest and revision both violated → `artifact_digest_mismatch` by precedence. | FR-ORCH-095 |
| AC-ORCH-128 | Completed validation source cannot contain externalBlockCodes. | FR-ORCH-064,086,098 |
| AC-ORCH-129 | `runReviewer` returns `review: ArtifactBinding` after atomic publish. | FR-ORCH-057,093,100 |
| AC-ORCH-130 | Review producer binding is available to Workflow without reading artifact bytes. | FR-ORCH-093,100,101 |
| AC-ORCH-131 | Review artifact changed after producer publish → `artifact_digest_mismatch`. | FR-ORCH-083,095,100 |
| AC-ORCH-132 | `ReviewCandidateEnvelope` with correct implementation ref but wrong digest is rejected. | FR-ORCH-083,100 |
| AC-ORCH-133 | Correct implementation digest with wrong ref is rejected. | FR-ORCH-083,100 |
| AC-ORCH-134 | Reviewer evidence actual bytes ≠ binding → model not invoked (`artifact_digest_mismatch`). | FR-ORCH-047,099,095 |
| AC-ORCH-135 | Bare evidence `ArtifactRef` fails runtime decoder. | FR-ORCH-099,104 |
| AC-ORCH-136 | `ValidatedReviewProvenance.review` ≠ candidate binding → reject. | FR-ORCH-084,103 |
| AC-ORCH-137 | `validate-review` idempotency key is constructed without Workflow-side artifact reads. | FR-ORCH-101 |
| AC-ORCH-138 | Failure evidence without digest binding fails decode. | FR-ORCH-102 |
| AC-ORCH-139 | Snapshot content digest fields use canonical `SnapshotContentDigest`. | FR-ORCH-092,100 |
| AC-ORCH-140 | Snapshot object bytes mismatch is classified exactly as `artifact_digest_mismatch`. | FR-ORCH-095 |
| AC-ORCH-141 | Authorization digest is computed without self-reference (payload-only hash). | FR-ORCH-070,107 |
| AC-ORCH-142 | Changing any authorization payload field changes AuthorizationDigest. | FR-ORCH-107 |
| AC-ORCH-143 | Changing only stored authorizationDigest yields `artifact_digest_mismatch`. | FR-ORCH-095,113 |
| AC-ORCH-144 | ReviewSnapshotRef from another ExecutionScopeKey is rejected before model invocation. | FR-ORCH-071,113 |
| AC-ORCH-145 | Same task/correlation with different trusted ExecutionScopeKey is rejected. | FR-ORCH-088,113 |
| AC-ORCH-146 | Reviewer evidence-set item bytes mismatch → model not invoked (`artifact_digest_mismatch`). | FR-ORCH-099,095 |
| AC-ORCH-147 | Permuting evidence items changes EvidenceSetDigest. | FR-ORCH-109 |
| AC-ORCH-148 | Duplicate evidence ArtifactBinding is rejected. | FR-ORCH-109 |
| AC-ORCH-149 | Review candidate with evidence digest from a prior logical attempt is rejected. | FR-ORCH-083,114 |
| AC-ORCH-150 | Reviewer idempotency does not reuse a review when evidence set changed. | FR-ORCH-063,112 |
| AC-ORCH-151 | Validated review preserves exact implementation binding and evidence digest. | FR-ORCH-084,114 |
| AC-ORCH-152 | Terminal ready with stale evidence digest is rejected. | FR-ORCH-060,114 |
| AC-ORCH-153 | External blocked result with cross-scope review is rejected. | FR-ORCH-089,114 |
| AC-ORCH-154 | Plain string is not assignable to ArtifactDigest at compile time. | FR-ORCH-092,106 |
| AC-ORCH-155 | ArtifactDigest is not assignable to AuthorizationDigest at compile time. | FR-ORCH-092,106 |
| AC-ORCH-156 | Runtime decoder rejects uppercase, short, and non-hex digests. | FR-ORCH-092,106 |
| AC-ORCH-157 | Same local idempotency key with different canonicalInputDigest fails closed. | FR-ORCH-110 |
| AC-ORCH-158 | Infra retry with same key and same input digest returns prior output. | FR-ORCH-082,110 |
| AC-ORCH-159 | Implementation candidate with wrong ExecutionScopeKey is rejected. | FR-ORCH-079,115 |
| AC-ORCH-160 | Same task/correlation/attempt/source but different trusted scope cannot become `ValidatedImplementationReport`. | FR-ORCH-115 |
| AC-ORCH-161 | Executor-blocked workspace measurement with foreign scope is rejected. | FR-ORCH-115,087 |
| AC-ORCH-162 | Different but internally valid `evidenceSet` → `orchestration_invariant_failed`; model not invoked. | FR-ORCH-099,116 |
| AC-ORCH-163 | Same digest metadata but different ordered evidence items is rejected before model. | FR-ORCH-116 |
| AC-ORCH-164 | Exact `implementation.reviewerEvidenceSet` is allowed to proceed to byte/payload verification. | FR-ORCH-116 |
| AC-ORCH-165 | `reviewedEvidenceSetDigest` is copied from validated implementation evidence provenance. | FR-ORCH-057,116 |

## Failure modes

| ID | Trigger | Handling | Result |
|----|---------|----------|--------|
| FM-ORCH-001 | Worker crash | Replay | Continues |
| FM-ORCH-002 | Transient model failure | Activity retry | Success or typed fail |
| FM-ORCH-003 | Schema-invalid assembled report | No correction | `implementation_report_invalid` |
| FM-ORCH-004 | Review render budget exhausted | Retain candidates | `review_result_invalid` |
| FM-ORCH-005 | Domain validation fail | Correction; no impl report | `VALIDATION_FAILED` |
| FM-ORCH-006 | Correction limit | Workflow block code | `CorrectionLimitBlockedResult` |
| FM-ORCH-007 | Duplicate active start | Attach/conflict | No second executor |
| FM-ORCH-008 | Cancellation | Cleanup worktree + snapshot records | `CancelledResult` |
| FM-ORCH-009 | ArtifactBinding byte digest mismatch | Fail closed | `artifact_digest_mismatch` |
| FM-ORCH-010 | Agent policy unavailable | Exact code | `FailedResult` |
| FM-ORCH-011 | Path / malicious IDs | Reject | `FailedResult` |
| FM-ORCH-012 | Nondeterministic deploy | Block deploy | Ops fix |
| FM-ORCH-013 | UI exposure | Private access | Ops incident |
| FM-ORCH-014 | Stale accept (target HEAD moved after acceptance) | CommitTaskWorkflow reject with `commit_ref_conflict`; no ref mutation | Implemented |
| FM-ORCH-015 | Workspace escape | Containment | failed/blocked |
| FM-ORCH-016 | Non-digest / non-revision terminal provenance defect | `orchestration_invariant_failed` | `FailedResult` |
| FM-ORCH-017 | Provider timeout after accept | At-least-once controls | Possible duplicate call |
| FM-ORCH-018 | Single-VPS host loss | Restore | Ops restore |
| FM-ORCH-019 | Executor render budget exhausted | `execution_draft_invalid` | `FailedResult` |
| FM-ORCH-020 | Correlation reuse | Fail closed | Rejected start or `FailedResult` |
| FM-ORCH-021 | External/env/executor blocker | Discriminated source + blocked path | `ExternalBlockedResult` |
| FM-ORCH-022 | Unbound digest/snapshot/attempt/source | Reject / invalid | render retry or failed |
| FM-ORCH-023 | Unknown orchestration policy version | Fail closed at start | `StartRejectionCode` |
| FM-ORCH-024 | Tree revision chain mismatch | Fail closed | `review_revision_mismatch` |
| FM-ORCH-025 | Stale envelope / snapshot handle | Reject binding | invalid / failed |
| FM-ORCH-026 | Report-validator non-Temporal egress | Deny | ops/security incident or test fail |
| FM-ORCH-027 | Unknown agent policy version at start | Fail closed at start | `unknown_agent_policy_version` |
| FM-ORCH-028 | Implementation policyVersion ≠ expected | Exact code | `agent_policy_version_mismatch` |
| FM-ORCH-029 | Snapshot revision ≠ expected before model | Do not invoke model | invalid / failed |
| FM-ORCH-030 | Review snapshot authorization-record digest mismatch | Fail closed | `artifact_digest_mismatch` |
| FM-ORCH-031 | Stale implementation candidate / wrong attempt/source | Reject validate-impl | invalid / failed |
| FM-ORCH-032 | Reused ReviewSnapshotRef across logical attempts/scopes | Reject | invalid / failed |
| FM-ORCH-033 | Executor result includes revision field | Decoder reject | invalid / failed |
| FM-ORCH-034 | Cross-correlation local idempotency collision | Scope isolation | no reuse |
| FM-ORCH-035 | Terminal Ready/ExternalBlocked non-digest/non-revision provenance mismatch | Fail closed | `orchestration_invariant_failed` |
| FM-ORCH-036 | Validation/blocker/review/measurement artifact bytes ≠ binding | Fail closed | `artifact_digest_mismatch` |
| FM-ORCH-037 | Multiple terminal predicates fail together | Apply fixed precedence | digest > revision > invariant |
| FM-ORCH-038 | Source/implementation/review/result externalBlockCodes inequality | Reject / fail closed | invalid or `orchestration_invariant_failed` |
| FM-ORCH-039 | Completed validation source carries externalBlockCodes | Decoder / validate reject | invalid |
| FM-ORCH-040 | Review artifact TOCTOU after producer publish | Fail closed | `artifact_digest_mismatch` |
| FM-ORCH-041 | Bare reviewer evidence ref / bare failureEvidenceRef | Decoder reject | invalid |
| FM-ORCH-042 | Validated review binding ≠ candidate review binding | Reject | invalid / failed |
| FM-ORCH-043 | Snapshot content bytes ≠ SnapshotContentDigest | Fail closed | `artifact_digest_mismatch` |
| FM-ORCH-044 | Authorization payload actual hash ≠ authorizationDigest | Fail closed; model not invoked | `artifact_digest_mismatch` |
| FM-ORCH-045 | Evidence item bytes ≠ ArtifactBinding.digest | Fail closed; model not invoked | `artifact_digest_mismatch` |
| FM-ORCH-046 | Evidence payload hash ≠ EvidenceSetDigest | Fail closed; model not invoked | `artifact_digest_mismatch` |
| FM-ORCH-047 | ExecutionScopeKey equality mismatch / cross-scope review | Fail closed | `orchestration_invariant_failed` |
| FM-ORCH-048 | Evidence digest metadata ≠ expected while payload rehash matches own digest | Fail closed | `orchestration_invariant_failed` |
| FM-ORCH-049 | Same local idempotency key + different canonicalInputDigest | Fail closed | `orchestration_invariant_failed` |
| FM-ORCH-050 | Duplicate evidence binding / bare evidence ArtifactRef | Decoder / wrapper reject | invalid / `artifact_digest_mismatch` |
| FM-ORCH-051 | Implementation candidate / measurement ExecutionScopeKey ≠ expected trusted scope | Fail closed | `orchestration_invariant_failed` |
| FM-ORCH-052 | RunReviewer evidenceSet ≠ implementation.reviewerEvidenceSet | Fail closed; model not invoked | `orchestration_invariant_failed` |

## Security requirements

1. Prompt injection from task/repo text.
2. Agents must not modify `.agent/` or out-of-scope generated artifacts.
3. Secret read/escape/Docker sibling prevention.
4. Reviewer write prevention; mutable worktree not mounted for reviewer.
5. Duplicate workflow, correlation reuse, unbound review/snapshot/attempt/source, budget override prevention.
6. Temporal credential/UI exposure prevention.
7. Path traversal / malicious key prevention; no raw FS paths in history.
8. No raw artifact bytes or Task Tokens in Workflow history.
9. Workflow Worker must not read/validate report artifacts or compute digests; digests arrive only via `ArtifactBinding`.
10. Report validators must not share write mounts with validation/assemble Workers.
11. Non-Temporal egress denied or allowlisted per Worker role; Temporal always reachable.
12. Envelope/snapshot/authorization/source metadata trusted-code-authored only.
13. Immutable snapshot objects remeasured before model invocation; reviewer evidence-set items and payload digest verified before model; authorization payload rehashed before model.
14. Executor never accepted as TreeRevision authority.
15. Authorized reruns must not reuse run-local idempotency records.
16. Bare authoritative `ArtifactRef` forbidden on review/terminal/transition paths.
17. AuthorizationDigest has no self-reference; ExecutionScopeKey is trusted-context-derived.
18. Local idempotency cache hits require matching canonicalInputDigest.

## Operational requirements

- Logs: Workflow ID, Temporal Run ID, correlation ID, ExecutionScopeKey, taskKey, both policy versions, logical implementation/review attempts, render attempts, digests, TreeRevision, source kind, snapshotId/objectId/authorizationDigest.
- Metrics: queue/dispatch violations, validation latency, render exhaustions, stale-candidate rejects, snapshot-auth rejects, cross-scope reuse attempts, cleanup failures, egress denials.
- Alerts: Worker down, Temporal unhealthy, cleanup failures, elevated fail/block rate.
- Retention/backup/RPO/RTO: TA013.3 is **accepted as implementation** for encrypted
  off-host restic backup (RPO≤24h), restore playbooks/drills, Temporal namespace
  retention 30d, local closed-scope retention 37d, SnapshotObject mark-and-sweep
  GC, and explicit NON-HA host-loss restore semantics.
  **`RTO <= 4h` remains a target** until a real Temporal+mTLS recovery drill PASSes
  (PostgreSQL restore-drill PASS alone is insufficient).
  Accepted snapshot objects/handles may persist until retention GC.
- TA013.1 containment substrate, TA013.2 Ansible/systemd/OS/Temporal authorization,
  and TA013.3 lifecycle/recovery are accepted as repository implementation.
  **Live VPS apply remains a separate explicit operator action** and is not part of
  implementation acceptance. Optional VPS profile remains supported; primary product
  direction is **local-first** on a single developer workstation.
- Local-first control plane / orchestration MUST NOT require Internet access beyond
  local Temporal + local Workers. Model-provider network requirements remain
  provider-specific and must not be conflated with control-plane offline capability.

## Assumptions

1. `.agent/` `1.0.0` remains process authority.
2. Private/VPN access for Temporal UI.
3. Single-VPS Ansible ops without HA claims.
4. Trusted registry issues `repositoryKey` values.
5. SDK/server pins deferred to later TAs.
6. Trusted Git/workspace code can compute TreeRevision and publish measurements/snapshots.

## Explicit out-of-scope list

- Product `001` tasks; multi-cluster HA; Async Activity Completion; marketplace/SaaS
  orchestrator; multi-user accounts/tenants/RBAC/OAuth; web control UI; mandatory
  remote Git; push/PR credentials in executor/reviewer.
- Plan/campaign scheduling and autonomous next-task loops (capability `003`).

## TA014 — Auditable Authorized Rerun (accepted)

Closes deferred FR-ORCH-010 / `authorizeRerun`. After TA014, this capability is a
stable reusable **Task Execution Plane** except for ordinary maintenance.

### Semantics

```text
ordinary workflow:start          → unchanged (FAIL + REJECT_DUPLICATE)
authorizeRerun (trusted Client)  → only when prior execution is closed
                                 → new Temporal execution, same workflowId
                                 → fresh trusted UUIDv4 requestCorrelationId
                                 → new ExecutionScopeKey
```

Required properties:

1. Ordinary `workflow:start` behavior remains unchanged.
2. Ordinary start after a closed execution remains rejected.
3. Rerun requires a separate explicit trusted CLI/Client operation (`authorizeRerun`).
4. Rerun is allowed only after the previous Workflow execution is closed; a running/open
   execution MUST NOT be silently replaced (`workflowIdConflictPolicy: FAIL` remains).
5. `workflowId` continues to identify the logical `repositoryKey`/`taskKey` pair.
6. Rerun creates a new Temporal execution (new Run ID) under Workflow ID reuse policy
   appropriate to authorized start (not ordinary `REJECT_DUPLICATE`).
7. Trusted code generates a fresh UUIDv4 `requestCorrelationId`; caller MUST NOT provide
   or reuse one (stricter than ordinary start CLI which currently accepts a caller UUID).
8. New correlation ⇒ new `ExecutionScopeKey`; no run-local workspace/artifact/idempotency/
   authorization state from the previous execution may become authority for the new one.
9. Globally content-addressed immutable `SnapshotObject` reuse remains allowed where
   existing contracts already permit it.
10. The rerun operation is auditable (operator action, prior run identity, new correlation,
    new scope, resolved base revision).
11. No Signal on a closed Workflow simulates rerun.
12. Arbitrary caller-supplied Git SHA MUST NOT become trusted base authority on this path.

### Base-revision rule (single deterministic rule)

**Rule:** On `authorizeRerun`, `baseRevision` is the current tip commit of the
repository’s configured trusted commit target ref (`LEWO_COMMIT_TARGET_REF` /
equivalent repository binding). The caller MUST NOT supply `baseRevision`, MUST NOT
supply an arbitrary Git SHA, and MUST NOT choose an alternative target ref through
the rerun request.

**Trusted resolution boundary:** Tip resolution uses the narrow existing read-only
seam: configured `LEWO_REPOSITORY_KEY` / `LEWO_REPOSITORY_ROOT` /
`LEWO_COMMIT_TARGET_REF` (same binding surface as TA012 commit) +
`ConfigRepositoryRegistry` + `readRefCommit` (`git rev-parse <ref>^{commit}`).
The Client does **not** gain broad repository mutation authority or a generic Git
service. See `agent-orchestration/test/TA014-coverage.md`.

**Justification:** Existing start contracts already treat `baseRevision` as a full commit
id that must exist in the local repository and become workspace HEAD. Commit authority
requires the target ref tip equal the trusted `sourceBaseRevision` at commit time
(TA012). Resolving tip on rerun yields one rule without inventing modes:

- after failed/blocked/cancelled → tip usually unchanged → retry from same base;
- after successful trusted commit → tip advanced → next attempt starts from committed tip;
- after `ReadyForCommit` without commit → tip unchanged → safe re-attempt from same base.

Ordinary `workflow:start` may continue to accept explicit `--base-revision` for the
first authorized start of a task.

### TA014 non-goals

- Automatic task advancement / task-plan scheduling
- Automatic commit / push / PR / remote Git integration
- Multiple rerun modes (resume-from-accepted, rebase-from-caller-sha, etc.)
- Changing Event History contracts of existing closed executions

## Traceability matrix

| Requirement | ADR | Plan | Entity | AC | TA |
|-------------|-----|------|--------|----|----|
| FR-ORCH-086–087,091,098 | Source provenance + codes | Lifecycle paths | ImplementationSourceProvenance; WorkspaceRevisionMeasurement | AC-046–047,107–112,121–124,128 | TA004,TA006,TA007,TA009 |
| FR-ORCH-078–079,097,115 | Discriminated candidate envelopes + bindings + scope | assemble/validate-impl | ImplementationReportCandidateEnvelope; ValidateImplementationReportInput | AC-106,108–110,159–161 | TA004,TA006 |
| FR-ORCH-088,082,043,096,110 | ExecutionScopeKey + sourceBindingDigest + input-digest guard | Idempotency matrix | ExecutionScopeKey; LocalIdempotencyRecord | AC-071,116,157–158 | TA004,TA005,TA007 |
| FR-ORCH-060,085,089,095,114 | Terminal invariants + exact classifier | Result mapping | ReadyForCommitResult; ExternalBlockedResult | AC-001,113–115,125–127,152–153 | TA004,TA005,TA010 |
| FR-ORCH-092–094,106 | ArtifactBinding stage outputs + nominal digests | Stage unions | ArtifactBinding; Sha256Digest<Kind>; ExecutionStageResult; ValidationStageResult | AC-117–120,154–156 | TA004,TA006,TA007,TA009 |
| FR-ORCH-045,090 | Closed enums | Contracts | ValidationStatus; WorkflowBlockCode | AC-054 | TA004 |
| FR-ORCH-069–072,081–084,100,103,107 | Snapshot object vs authorization payload + review bindings | Snapshot/review lifecycle | SnapshotObjectRef; ReviewSnapshotAuthorizationPayloadV1; ReviewCandidateEnvelope | AC-080–085,096–102,129–136,139–145 | TA004,TA006,TA007,TA010 |
| FR-ORCH-047,057,099–101,109,112,116 | ReviewerEvidenceSet + producer binding + equality | Review path | RunReviewerInput; ReviewerEvidenceSet; ReviewCandidateEnvelope | AC-129–135,137,146–151,162–165 | TA004,TA005,TA006,TA010 |
| FR-ORCH-102,104 | Terminal/observational ref boundary | Result mapping | FailedResult; Queries | AC-138 | TA004 |
| FR-ORCH-070,107,113 | Authorization payload without self-reference | Snapshot/review lifecycle | ReviewSnapshotAuthorizationPayloadV1; ReviewSnapshotRef | AC-141–145 | TA004,TA005,TA007,TA010 |
| FR-ORCH-088,108,111,115 | Nominal ExecutionScopeKey authority + terminal/validate-impl fields | Idempotency / terminals / validate-impl | ExecutionScopeKey; ValidateImplementationReportInput; RunTaskResult | AC-035,144–145,152–153,159–161 | TA004,TA005,TA006,TA007 |
| FR-ORCH-092,106 | Nominal digest kinds + decoders | Contracts / type tests | Sha256Digest<Kind> | AC-154–156 | TA004 |
| FR-ORCH-110,112 | LocalIdempotencyRecord input-digest guard | Idempotency matrix | LocalIdempotencyRecord; ActivityInputDigest | AC-150,157–158 | TA004,TA005 |
| FR-ORCH-074 | Executor no revision authority + blocker binding/codes | Blocked executor path | ExecutionStageResult | AC-086,105,118,120,122 | TA004,TA007 |
| FR-ORCH-062,075 | Exact policy mismatch | Policy table | StartRejectionCode; WorkflowFailureCode | AC-013,090–091 | TA004 |
| FR-ORCH-014,105,114 | New logical snapshot/evidence per correction | Correction loop | ReviewSnapshotRef; ReviewerEvidenceSet; CorrectionTrigger | AC-003,097–098,149–150 | TA011 |
| FR-ORCH-065,077 | Commit exact revision | Commit boundary | CommitAuthorization | AC-075 | TA012 |

Security requirements map to TA004/TA006/TA007/TA008/TA009/TA010/TA013 controls.
