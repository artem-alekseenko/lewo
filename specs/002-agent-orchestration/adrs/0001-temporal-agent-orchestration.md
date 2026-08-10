# ADR 0001: Temporal Agent Orchestration

- **Status**: Accepted
- **Date**: 2026-07-31
- **Decision owners**: Developer-platform and security architecture
- **Related requirements**: FR-ORCH-001 through FR-ORCH-116, AC-ORCH-001 through
  AC-ORCH-165, FM-ORCH-001 through FM-ORCH-052, security requirements in [spec.md](../spec.md)
- **Related research**: [research.md](../research.md)

## Context

Learning Words needs durable orchestration for a multi-stage developer workflow with
independent review, bounded correction, deterministic validation, and strict separation
from product feature `001-language-profile-onboarding`.

Implementation reports may originate from completed validation, validation external
blockers, or executor blockers that never entered validation. Forcing a
validation-result binding on executor-blocked paths is incorrect. Authorized reruns reuse
Workflow ID, so local idempotency must be scoped by `(namespace, workflowId,
requestCorrelationId)`, not Workflow ID alone.

Accepted by human architecture review on 2026-08-01.

## Decision

Adopt **Temporal** as the durable orchestrator and the **TypeScript SDK** as the
implementation language. Workflow transitions only after trusted validators return
discriminated `Validated*` envelopes bound by `ArtifactBinding` (ref+digest), TreeRevision,
fully discriminated implementation source provenance, logical attempts, exact
`ReviewSnapshotRef` authorization, and execution-scoped idempotency. Producing trusted
Activities compute digests after atomic publish; Workflow never computes digests or reads
artifact bytes.

## Decision drivers

1. Durable correction loops with Worker restart recovery.
2. Deterministic replay as a release contract.
3. Discriminated implementation source (validation vs executor-blocked).
4. Discriminated completed/blocked candidate envelopes matching source branches.
5. Execution-scoped idempotency isolating authorized reruns.
6. Full terminal provenance for ReadyForCommit and ExternalBlocked results.
7. Physical SnapshotObject reuse without cross-attempt / cross-scope authorization reuse.
8. Executor never supplies TreeRevision authority.
9. Exact single-outcome agent-policy mismatch classification.
10. Closed enums kept consistent across ADR / data model / spec.
11. Role-specific egress with Temporal always reachable.
12. Canonical `ArtifactBinding` so provenance digests are never assumed inside `ArtifactRef`.
13. External blocker codes survive source → implementation → review → terminal result.
14. Exact terminal failure-code classifier with fixed multi-failure precedence.
15. Nominal digest kinds; AuthorizationDigest without self-reference.
16. Trusted ReviewerEvidenceSet producer and ExecutionScopeKey authority.
17. Fail-closed LocalIdempotencyRecord canonicalInputDigest guard.

## Workflow boundary

Workflow code contains deterministic orchestration only. It MUST NOT call LLMs, touch the
filesystem, mount artifacts, run verifiers, or receive raw JSON reports.

Initial Workflows: `RunTaskWorkflow` and `CommitTaskWorkflow` (TA012).
Workflow-only orchestration Worker hosts both; Git mutation is Activity-only on
`agent-commit`.

### Commit trust topology (TA012)

```text
Trusted Client (workflow:commit)
  → loads completed RunTaskWorkflow result by sourceWorkflowId + firstExecutionRunId
  → only outcome ready_for_commit may start CommitTaskWorkflow
  → caller MUST NOT override acceptedRevision / targetRef / message / author

CommitTaskWorkflow (agent-orchestration, Workflow-only)
  → no requestCancellation Signal (short irreversible op)
  → schedules commitAcceptedRevision on agent-commit

commitAcceptedRevision (agent-commit, Activity-only)
  → re-verifies ReadyForCommit provenance + retained snapshot authorization
  → requires WorkspaceCleanupTombstone v2 (baseRevision + repositoryKey)
  → local git commit of exact accepted TreeRevision; no push
```

## Contracts

```ts
type ReviewVerdict = "accepted" | "changes_required" | "blocked";

type ValidationStatus =
  | "passed"
  | "failed_domain"
  | "blocked_external"
  | "failed_technical";

type TreeRevision = string;

type WorkspaceRef = { readonly __brand: "WorkspaceRef"; readonly id: string };

type Sha256Text = `sha256:${string}`;

type Sha256Digest<Kind extends string> =
  Sha256Text & {
    readonly __sha256DigestKind: Kind;
  };

type ArtifactDigest =
  Sha256Digest<"artifact">;

type SnapshotContentDigest =
  Sha256Digest<"snapshot-content">;

type AuthorizationDigest =
  Sha256Digest<"review-snapshot-authorization">;

type SourceBindingDigest =
  Sha256Digest<"implementation-source">;

type EvidenceSetDigest =
  Sha256Digest<"reviewer-evidence-set">;

type ActivityInputDigest =
  Sha256Digest<"activity-input">;

// runtime decoder of every Sha256Digest<Kind> MUST enforce:
//   ^sha256:[0-9a-f]{64}$
// plain string and cross-kind assignment are type-invalid without decoder.

interface ArtifactBinding {
  ref: ArtifactRef;
  digest: ArtifactDigest;
}

type ExecutionScopeKey =
  string & {
    readonly __brand: "ExecutionScopeKey";
  };
// authoritative: artifactDirectoryKey =
//   base32(sha256(namespace + "\0" + workflowId + "\0" + requestCorrelationId))
// NOT a caller-controlled RunTaskInput field; derived by trusted start boundary
// or Workflow from trusted Temporal context (exact SDK spelling → TA004).

interface LocalIdempotencyRecord<Output> {
  keyVersion: "1";
  activityName: string;
  executionScopeKey: ExecutionScopeKey;
  canonicalInputDigest: ActivityInputDigest;
  output: Output;
}

interface ReviewerEvidenceSetPayloadV1 {
  schemaVersion: "reviewer-evidence-set/1";
  items: readonly [
    ArtifactBinding,
    ...ArtifactBinding[],
  ];
}

interface ReviewerEvidenceSet {
  payload: ReviewerEvidenceSetPayloadV1;
  digest: EvidenceSetDigest;
}

type ExternalWorkflowBlockCode =
  | "external_prerequisite"
  | "environment_unavailable"
  | "normative_conflict";

type NonEmptyExternalBlockCodes = readonly [
  ExternalWorkflowBlockCode,
  ...ExternalWorkflowBlockCode[],
];

type WorkflowBlockCode =
  | "correction_limit_exceeded"
  | ExternalWorkflowBlockCode;

type WorkflowFailureCode =
  | "implementation_report_invalid"
  | "review_result_invalid"
  | "execution_draft_invalid"
  | "artifact_digest_mismatch"
  | "review_revision_mismatch"
  | "orchestration_invariant_failed"
  | "correlation_id_reused"
  | "agent_policy_unavailable"
  | "agent_policy_version_mismatch";

type StartRejectionCode =
  | "unknown_orchestration_policy_version"
  | "unknown_agent_policy_version"
  | "invalid_repository_key"
  | "invalid_task_key"
  | "correlation_id_reused";

type OrchestrationPolicyVersion = "1.0.0";

interface OrchestrationPolicyV1 {
  version: "1.0.0";
  maxCorrectionAttempts: 3;
  maxExecutorRenderAttempts: 2;
  maxReviewRenderAttempts: 2;
}

interface RunTaskInput {
  repositoryKey: string;
  taskKey: string;
  baseRevision: string;
  requestCorrelationId: string;
  orchestrationPolicyVersion: OrchestrationPolicyVersion;
  policyVersion: string;
}

type ExecutionStageResult =
  | {
      kind: "draft_ready";
      executionDraft: ArtifactBinding;
      workspaceChange: ArtifactBinding;
    }
  | {
      kind: "blocked";
      blockerEvidence: ArtifactBinding;
      externalBlockCodes: NonEmptyExternalBlockCodes;
    };

type ValidationStageResult =
  | {
      kind: "passed";
      validationResult: ArtifactBinding;
      validatedTreeRevision: TreeRevision;
    }
  | {
      kind: "failed_domain";
      validationResult: ArtifactBinding;
    }
  | {
      kind: "blocked_external";
      validationResult: ArtifactBinding;
      measuredTreeRevision: TreeRevision;
      externalBlockCodes: NonEmptyExternalBlockCodes;
    }
  | {
      kind: "failed_technical";
      validationResult: ArtifactBinding;
    };

interface WorkspaceRevisionMeasurement {
  measurement: ArtifactBinding;
  workspaceRef: WorkspaceRef;
  treeRevision: TreeRevision;
  executionScopeKey: ExecutionScopeKey;
  taskKey: string;
  requestCorrelationId: string;
  logicalImplementationAttempt: number;
}

type ImplementationSourceProvenance =
  | ValidationImplementationSource
  | ExecutorBlockedImplementationSource;

type ValidationImplementationSource =
  | PassedValidationImplementationSource
  | BlockedExternalValidationImplementationSource;

interface PassedValidationImplementationSource {
  kind: "validation";
  validationKind: "passed";
  validationResult: ArtifactBinding;
  treeRevision: TreeRevision;
  externalBlockCodes?: never;
}

interface BlockedExternalValidationImplementationSource {
  kind: "validation";
  validationKind: "blocked_external";
  validationResult: ArtifactBinding;
  treeRevision: TreeRevision;
  externalBlockCodes: NonEmptyExternalBlockCodes;
}

interface ExecutorBlockedImplementationSource {
  kind: "executor_blocked";
  blockerEvidence: ArtifactBinding;
  externalBlockCodes: NonEmptyExternalBlockCodes;
  workspaceMeasurement: WorkspaceRevisionMeasurement;
}

/** Observed SemVer on an assembled candidate (not the closed supported type). */
type CandidateAgentPolicyVersion = string & {
  readonly __brand: "CandidateAgentPolicyVersion";
};

interface ImplementationReportCandidateBase {
  report: ArtifactBinding;
  executionScopeKey: ExecutionScopeKey;
  sourceTaskKey: string;
  sourceRequestCorrelationId: string;
  logicalImplementationAttempt: number;
  /**
   * Observed SemVer from trusted assembly — not raw `.agent` JSON.
   * Structural decode accepts any SemVer-compatible string; equality with the
   * closed supported AgentPolicyVersion is enforced by validateImplementationReport.
   */
  policyVersion: CandidateAgentPolicyVersion;
  source: ImplementationSourceProvenance;
}

type ImplementationReportCandidateEnvelope =
  | CompletedImplementationReportCandidateEnvelope
  | BlockedImplementationReportCandidateEnvelope;

interface CompletedImplementationReportCandidateEnvelope
  extends ImplementationReportCandidateBase {
  status: "completed";
  source: PassedValidationImplementationSource;
}

interface BlockedImplementationReportCandidateEnvelope
  extends ImplementationReportCandidateBase {
  status: "blocked";
  source:
    | ExecutorBlockedImplementationSource
    | BlockedExternalValidationImplementationSource;
}

interface ValidateImplementationReportInput {
  candidate: ImplementationReportCandidateEnvelope;
  expectedSource: ImplementationSourceProvenance;
  expectedExecutionScopeKey: ExecutionScopeKey;
  expectedTreeRevision: TreeRevision;
  expectedTaskKey: string;
  expectedRequestCorrelationId: string;
  expectedLogicalImplementationAttempt: number;
  expectedAgentPolicyVersion: AgentPolicyVersion;
}

interface ValidatedImplementationProvenance {
  report: ArtifactBinding;
  executionScopeKey: ExecutionScopeKey;
  taskKey: string;
  requestCorrelationId: string;
  logicalImplementationAttempt: number;
  source: ImplementationSourceProvenance;
  validatedTreeRevision: TreeRevision;
  reviewerEvidenceSet: ReviewerEvidenceSet;
}

type ValidatedImplementationReport =
  | ValidatedCompletedImplementationReport
  | ValidatedBlockedImplementationReport;

interface ValidatedCompletedImplementationReport
  extends ValidatedImplementationProvenance {
  status: "completed";
  policyVersion: AgentPolicyVersion;
  schemaVersion: string;
  declaredExternalBlockCodes?: never;
}

interface ValidatedBlockedImplementationReport
  extends ValidatedImplementationProvenance {
  status: "blocked";
  policyVersion: AgentPolicyVersion;
  schemaVersion: string;
  declaredExternalBlockCodes: NonEmptyExternalBlockCodes;
}

interface SnapshotObjectRef {
  objectId: string;
  treeRevision: TreeRevision;
  contentDigest: SnapshotContentDigest;
}

interface ReviewSnapshotAuthorizationPayloadV1 {
  schemaVersion: "review-snapshot-authorization/1";
  snapshotId: string;
  objectRef: SnapshotObjectRef;
  sourceWorkspaceRef: WorkspaceRef;
  sourceImplementationReport: ArtifactBinding;
  createdForExecutionScopeKey: ExecutionScopeKey;
  createdForTaskKey: string;
  createdForRequestCorrelationId: string;
  createdForLogicalReviewAttempt: number;
}

interface ReviewSnapshotRef {
  authorization: ReviewSnapshotAuthorizationPayloadV1;
  authorizationDigest: AuthorizationDigest;
  // authorizationDigest = sha256(canonical serialization of
  // ReviewSnapshotAuthorizationPayloadV1 only); NOT self-referential
}

interface PrepareReviewSnapshotInput {
  workspaceRef: WorkspaceRef;
  treeRevision: TreeRevision;
  implementationReport: ArtifactBinding;
  executionScopeKey: ExecutionScopeKey;
  taskKey: string;
  requestCorrelationId: string;
  logicalReviewAttempt: number;
}

interface RunReviewerInput {
  implementation: ValidatedImplementationReport;
  reviewSnapshotRef: ReviewSnapshotRef;
  evidenceSet: ReviewerEvidenceSet;
  executionScopeKey: ExecutionScopeKey;
  taskKey: string;
  requestCorrelationId: string;
  logicalReviewAttempt: number;
  renderAttempt: number;
}

interface ReviewCandidateEnvelope {
  review: ArtifactBinding;
  reviewSnapshotRef: ReviewSnapshotRef;
  sourceImplementationReport: ArtifactBinding;
  reviewedEvidenceSetDigest: EvidenceSetDigest;
  sourceExecutionScopeKey: ExecutionScopeKey;
  expectedTreeRevision: TreeRevision;
  observedSnapshotTreeRevision: TreeRevision;
  snapshotContentDigest: SnapshotContentDigest;
  snapshotAuthorizationDigest: AuthorizationDigest;
  sourceTaskKey: string;
  sourceRequestCorrelationId: string;
  logicalReviewAttempt: number;
  renderAttempt: number;
}

interface ValidateReviewResultInput {
  candidate: ReviewCandidateEnvelope;
  expectedImplementationReport: ArtifactBinding;
  expectedEvidenceSetDigest: EvidenceSetDigest;
  expectedReviewSnapshotRef: ReviewSnapshotRef;
  expectedExecutionScopeKey: ExecutionScopeKey;
  expectedTreeRevision: TreeRevision;
  expectedPolicyVersion: string;
  expectedTaskKey: string;
  expectedRequestCorrelationId: string;
  expectedLogicalReviewAttempt: number;
  expectedRenderAttempt: number;
}

interface ValidatedReviewProvenance {
  review: ArtifactBinding;
  executionScopeKey: ExecutionScopeKey;
  reviewedEvidenceSetDigest: EvidenceSetDigest;
  reviewedImplementationReport: ArtifactBinding;
  reviewedTreeRevision: TreeRevision;
  reviewedSnapshotId: string;
  reviewedSnapshotContentDigest: SnapshotContentDigest;
  reviewedSnapshotAuthorizationDigest: AuthorizationDigest;
  taskKey: string;
  requestCorrelationId: string;
  logicalReviewAttempt: number;
  renderAttempt: number;
  policyVersion: string;
  schemaVersion: string;
  blockingFindingCount: number;
}

type ValidatedReviewResult =
  | ValidatedAcceptedReview
  | ValidatedChangesRequiredReview
  | ValidatedBlockedReview;

interface ValidatedAcceptedReview extends ValidatedReviewProvenance {
  verdict: "accepted";
  externalBlockCodes?: never;
}

interface ValidatedChangesRequiredReview extends ValidatedReviewProvenance {
  verdict: "changes_required";
  externalBlockCodes?: never;
}

interface ValidatedBlockedReview extends ValidatedReviewProvenance {
  verdict: "blocked";
  externalBlockCodes: NonEmptyExternalBlockCodes;
}

type RunTaskResult =
  | ReadyForCommitResult
  | CorrectionLimitBlockedResult
  | ExternalBlockedResult
  | CancelledResult
  | FailedResult;

interface ReadyForCommitResult {
  outcome: "ready_for_commit";
  executionScopeKey: ExecutionScopeKey;
  taskKey: string;
  requestCorrelationId: string;
  attempts: number;
  implementation: ValidatedCompletedImplementationReport;
  review: ValidatedAcceptedReview;
  acceptedRevision: TreeRevision;
}

interface CorrectionLimitBlockedResult {
  outcome: "blocked";
  kind: "correction_limit";
  executionScopeKey: ExecutionScopeKey;
  taskKey: string;
  requestCorrelationId: string;
  attempts: number;
  workflowBlockCode: "correction_limit_exceeded";
}

interface ExternalBlockedResult {
  outcome: "blocked";
  kind: "external";
  executionScopeKey: ExecutionScopeKey;
  taskKey: string;
  requestCorrelationId: string;
  attempts: number;
  implementation: ValidatedBlockedImplementationReport;
  review: ValidatedBlockedReview;
  externalBlockCodes: NonEmptyExternalBlockCodes;
}

interface CancelledResult {
  outcome: "cancelled";
  executionScopeKey: ExecutionScopeKey;
  taskKey: string;
  requestCorrelationId: string;
  attempts: number;
}

interface FailedResult {
  outcome: "failed";
  executionScopeKey: ExecutionScopeKey;
  taskKey: string;
  requestCorrelationId: string;
  attempts: number;
  workflowFailureCode: WorkflowFailureCode;
  failureEvidence?: ArtifactBinding;
}
```

### Key invariants

```text
# Nominal digests
Sha256Digest<Kind> encoding: ^sha256:[0-9a-f]{64}$
kinds: ArtifactDigest | SnapshotContentDigest | AuthorizationDigest |
       SourceBindingDigest | EvidenceSetDigest | ActivityInputDigest
plain string and cross-kind assignment forbidden without decoder/constructor

# ArtifactBinding
producing trusted Activity computes digest after atomic publish
digest covers published bytes
Workflow NEVER computes digest / NEVER reads artifacts
consumers re-verify bytes against binding.digest
ArtifactRef alone is NOT a digest carrier
bare ArtifactRef only for observational navigation (e.g. getArtifactRefs Query)

# AuthorizationDigest (no self-reference)
hash ReviewSnapshotAuthorizationPayloadV1 only
authorizationDigest lives on ReviewSnapshotRef envelope, not inside payload

# ReviewerEvidenceSet
trusted producer: validateImplementationReport → reviewerEvidenceSet
hash ReviewerEvidenceSetPayloadV1 only; item order is identity
duplicate ArtifactBinding forbidden; bare ArtifactRef forbidden
Workflow forwards validated set; does not compute digest or mutate items

# Implementation source
completed → PassedValidationImplementationSource (no externalBlockCodes)
blocked → ExecutorBlockedImplementationSource
       OR BlockedExternalValidationImplementationSource
failed_domain → no implementation report; correction evidence is ArtifactBinding
validatedTreeRevision == tree revision inside source branch

# Candidate envelope
status/source branches are typed together; blocked↔completed swap is type-illegal
report: ArtifactBinding only (no parallel reportRef + reportDigest)

# Review path
runReviewer atomically publishes review → review: ArtifactBinding
sourceImplementationReport copied from implementation.report
pre-model order:
  1. derive expected ExecutionScopeKey from Temporal context
  2. verify scope / authorization / implementation context
  3. input.evidenceSet == implementation.reviewerEvidenceSet
     (exact structural equality after decode: schemaVersion, ordered items,
      each ArtifactBinding ref+digest, EvidenceSetDigest)
     mismatch → orchestration_invariant_failed; model not invoked
  4. re-hash ReviewerEvidenceSetPayloadV1
  5. verify every evidence ArtifactBinding bytes
  6. remeasure authorized snapshot
  7. only then invoke model
reviewedEvidenceSetDigest := implementation.reviewerEvidenceSet.digest
  (only after successful equality; NOT from unchecked input.evidenceSet)
sourceExecutionScopeKey := input.executionScopeKey (trusted wrapper)
ValidatedReviewProvenance.review == ReviewCandidateEnvelope.review
validated review stores reviewedImplementationReport + reviewedEvidenceSetDigest
validateReviewResult checks evidence/scope/implementation equalities

# ValidateImplementationReportInput
expectedSource is discriminated; no mandatory validation binding for executor-blocked
expectedExecutionScopeKey comes from current trusted Workflow scope
  (NOT computed from candidate metadata)
candidate.executionScopeKey == expectedExecutionScopeKey
  == current trusted ExecutionScopeKey
executor-blocked: workspaceMeasurement.executionScopeKey == expectedExecutionScopeKey
ValidatedImplementationProvenance.executionScopeKey set ONLY after these checks
  and equals expectedExecutionScopeKey
byte-verify all applicable ArtifactBindings; source equality is ref+digest (+ codes)
compose trusted ReviewerEvidenceSet into ValidatedImplementationReport

# ExecutionScopeKey authority
derived by trusted start boundary or Workflow from Temporal context
NOT caller-controlled on RunTaskInput
present on measurement / candidate / validated / authorization / review /
  validate-impl expected / validate-review expected / all terminal results
candidate MUST NOT become authority for validated scope

# Execution-scoped idempotency
all local keys begin with ExecutionScopeKey
LocalIdempotencyRecord stores canonicalInputDigest; same key + different
  input digest → orchestration_invariant_failed
validate-impl key uses sourceBindingDigest: SourceBindingDigest
reviewer key includes evidence-set digest
validate-review key includes candidate.reviewedEvidenceSetDigest
runReviewer infra retry same key+input digest → same review binding
new render attempt → new review binding
infra retry same scope + same input digest → reuse
authorized rerun new correlation → new scope; no run-local reuse
SnapshotObject MAY reuse globally; ReviewSnapshotRef MUST NOT cross scopes

# ReadyForCommitResult
full task/correlation/attempt/source/digest/revision/snapshot/policy/scope equalities
reviewedImplementationReport == implementation.report
reviewedEvidenceSetDigest == implementation.reviewerEvidenceSet.digest
executionScopeKey equalities across result/impl/review/authorization/current
mismatch → exact terminal failure-code classifier (below)

# ExternalBlockedResult
blocked impl + blocked review + permitted blocked source
current attempts + current ReviewSnapshotRef provenance + scope/evidence equalities
source.externalBlockCodes
  == declaredExternalBlockCodes
  == review.externalBlockCodes
  == result.externalBlockCodes
(non-empty, closed enum, canonical sort, dedup, exact equality)

# FailedResult / CancelledResult / CorrectionLimitBlockedResult
executionScopeKey == current ExecutionScopeKey
failureEvidence?: ArtifactBinding (absent if unpublished; bare ref forbidden)

# Executor revision authority
ExecutionStageResult.blocked has no TreeRevision
ALWAYS measureWorkspaceRevision → WorkspaceRevisionMeasurement
executor externalBlockCodes are untrusted until validated blocked path completes
```

### Terminal failure-code classification (exact)

```text
A. artifact_digest_mismatch
   trusted consumer re-read digest-bound bytes;
   actual digest != expected canonical digest
   Digest-bound bytes:
     ArtifactBinding.digest
     SnapshotObjectRef.contentDigest
     AuthorizationDigest of ReviewSnapshotAuthorizationPayloadV1 only
     EvidenceSetDigest of ReviewerEvidenceSetPayloadV1 only
   Exact cases:
     authorization payload actual hash != authorizationDigest → A
     evidence item bytes != ArtifactBinding.digest → A
     evidence payload hash != EvidenceSetDigest → A

B. review_revision_mismatch
   ONLY TreeRevision predicates:
   observedSnapshotTreeRevision != expectedTreeRevision
   SnapshotObjectRef.treeRevision != implementation.validatedTreeRevision
   review.reviewedTreeRevision != implementation.validatedTreeRevision
   acceptedRevision != reviewedTreeRevision
   source treeRevision != validatedTreeRevision

C. orchestration_invariant_failed
   remaining terminal / orchestration cross-object mismatches:
   executionScopeKey equality mismatch
   (including validate-impl candidate/expected/current scope mismatch and
    executor-blocked workspaceMeasurement foreign scope)
   input.evidenceSet ≠ implementation.reviewerEvidenceSet before model
   evidence-set digest metadata ≠ expected while payload rehash matches own digest
   same local idempotency key + different canonicalInputDigest
   (ActivityInputDigest is semantic-input identity, not artifact/evidence
    byte provenance; NEVER classified as artifact_digest_mismatch)
   taskKey / requestCorrelationId / logical attempts / render attempt /
   implementation source kind/status / reviewed implementation binding metadata /
   snapshotId / policyVersion / schema compatibility /
   externalBlockCodes equality
   (AuthorizationDigest / EvidenceSetDigest byte re-verification is NOT here → always A)

Precedence (multi-failure):
  artifact_digest_mismatch
    > review_revision_mismatch
    > orchestration_invariant_failed

One failing predicate → exactly one code.
Softened alternative-choice wording is forbidden.
```

### AgentPolicyVersion mismatch semantics (exact)

| Condition | Classification | Review required? | Terminal / start result |
|-----------|----------------|------------------|-------------------------|
| Unknown AgentPolicyVersion before start | `StartRejectionCode.unknown_agent_policy_version` | no | reject start |
| Unknown OrchestrationPolicyVersion before start | `StartRejectionCode.unknown_orchestration_policy_version` | no | reject start |
| Agent policy expected by run became unavailable | `WorkflowFailureCode.agent_policy_unavailable` | no | `FailedResult` |
| Assembled impl malformed/schema-invalid | `WorkflowFailureCode.implementation_report_invalid` | no | `FailedResult` |
| Impl otherwise valid but trusted candidate observed SemVer `policyVersion` ≠ expected | `WorkflowFailureCode.agent_policy_version_mismatch` | no | `FailedResult` |
| Review candidate policyVersion ≠ expected | invalid reviewer render | retry then fail | `FailedResult` / `review_result_invalid` |
| Real normative conflict | `ExternalWorkflowBlockCode.normative_conflict` | yes | `ExternalBlockedResult` |

Raw `.agent` implementation JSON has no `policy_version` authority. Authority flow:

```text
candidate observed SemVer (CandidateAgentPolicyVersion)
  → structural decode (SemVer only; not closed supported equality)
  → compare with supported AgentPolicyVersion (expectedAgentPolicyVersion)
  → mismatch = agent_policy_version_mismatch
  → equality = ValidatedImplementationReport.policyVersion
       := expectedAgentPolicyVersion
```

Workflow ID: `lewo:v1:<repositoryKey>:<taskKey>` computed by trusted Client.

## Activity and queue ownership

| Activity | Queue |
|----------|-------|
| `RunTaskWorkflow` | `agent-orchestration` |
| `loadTaskContext` / `prepareWorkspace` / `cleanupWorkspace` | `agent-workspace` |
| `measureWorkspaceRevision` | `agent-workspace` → `WorkspaceRevisionMeasurement` |
| `prepareReviewSnapshot` | `agent-workspace` |
| `runExecutor` / `runCorrection` | `agent-executor` |
| `runValidation` / `assembleImplementationReport` | `agent-validation` |
| `validateImplementationReport` / `validateReviewResult` | `agent-report-validator` |
| `runReviewer` | `agent-reviewer` |
| `CommitTaskWorkflow` | `agent-orchestration` |
| `commitAcceptedRevision` | `agent-commit` |

Role-specific egress and mounts remain as in [plan.md](../plan.md). Production TLS/mTLS
for all Worker → Temporal connections.

## Report lifecycle

```text
# completed validation
ValidationStageResult.passed (validationResult: ArtifactBinding)
→ PassedValidationImplementationSource
→ CompletedImplementationReportCandidateEnvelope
→ validateImplementationReport(expectedSource)
→ ValidatedCompletedImplementationReport
→ prepareReviewSnapshot → ReviewSnapshotRef
→ runReviewer (verify scope/auth/evidence-set; atomic publish review ArtifactBinding)
→ ReviewCandidateEnvelope (review + sourceImplementationReport + evidence/scope)
→ validateReviewResult(expectedImplementationReport binding)
→ ValidatedAcceptedReview / … (provenance.review == candidate.review)
→ ReadyForCommitResult (full invariants)

# validation blocker
ValidationStageResult.blocked_external (validationResult binding + codes)
→ BlockedExternalValidationImplementationSource
→ BlockedImplementationReportCandidateEnvelope
→ validate → ValidatedBlockedImplementationReport
→ prepareReviewSnapshot → review → ExternalBlockedResult
  (source/impl/review/result codes exact-equal)

# executor blocker
ExecutionStageResult.blocked (blockerEvidence binding + codes)
→ measureWorkspaceRevision → WorkspaceRevisionMeasurement
→ assemble BlockedImplementationReportCandidateEnvelope (executor_blocked source)
→ validate exact executor-blocked source (ref+digest+codes)
→ prepareReviewSnapshot → review → ExternalBlockedResult / changes_required
```

## Invalid-output policy

| Source | Exhaustion |
|--------|------------|
| Assembled report malformed/schema-invalid | `FAILED` / `implementation_report_invalid` |
| Impl valid but policyVersion ≠ expected | `FAILED` / `agent_policy_version_mismatch` |
| Executor render budget 2 | `FAILED` / `execution_draft_invalid` |
| Reviewer render budget 2 | `FAILED` / `review_result_invalid` |
| Correction budget 3 | `CorrectionLimitBlockedResult` |
| Terminal provenance mismatch | `FAILED` / exact classifier code |

## Correction input

```ts
type CorrectionTrigger =
  | {
      kind: "validation_failed";
      validationResult: ArtifactBinding;
      priorDraft: ArtifactBinding;
    }
  | {
      kind: "changes_required";
      implementationReport: ArtifactBinding;
      reviewResult: ArtifactBinding;
    };
```

Each correction iteration that reaches review obtains a new `ReviewSnapshotRef` within the
same ExecutionScopeKey. Underlying `SnapshotObjectRef` MAY be reused for identical
tree/content digest.

## Delivery ownership

```text
TA004
- nominal digest / ExecutionScopeKey types
- authorization payload/envelope contracts
- executionScopeKey terminal fields
- ValidateImplementationReportInput.expectedExecutionScopeKey
- validated implementation scope invariant
- LocalIdempotencyRecord input-digest guard
- runtime/type decoders
- ArtifactBinding contracts and exact terminal failure-code classifier
- ReviewCandidateEnvelope binding contracts
- FailedResult failureEvidence binding
- stage-result decoders; discriminated source/candidate contracts

TA005
- integration/replay foundation on the TA004 SUT (Temporal test server,
  Workflow-only orchestration Worker, committed Event History fixtures,
  Worker.runReplayHistory deployment gate in check)
- executable coverage for scenarios whose production SUT already exists in
  TA004 (start/query/cancel, ordinary-start identity policies, ExecutionScopeKey
  observation, queue isolation, input-digest guard, multi-failure precedence
  classification, supported policy-version rejection/replay for 1.0.0 cancel
  histories)
- does NOT fake executable gates whose production SUT lands later; those
  acceptance scenarios remain normative and become executable when their owning
  production phase lands (see TA006/TA007/TA010 and
  agent-orchestration/test/TA005-coverage.md)

TA006
- validateImplementationReport exact scope check
- trusted ReviewerEvidenceSet construction
- evidence-set canonicalization
- ValidateReviewResult evidence/scope checks
- validateReviewResult ArtifactBinding verification
- exact candidate/expected implementation binding equality
- validateImplementationReport source/code equality
- ArtifactBinding byte verification
- executable wrong-scope implementation candidate tests (once SUT exists)
- review artifact TOCTOU/digest byte verification wiring (+ later TA010)
- validate-review path foundations shared with TA010

TA007
- authorization payload storage
- canonical authorization serialization
- ExecutionScopeKey verification against Temporal context
- authorization/evidence digest codecs
- SnapshotContentDigest / AuthorizationDigest encoding
- digest-bound snapshot and authorization verification
- workspace measurement ArtifactBinding
- canonical sourceBindingDigest serialization
- execution-scoped local idempotency store
- executable authorization canonicalization replay gates (once codecs/store exist)
- changed-evidence idempotency gates shared with TA010

TA009
- ValidationStageResult bindings and blocked_external codes

TA010
- RunReviewerInput.evidenceSet ==
  implementation.reviewerEvidenceSet before model invocation
- pre-model evidence-set verification
- reviewer key includes EvidenceSetDigest
- candidate/validated review evidence provenance
- runReviewer atomic publish + review ArtifactBinding
- source/implementation/review code equality
- current review attempt/snapshot terminal checks
- executable different-valid-evidence-set pre-model rejection gate
- full validate-review idempotency gates shared with TA006

Future authorizeRerun + run-local store (beyond ordinary start) — **TA014**
(implementation complete; awaiting human acceptance)
- authorized-rerun idempotency isolation tests (ordinary start must not substitute)
- trusted Client generates requestCorrelationId
- baseRevision = tip of configured trusted target ref via `readRefCommit` +
  configured repository/target-ref binding (no caller SHA)
- no Signal-on-closed; no auto-commit / push / next-task

TA011
- new evidence set and review authorization per correction iteration
- correction iteration counters and source transitions
- correction physical identity includes render attempt:
  `<scope>:correction:<logical-implementation-attempt>:render:<render-attempt>`
- Temporal patch `ta011-full-pipeline-v1` preserves pre-TA011 history replay

TA012 — commit exact accepted TreeRevision ✓
- explicit CommitTaskWorkflow + agent-commit Activity-only Worker
- no git push / PR / next-task (authorizeRerun = TA014)
TA013 — production TLS/mTLS, egress, lifecycle/recovery ✓ (accepted as implementation)
- TA013.1 containment substrate ✓; TA013.2 Ansible/systemd/AuthZ ✓;
  TA013.3 backup/restore, retention, observability, replay-gated deploy ✓
- Live VPS apply not performed; `RTO <= 4h` remains a target until Temporal+mTLS
  recovery drill PASSes; optional VPS profile secondary to local-first
TA014 — Auditable Authorized Rerun (implementation complete; awaiting human acceptance)
- closes FR-ORCH-010; after land, execution plane is stable; campaigns → `003`
```

## Consequences

- Executor-blocked implementations do not invent fake validation results.
- Completed/blocked candidate status is typed against source kind.
- Authorized reruns cannot collide on local idempotency records.
- Terminal Ready/ExternalBlocked results require full current provenance.
- Provenance digests travel as `ArtifactBinding`, never assumed inside `ArtifactRef`.
- Review path evidence, candidate, and validated provenance use bindings end-to-end.
- AuthorizationDigest does not hash a structure containing itself.
- ReviewerEvidenceSet is composed by agent-report-validator, not Workflow/raw JSON.
- Local idempotency cache hits require matching canonicalInputDigest.
- External blocker codes are equal across source/implementation/review/result.
- Terminal failure codes are exact with fixed multi-failure precedence.
- FailedResult failure evidence is an optional `ArtifactBinding`.
- Product feature `001` and T096+ remain unchanged.

## Risks

| Risk | Mitigation |
|------|------------|
| Fake validation provenance on executor block | Discriminated ImplementationSourceProvenance |
| Cross-rerun idempotency collision | ExecutionScopeKey + LocalIdempotencyRecord input digest |
| Stale terminal evidence | Full Ready/ExternalBlocked invariant helpers |
| Snapshot auth reuse across scopes | ReviewSnapshotRef run-local; SnapshotObject global content-addressed |
| Ambiguous policy codes | Exact single-outcome table |
| Digest assumed inside ArtifactRef | Canonical ArtifactBinding from producing Activity |
| Ambiguous terminal failure codes | Exact classifier + precedence |
| Dropped external blocker codes | Source/impl/review/result equality invariants |
| Bare evidence refs drive verdict | ReviewerEvidenceSet; pre-model item+set verify |
| Review TOCTOU after publish | producer binding + validateReviewResult byte check |

## Deferred decisions (implementation-level only)

1. Exact Temporal Server / SDK pins (TA002/TA003/TA013).
2. Exact SDK spelling for Workflow ID reuse and non-cancellable cleanup (TA004).
3. Numeric retention/size finals (ops).
4. Exact WorkspaceRef / SnapshotObject / ExecutionScopeKey encoding (TA007; principles fixed).
5. Codex transport (TA008).
6. Visibility backend / mTLS provisioning (TA013).

## References

- [research.md](../research.md)
- [plan.md](../plan.md)
- [spec.md](../spec.md)
- [data-model.md](../data-model.md)
- `.agent/policy-set.json` version `1.0.0`
- Temporal TypeScript SDK guide; Temporal self-hosted deployment guide;
  `temporalio/samples-server`
