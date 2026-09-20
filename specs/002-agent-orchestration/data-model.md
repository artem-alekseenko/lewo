# Data Model: Agent Orchestration Capability

> Historical TA001-era logical model. For current wire contracts and supported
> policy versions, use `agent-orchestration/src/contracts/` and
> [the orchestrator README](../../agent-orchestration/README.md).

**Feature**: `002-agent-orchestration`
**Date**: 2026-07-31
**Authoritative inputs**: [spec.md](spec.md), [adrs/0001-temporal-agent-orchestration.md](adrs/0001-temporal-agent-orchestration.md), `.agent/` schemas

Logical model only. Event History holds `ArtifactBinding` (ref+digest), enums/counts/
`Validated*` envelopes, `WorkspaceRef`, `WorkspaceRevisionMeasurement`, `SnapshotObjectRef`,
`ReviewSnapshotRef`, and trusted candidate envelopes. Raw JSON lives in ArtifactStore.
Workflow transitions consume only validated envelopes. Workflow NEVER computes artifact
digests and NEVER reads artifact bytes. Raw filesystem paths MUST NOT enter Workflow
history. Architecture MUST NOT assume `ArtifactRef` already embeds a digest.

TA013.1: physical ArtifactStore publication uses role-scoped producer roots; the logical
`ArtifactBinding` contract is unchanged. Capability roots are Activity/runtime authority
only. TA013.2 mounts those roots via Ansible/systemd; Workers never receive a shared parent
as filesystem authority.

## Model boundaries

| Representation | Canonical home | Must not contain |
|----------------|----------------|------------------|
| Workflow state | Temporal history + small memos | raw JSON, secrets, Task Tokens, prompts, raw FS paths |
| Artifact store | Filesystem / future object storage | trust decisions without Validated* |
| Snapshot objects | Content-addressed immutable store (global) | per-attempt authorization semantics |
| Review snapshot handles | Per-execution-scope authorization records | reuse across ExecutionScopeKey |
| Process reports | `.agent` schema instances as artifacts | feature `001` product entities |
| Product DB | Learning Words PostgreSQL | Temporal schema / agent blobs |

## Closed enums and policies

```ts
type ReviewVerdict = "accepted" | "changes_required" | "blocked";

type ValidationStatus =
  | "passed"
  | "failed_domain"
  | "blocked_external"
  | "failed_technical";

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
```

Exact policy-mismatch outcomes (no alternatives):

| Condition | Result |
|-----------|--------|
| Unknown AgentPolicyVersion before start | `StartRejectionCode.unknown_agent_policy_version` |
| Unknown OrchestrationPolicyVersion before start | `StartRejectionCode.unknown_orchestration_policy_version` |
| Agent policy expected by run became unavailable | `WorkflowFailureCode.agent_policy_unavailable` |
| Assembled impl malformed/schema-invalid | `WorkflowFailureCode.implementation_report_invalid` |
| Impl otherwise valid but policyVersion ≠ expected | `WorkflowFailureCode.agent_policy_version_mismatch` |
| Review candidate policyVersion ≠ expected | invalid reviewer render → retry → `review_result_invalid` |
| Real normative conflict | `ExternalWorkflowBlockCode.normative_conflict` → `ExternalBlockedResult` |

## Identifier model

| Identifier | Assigned by | Notes |
|------------|-------------|-------|
| `repositoryKey` / `taskKey` | Trusted registry / grammar | no `:`; length-limited; collision-tested |
| `workflowId` | Client: `lewo:v1:<repositoryKey>:<taskKey>` | re-checked at boundary; reused across authorized reruns |
| `requestCorrelationId` | Client UUIDv4 | unique per start; reuse → `correlation_id_reused` |
| `ExecutionScopeKey` | Derived hash | Per (namespace, workflowId, requestCorrelationId) |
| `temporalRunId` | Temporal | observational |
| `firstExecutionRunId` | Temporal | commit chain identity (CommitTaskWorkflow source) |
| `artifactDirectoryKey` | Same preferred derivation as ExecutionScopeKey | FS root only |
| `TreeRevision` | Trusted Git/workspace code | never from LLM / executor |
| `WorkspaceRef` | `prepareWorkspace` | opaque typed workspace identifier |
| `WorkspaceRevisionMeasurement` | `measureWorkspaceRevision` | trusted measurement envelope |
| `SnapshotObjectRef` | snapshot store | content-addressed; MAY reuse globally |
| `ReviewSnapshotRef` | `prepareReviewSnapshot` | run-local authorization handle |

### TreeRevision / WorkspaceRef / ArtifactBinding

```ts
type TreeRevision = string;
// lowercase full Git tree hash or another chosen immutable Git identifier;
// computed by trusted Git/workspace code; never from LLM or agent-executor.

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
```

Nominal digest rules:

```text
exact runtime encoding for every Sha256Digest<Kind>:
  ^sha256:[0-9a-f]{64}$

runtime decoder/constructor of each Kind MUST reject:
  uppercase hex
  short / long hex
  non-hex characters
  missing "sha256:" prefix
  any plain string that fails the regex

plain string MUST NOT assign to any digest type without a successful decoder/constructor
cross-kind assignment is type-invalid:
  ArtifactDigest ≠ AuthorizationDigest
  AuthorizationDigest ≠ EvidenceSetDigest
  (and likewise for all distinct Kind values)

compile-time tests MUST prove plain-string and cross-kind assignment failures
runtime decoder tests MUST prove uppercase / short / non-hex rejection
```

```ts
interface ArtifactBinding {
  ref: ArtifactRef;
  digest: ArtifactDigest;
}
```

`ArtifactBinding` invariants:

```text
digest is computed by the producing trusted Activity AFTER atomic artifact publish
digest covers the actually published bytes
Workflow NEVER computes digest and NEVER reads artifact bytes
trusted consumers re-verify actual bytes against binding.digest
ArtifactRef alone is NOT a digest carrier; provenance always uses ArtifactBinding
Bare ArtifactRef is allowed only for observational/non-authoritative navigation
(e.g. operator-facing getArtifactRefs Query results), never for transition,
review, or terminal-result authority.
```

### ExecutionScopeKey

```ts
type ExecutionScopeKey =
  string & {
    readonly __brand: "ExecutionScopeKey";
  };
```

Authoritative computation (also used as `artifactDirectoryKey`):

```text
ExecutionScopeKey =
  artifactDirectoryKey =
  base32(
    sha256(
      namespace + "\0" +
      workflowId + "\0" +
      requestCorrelationId
    )
  )
```

Authority:

```text
ExecutionScopeKey is NOT a caller-controlled field of RunTaskInput.
Trusted start boundary OR Workflow derives it from trusted Temporal context
  (namespace + workflowId + requestCorrelationId).
Exact SDK spelling of context access is deferred to TA004; authority is fixed here.
Workflow ID alone is insufficient because authorized reruns reuse it.
```

`executionScopeKey` MUST appear at least on:

```text
WorkspaceRevisionMeasurement
ImplementationReportCandidateBase
ValidatedImplementationProvenance
ReviewSnapshotAuthorizationPayloadV1 (createdForExecutionScopeKey)
RunReviewerInput
ReviewCandidateEnvelope (sourceExecutionScopeKey)
ValidateImplementationReportInput (expectedExecutionScopeKey)
ValidateReviewResultInput (expectedExecutionScopeKey)
ValidatedReviewProvenance
ReadyForCommitResult
ExternalBlockedResult
CorrectionLimitBlockedResult
CancelledResult
FailedResult
```

All terminal paths MUST check:

```text
result.executionScopeKey
  == implementation.executionScopeKey       # where implementation present
  == review.executionScopeKey               # where review present
  == current Workflow ExecutionScopeKey

cross-scope mismatch → orchestration_invariant_failed
```

All local idempotency keys begin with `<execution-scope-key>`:

```text
<scope>:workspace:0
<scope>:measure-revision:<logical-implementation-attempt>
<scope>:executor:<logical-implementation-attempt>:render:<render-attempt>
<scope>:validation:<logical-implementation-attempt>
<scope>:assemble:<logical-implementation-attempt>
<scope>:validate-impl:<report-digest>:<source-binding-digest>:<logical-implementation-attempt>
<scope>:snapshot:<logical-review-attempt>:<implementation-report-digest>:<tree-revision>
<scope>:review:<logical-review-attempt>:<implementation-report-digest>:<evidence-set-digest>:<tree-revision>:<authorization-digest>:render:<render-attempt>
<scope>:validate-review:<candidate.review.digest>:<candidate.sourceImplementationReport.digest>:<candidate.reviewedEvidenceSetDigest>:<snapshot-id>:<authorization-digest>:<render-attempt>
<scope>:correction:<logical-implementation-attempt>:render:<render-attempt>
<scope>:cleanup
```

TA011 note: correction identity includes `renderAttempt` so executor structured-output
regeneration (`renderAttempt` 0 then 1) cannot collide under the same logical
implementation attempt. Infrastructure retries of the exact render identity reuse
the claim/cache; a new render attempt is a new physical identity.


### LocalIdempotencyRecord (fail-closed input binding)

```ts
interface LocalIdempotencyRecord<Output> {
  keyVersion: "1";
  activityName: string;
  executionScopeKey: ExecutionScopeKey;

  canonicalInputDigest: ActivityInputDigest;

  output: Output;
}
```

Rules for every side-effect Activity (minimum: `prepareWorkspace`,
`measureWorkspaceRevision`, `runExecutor`, `runCorrection`, `runValidation`,
`assembleImplementationReport`, `prepareReviewSnapshot`, `runReviewer`,
`cleanupWorkspace`):

```text
1. form versioned canonical representation of semantic input
2. compute ActivityInputDigest inside the Activity (never by Workflow)
3. on cache hit, compare stored vs current canonicalInputDigest
4. return cached output ONLY on exact equality
5. same key + different canonicalInputDigest → orchestration_invariant_failed
   (fail closed; do NOT return the cached output)
   ActivityInputDigest is a semantic-input identity digest, not
   ArtifactBinding/snapshot/evidence byte provenance; this mismatch is
   NEVER classified as artifact_digest_mismatch

infra retry with same key AND same canonicalInputDigest → return prior output
authorized rerun new requestCorrelationId → new ExecutionScopeKey → no reuse
SnapshotObjectRef MAY still reuse globally by content address
ReviewSnapshotRef and other run-local results MUST NOT reuse across execution scopes

Validator Activities MAY be recomputable, but their idempotency semantics MUST
also be unambiguous (same key/input-digest rules when a local record is used).
```

`source-binding-digest` for validate-impl:

```text
sourceBindingDigest: SourceBindingDigest =
  sha256(versioned deterministic canonical serialization of
         ImplementationSourceProvenance)
  encoded as Sha256Digest<"implementation-source">

preferred key shape:
  <scope>:validate-impl:
    <report-digest>:
    <source-binding-digest>:
    <logical-implementation-attempt>

source artifact digest components (informative; prefer sourceBindingDigest):
  validation source → validationResult.digest
  executor_blocked source
    → blockerEvidence.digest + workspaceMeasurement.measurement.digest

Canonical serialization MUST be versioned and deterministic.
```

validate-review key digests come from `ReviewCandidateEnvelope` producer bindings:

```text
Workflow constructs:
  <scope>:validate-review:
    <candidate.review.digest>:
    <candidate.sourceImplementationReport.digest>:
    <candidate.reviewedEvidenceSetDigest>:
    <snapshot-id>:
    <authorization-digest>:
    <render-attempt>

WITHOUT reading review or implementation artifacts.

runReviewer idempotency key:
  <scope>:review:
    <logical-review-attempt>:
    <implementation-report-digest>:
    <evidence-set-digest>:
    <tree-revision>:
    <authorization-digest>:
    render:<render-attempt>

Changing the evidence set MUST change reviewer idempotency identity.

runReviewer infra retry of the same reviewer idempotency key
  AND same LocalIdempotencyRecord.canonicalInputDigest
  → same ReviewCandidateEnvelope.review binding
new render attempt
  → new review artifact binding
```

## Entities

### OrchestrationRun

| Field | Notes |
|-------|-------|
| workflowId / repositoryKey / taskKey | Canonical |
| requestCorrelationId / ExecutionScopeKey | Scope isolation for reruns |
| temporalRunId / firstExecutionRunId | Separated IDs |
| baseRevision | Start revision |
| policyVersion / orchestrationPolicyVersion | Distinct authorities |
| currentStage | Includes `REVIEW_SNAPSHOT_PREPARING` |
| outcome | Discriminator for terminal `RunTaskResult` |
| logical implementation & review attempts | Distinct counters |
| artifactDirectoryKey / ExecutionScopeKey | Same preferred derivation |
| startedAt / closedAt | |

### Implementation source provenance

Executor-blocked path MUST NOT require a non-existent validation result binding.
`ValidationImplementationSource` is a fully discriminated union.

```ts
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
```

Executor-blocked source mandatory equalities (against stage / measurement results):

```text
source.blockerEvidence
  == ArtifactBinding from ExecutionStageResult.blocked.blockerEvidence

source.externalBlockCodes
  == canonical codes from ExecutionStageResult.blocked.externalBlockCodes

source.workspaceMeasurement
  == trusted result of measureWorkspaceRevision
```

Validation blocked source mandatory equality:

```text
source.externalBlockCodes
  == ValidationStageResult.blocked_external.externalBlockCodes

source.validationResult
  == ValidationStageResult.blocked_external.validationResult
```

Status mappings:

```text
completed implementation
→ source.kind == validation
→ source.validationKind == passed
→ source MUST NOT carry externalBlockCodes

blocked implementation
→ source.kind == executor_blocked
  OR
→ source.kind == validation AND source.validationKind == blocked_external

failed_domain does not create an implementation report;
correction evidence uses ArtifactBinding (digest-bound validation result)
```

`measureWorkspaceRevision` returns `WorkspaceRevisionMeasurement`, not a plain `TreeRevision`.

### RunTaskResult (discriminated union)

```ts
type RunTaskResult =
  | ReadyForCommitResult
  | CorrectionLimitBlockedResult
  | ExternalBlockedResult
  | CancelledResult
  | FailedResult;

type BlockedResult =
  | CorrectionLimitBlockedResult
  | ExternalBlockedResult;
```

#### ReadyForCommitResult — full invariants

Required fields: `outcome: "ready_for_commit"`, `executionScopeKey`, taskKey,
requestCorrelationId, attempts,
`implementation: ValidatedCompletedImplementationReport`,
`review: ValidatedAcceptedReview`,
`acceptedRevision: TreeRevision`.

Mandatory equalities:

```text
result.executionScopeKey
  == implementation.executionScopeKey
  == review.executionScopeKey
  == current Workflow ExecutionScopeKey
  == review snapshot authorization.createdForExecutionScopeKey

result.taskKey
  == implementation.taskKey
  == review.taskKey

result.requestCorrelationId
  == implementation.requestCorrelationId
  == review.requestCorrelationId

implementation.status == completed
review.verdict == accepted

implementation.logicalImplementationAttempt == current logicalImplementationAttempt

implementation.source.kind == validation
implementation.source.validationKind == passed
implementation.source == current trusted validation source

review.logicalReviewAttempt == current logicalReviewAttempt
review.renderAttempt == successful current renderAttempt

review.reviewedImplementationReport == implementation.report
review.reviewedEvidenceSetDigest == implementation.reviewerEvidenceSet.digest

review.reviewedTreeRevision
  == implementation.validatedTreeRevision
  == acceptedRevision

review.reviewedSnapshotId == current ReviewSnapshotRef.authorization.snapshotId
review.reviewedSnapshotContentDigest == current ReviewSnapshotRef.authorization.objectRef.contentDigest
review.reviewedSnapshotAuthorizationDigest == current ReviewSnapshotRef.authorizationDigest

implementation.policyVersion
  == review.policyVersion
  == current AgentPolicyVersion

implementation.schemaVersion compatible with review.schemaVersion

implementation.source has no externalBlockCodes
review has no externalBlockCodes
```

Mismatch classification MUST follow the exact terminal failure-code table and precedence
(see below). One failing predicate → exactly one code.

#### CorrectionLimitBlockedResult

```ts
interface CorrectionLimitBlockedResult {
  outcome: "blocked";
  kind: "correction_limit";
  executionScopeKey: ExecutionScopeKey;
  taskKey: string;
  requestCorrelationId: string;
  attempts: number;
  workflowBlockCode: "correction_limit_exceeded";
}
```

No implementation/review external-blocker evidence.
`executionScopeKey` MUST equal current Workflow ExecutionScopeKey.

#### ExternalBlockedResult — full invariants

```ts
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
```

Mandatory:

```text
result.executionScopeKey
  == implementation.executionScopeKey
  == review.executionScopeKey
  == current Workflow ExecutionScopeKey
  == review snapshot authorization.createdForExecutionScopeKey

task/correlation equality across result + implementation + review

implementation.status == blocked
review.verdict == blocked

implementation.logicalImplementationAttempt == current
review.logicalReviewAttempt == current

review.reviewedImplementationReport == implementation.report
review.reviewedEvidenceSetDigest == implementation.reviewerEvidenceSet.digest
review snapshot provenance == current ReviewSnapshotRef

implementation.source.externalBlockCodes
  == implementation.declaredExternalBlockCodes
  == review.externalBlockCodes
  == result.externalBlockCodes

All externalBlockCodes arrays:
  non-empty
  closed enum only
  canonical sort
  deduplicated
  exact equality

implementation source is a permitted blocked source:
  executor_blocked OR validation/blocked_external
```

Mismatch classification MUST follow the exact terminal failure-code table and precedence.

#### Terminal failure-code classification (exact)

```text
A. artifact_digest_mismatch

Used when a trusted consumer re-read digest-bound bytes and
actual digest != expected canonical digest.

Digest-bound bytes are exactly:
- ArtifactBinding.digest (published artifact bytes)
- SnapshotObjectRef.contentDigest (immutable snapshot object bytes)
- AuthorizationDigest of ReviewSnapshotAuthorizationPayloadV1 only
  (prepareReviewSnapshot hashes the payload; consumers re-hash the same
   versioned deterministic canonical serialization of the payload;
   authorizationDigest itself is NOT part of the digestable payload)
- EvidenceSetDigest of ReviewerEvidenceSetPayloadV1 only
  (digest field is NOT part of the digestable payload)

ActivityInputDigest is a semantic-input identity digest for local idempotency,
not ArtifactBinding/snapshot/evidence byte provenance. It is NOT listed among
artifact_digest_mismatch digest-bound bytes.

Exact new-case classification:
- authorization payload actual hash != authorizationDigest
    → artifact_digest_mismatch
- evidence item bytes != ArtifactBinding.digest
    → artifact_digest_mismatch
- evidence payload hash != EvidenceSetDigest
    → artifact_digest_mismatch

Examples:
- implementation report bytes mismatch
- validation result bytes mismatch
- blocker evidence bytes mismatch
- review artifact bytes mismatch
- reviewer evidence item bytes mismatch
- evidence-set payload rehash mismatch
- workspace measurement artifact bytes mismatch
- snapshot object content bytes mismatch
- authorization payload serialization digest mismatch
- terminal failureEvidence bytes mismatch

B. review_revision_mismatch

Used ONLY for TreeRevision predicates:
- observedSnapshotTreeRevision != expectedTreeRevision
- SnapshotObjectRef.treeRevision != implementation.validatedTreeRevision
- review.reviewedTreeRevision != implementation.validatedTreeRevision
- acceptedRevision != reviewedTreeRevision
- source treeRevision != validatedTreeRevision

C. orchestration_invariant_failed

Used for remaining terminal / orchestration cross-object mismatches:
- executionScopeKey equality mismatch
  (result / implementation / review / authorization / current Workflow)
- evidence set digest *metadata* ≠ expected digest,
  while actual payload rehash still matches the candidate's own digest
- same local idempotency key + different canonicalInputDigest
- taskKey
- requestCorrelationId
- logical implementation/review attempt
- render attempt
- implementation source kind/status
- reviewed implementation binding metadata equality
  (ref+digest equality across objects, when bytes are not re-read)
- snapshotId
- policyVersion
- schema compatibility
- externalBlockCodes equality

AuthorizationDigest / EvidenceSetDigest *byte re-verification* is NOT here:
payload rehash mismatches are always artifact_digest_mismatch.
```

Precedence when multiple predicates fail simultaneously:

```text
artifact_digest_mismatch
  > review_revision_mismatch
  > orchestration_invariant_failed
```

Rule: one failing predicate → exactly one code. Softened alternative-choice wording is forbidden.

#### CancelledResult / FailedResult

```ts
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
```

`CancelledResult.executionScopeKey` and `FailedResult.executionScopeKey` MUST equal
current Workflow ExecutionScopeKey.

If failure evidence is not published, `failureEvidence` is absent. Bare
`failureEvidenceRef` is forbidden. Decoder rejects failure evidence without a digest
binding.

### CommitTaskResult (TA012)

Discriminated result of explicit `CommitTaskWorkflow`. Distinct from `RunTaskResult` /
`WorkflowFailureCode` — do not overload those.

```ts
type CommitFailureCode =
  | "commit_source_not_ready"
  | "commit_authorization_invalid"
  | "commit_ref_conflict"
  | "commit_tree_unavailable"
  | "commit_failed_technical"
  | "orchestration_invariant_failed"
  | "artifact_digest_mismatch"
  | "review_revision_mismatch";

type CommitTaskResult = CommittedResult | CommitFailedResult;

interface CommittedResult {
  outcome: "committed";
  sourceWorkflowId: string;
  sourceFirstExecutionRunId: string;
  executionScopeKey: ExecutionScopeKey;
  taskKey: string;
  requestCorrelationId: string;
  acceptedRevision: TreeRevision;
  baseRevision: string;
  commitRevision: string;
  targetRef: string;
  implementationReport: ArtifactBinding;
  review: ArtifactBinding;
  reviewedSnapshotId: string;
  reviewedSnapshotAuthorizationDigest: AuthorizationDigest;
  disposition: "created" | "recovered";
}

interface CommitFailedResult {
  outcome: "failed";
  commitFailureCode: CommitFailureCode;
  sourceWorkflowId: string;
  sourceFirstExecutionRunId: string;
  executionScopeKey?: ExecutionScopeKey;
  taskKey?: string;
  requestCorrelationId?: string;
}
```

Stale target HEAD after acceptance → `commit_ref_conflict` (no ref mutation).

### WorkspaceCleanupTombstone

```ts
// v1 — cleanup-compatible; MUST NOT authorize TA012 commit
interface WorkspaceCleanupTombstoneV1 {
  schemaVersion: "workspace-cleanup/1";
  workspaceRef: WorkspaceRef;
  executionScopeKey: ExecutionScopeKey;
  cleaned: true;
}

// v2 — required for commit authorization (baseRevision + repositoryKey)
interface WorkspaceCleanupTombstoneV2 {
  schemaVersion: "workspace-cleanup/2";
  workspaceRef: WorkspaceRef;
  executionScopeKey: ExecutionScopeKey;
  repositoryKey: string;
  baseRevision: string;
  cleaned: true;
}

type WorkspaceCleanupTombstone =
  | WorkspaceCleanupTombstoneV1
  | WorkspaceCleanupTombstoneV2;
```

### StageAttempt / ActivityExecutionRef

logicalAttempt ≠ retryAttempt ≠ renderAttempt; no durable `taskToken`.

| Attempt | Incremented when | Checked by |
|---------|------------------|------------|
| `logicalImplementationAttempt` | each implementation assembly iteration | source / validate-impl / terminals |
| `logicalReviewAttempt` | each logical review iteration | snapshot / validate-review / terminals |
| `renderAttempt` | reviewer structured-output regeneration | validate-review / terminals |

### Stage unions

```ts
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
```

`ExecutionStageResult` MUST NOT carry `TreeRevision`. After any blocked executor result,
Workflow ALWAYS calls `measureWorkspaceRevision` → `WorkspaceRevisionMeasurement`.
Decoder rejects executor results containing a revision field.

Executor `externalBlockCodes` are untrusted structured output:

```text
decoder verifies closed enum, non-empty, canonical sort + dedup;
codes do NOT become terminal truth without blocked implementation validation
and independent ValidatedBlockedReview.
```

Workflow obtains digests from Activity result bindings (no artifact reads):

```text
ExecutionStageResult.draft_ready → executionDraft.digest, workspaceChange.digest
ExecutionStageResult.blocked → blockerEvidence.digest (+ codes)
ValidationStageResult.* → validationResult.digest
WorkspaceRevisionMeasurement → measurement.digest
```

`ValidationStageResult.blocked_external.measuredTreeRevision` is allowed only under:

```text
agent-validation has no model credentials;
worktree is mounted read-only;
revision measured by trusted wrapper code after validation commands;
repository commands cannot supply the returned revision value.
```

`failed_domain` does not create an implementation report; its correction evidence MUST
carry `validationResult: ArtifactBinding`.

### ImplementationReportCandidateEnvelope (discriminated)

```ts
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
   * Observed SemVer from trusted assembly — not raw report authority.
   * Decode accepts SemVer-compatible strings; closed AgentPolicyVersion
   * equality is enforced by validateImplementationReport (FR-ORCH-075).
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
```

Do NOT store parallel `reportRef` + `reportDigest`; use `report: ArtifactBinding` only.

Created by trusted `assembleImplementationReport` code. Raw `.agent` JSON cannot choose
envelope metadata. Blocked↔completed status swap contradicts both runtime checks and the
typed source branch.

Policy-version authority (exact):

```text
.agent implementation JSON
  → owns schema / status / task data
  → NO policyVersion authority (committed schema has no policy_version)

candidate observed SemVer (CandidateAgentPolicyVersion)
  → structural decode (non-empty SemVer; NOT closed supported equality)
  → compare with supported AgentPolicyVersion (expectedAgentPolicyVersion)
  → mismatch = agent_policy_version_mismatch
  → equality = ValidatedImplementationReport.policyVersion
       := expectedAgentPolicyVersion
```

### ValidateImplementationReportInput

```ts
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
```

`expectedExecutionScopeKey` MUST come from the current trusted Workflow scope.
It MUST NOT be computed from candidate metadata. The candidate MUST NOT become
authority for validated scope.

Validator MUST verify scope before accepting a validated provenance:

```text
candidate.executionScopeKey
  == expectedExecutionScopeKey
  == current trusted ExecutionScopeKey

any mismatch → orchestration_invariant_failed

ValidatedImplementationProvenance.executionScopeKey
  is set ONLY after this check
  and MUST equal expectedExecutionScopeKey
```

For executor-blocked source additionally:

```text
candidate.source.workspaceMeasurement.executionScopeKey
  == expectedExecutionScopeKey

mismatch → orchestration_invariant_failed
```

Validator MUST verify actual bytes against every applicable `ArtifactBinding`:

```text
candidate.report
source.validationResult
source.blockerEvidence
source.workspaceMeasurement.measurement
```

Source equality compares both `ref` and `digest` (full `ArtifactBinding` equality), plus
`externalBlockCodes` where present.

For validation source:

```text
candidate source validationResult/kind/treeRevision[/codes]
  == expected validation source
```

For executor-blocked source:

```text
candidate blockerEvidence + externalBlockCodes == expected
candidate workspaceMeasurement (binding + workspace/tree/task/correlation/attempt/scope)
  == expected measurement
```

Also:

```text
actual digest(candidate.report.ref bytes) == candidate.report.digest
candidate task/correlation/attempt == expected
raw report task_id / status compatible with expected context
  (policyVersion is NOT read from raw implementation JSON)
candidate.policyVersion == expectedAgentPolicyVersion
raw report status matches source branch:
  validation passed → completed
  validation blocked_external → blocked
  executor blocked → blocked
completed source MUST NOT carry externalBlockCodes
```

Workflow does not pass raw JSON and does not compute digests.

### SnapshotObjectRef vs ReviewSnapshotRef

```ts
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
}
```

Authorization digest formula (no self-reference):

```text
authorizationDigest =
  sha256(
    versioned deterministic canonical serialization
    of ReviewSnapshotAuthorizationPayloadV1 only
  )
  encoded as Sha256Digest<"review-snapshot-authorization">

authorizationDigest MUST NOT enter the digestable payload.
Do NOT hash a structure that contains its own digest.
```

Canonical serialization of `ReviewSnapshotAuthorizationPayloadV1` MUST fix:

```text
field set
field order / canonical object-key order
UTF-8
number encoding
absence of optional fields
schemaVersion
```

Do not say “serialize this record” without naming the exact payload type above.

```ts
interface PrepareReviewSnapshotInput {
  workspaceRef: WorkspaceRef;
  treeRevision: TreeRevision;

  implementationReport: ArtifactBinding;

  executionScopeKey: ExecutionScopeKey;
  taskKey: string;
  requestCorrelationId: string;
  logicalReviewAttempt: number;
}
```

`prepareReviewSnapshot` MUST:

```text
1. verify current trusted execution scope
2. create or reuse immutable SnapshotObjectRef when TreeRevision/contentDigest match
3. form ReviewSnapshotAuthorizationPayloadV1
4. compute authorizationDigest from the payload only
5. atomically persist the authorization record
6. return ReviewSnapshotRef { authorization, authorizationDigest }
```

Reuse:

```text
SnapshotObjectRef MAY reuse for identical TreeRevision/contentDigest (including across scopes)
ReviewSnapshotRef MUST be new for each logical review attempt within a scope
ReviewSnapshotRef MUST NOT reuse across ExecutionScopeKey values
new ReviewSnapshotRef for every logical review iteration;
underlying SnapshotObject MAY reuse when TreeRevision and digest are identical
```

Idempotency key (execution-scoped):

```text
<execution-scope-key>:snapshot:
  <logical-review-attempt>:
  <implementation-report-digest>:
  <tree-revision>
```

Infrastructure retry with same key and same `LocalIdempotencyRecord.canonicalInputDigest`
returns the same payload and digest.

### ReviewerEvidenceSet

```ts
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
```

Evidence set digest formula:

```text
EvidenceSetDigest =
  sha256(
    versioned deterministic canonical serialization
    of ReviewerEvidenceSetPayloadV1 only
  )
  encoded as Sha256Digest<"reviewer-evidence-set">

digest MUST NOT enter the digestable payload.
```

Rules:

```text
item order is part of identity; permuting items changes EvidenceSetDigest
exact duplicate ArtifactBinding values are forbidden
each binding is byte-verified before model invocation
bare ArtifactRef is forbidden
```

Trusted producer (preferred model):

```text
validateImplementationReport
  → ValidatedImplementationReport {
      ...
      reviewerEvidenceSet: ReviewerEvidenceSet
    }

agent-report-validator composes the evidence set from the validated
implementation candidate and applicable trusted source artifacts.
Workflow only forwards the already-validated reviewerEvidenceSet;
Workflow MUST NOT compute its digest and MUST NOT mutate items.
```

Minimum evidence composition policy by source branch:

```text
validation/passed:
  implementation report
  validation result
  applicable digest-bound command/evidence artifacts

validation/blocked_external:
  implementation report
  validation result
  blocker evidence declared by validated report

executor_blocked:
  implementation report
  blocker evidence
  workspace revision measurement
```

If composition policy evolves, it receives a separate version inside
`ReviewerEvidenceSetPayloadV1` (schemaVersion or nested policy version).

### RunReviewerInput / ReviewCandidateEnvelope / ValidateReviewResultInput

```ts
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
```

`runReviewer` is the producing Activity for the review artifact:

```text
1. atomically publish review artifact
2. compute digest of actually published bytes
3. return review: ArtifactBinding
4. copy sourceImplementationReport from implementation.report
5. AFTER successful evidence-set equality (below), set:
     reviewedEvidenceSetDigest := implementation.reviewerEvidenceSet.digest
   (NOT from an unchecked independent input.evidenceSet)
6. set sourceExecutionScopeKey := RunReviewerInput.executionScopeKey
7. model MUST NOT choose binding/envelope metadata, evidence digest, or scope
```

Trusted reviewer wrapper BEFORE model invocation MUST, in this order:

```text
1. derive expected ExecutionScopeKey from trusted Temporal Activity context
2. verify scope / authorization / implementation context:
     compare expected scope with:
       input.executionScopeKey
       authorization.createdForExecutionScopeKey
       implementation.executionScopeKey
     mismatch → orchestration_invariant_failed; do NOT invoke model

     rehash ReviewSnapshotAuthorizationPayloadV1
     compare with authorizationDigest
     mismatch → artifact_digest_mismatch; do NOT invoke model

     verify:
       authorization.sourceImplementationReport == implementation.report
       task/correlation/logicalReviewAttempt == input/current context

3. verify exact structural equality after runtime decoding:
     input.evidenceSet == implementation.reviewerEvidenceSet
   Equality MUST cover:
     schemaVersion
     ordered items
     each ArtifactBinding ref + digest
     EvidenceSetDigest
   mismatch → orchestration_invariant_failed; do NOT invoke model
   (different but internally valid evidenceSet is still rejected)

4. re-hash ReviewerEvidenceSetPayloadV1
   compare with the trusted set's digest
   mismatch → artifact_digest_mismatch; do NOT invoke model

5. for each trusted evidence item ArtifactBinding:
     open binding.ref
     compute actual digest
     compare with binding.digest
     mismatch → artifact_digest_mismatch; do NOT invoke model

6. remeasure authorized snapshot; ensure non-writable

7. only then invoke model

reject exact duplicate ArtifactBinding items
reject bare ArtifactRef evidence
```

`validateReviewResult` MUST verify:

```text
actual digest(candidate.review.ref bytes) == candidate.review.digest

candidate.reviewedEvidenceSetDigest
  == expectedEvidenceSetDigest
  == implementation.reviewerEvidenceSet.digest

candidate.sourceExecutionScopeKey
  == expectedExecutionScopeKey
  == implementation.executionScopeKey
  == reviewSnapshot authorization.createdForExecutionScopeKey

candidate.sourceImplementationReport
  == expectedImplementationReport
  == implementation.report
  (exact ArtifactBinding equality: ref + digest)

candidate.reviewSnapshotRef == expectedReviewSnapshotRef
  (identity fields; TreeRevision classified separately)

candidate.snapshotContentDigest
  == expectedReviewSnapshotRef.authorization.objectRef.contentDigest
  (metadata inequality → orchestration_invariant_failed;
   TA007 owns authorization/content byte re-hash → artifact_digest_mismatch)

candidate.snapshotAuthorizationDigest
  == expectedReviewSnapshotRef.authorizationDigest
  (metadata inequality → orchestration_invariant_failed;
   TA007 owns authorization payload re-hash → artifact_digest_mismatch)

candidate.reviewSnapshotRef.authorization.sourceImplementationReport
  == expectedImplementationReport

candidate.reviewSnapshotRef.authorization.createdForExecutionScopeKey
  == expectedExecutionScopeKey

candidate.reviewSnapshotRef.authorization.createdForTaskKey
  == expectedTaskKey

candidate.reviewSnapshotRef.authorization.createdForRequestCorrelationId
  == expectedRequestCorrelationId

candidate.reviewSnapshotRef.authorization.createdForLogicalReviewAttempt
  == expectedLogicalReviewAttempt

TreeRevision predicates only → review_revision_mismatch
All other snapshot/context metadata mismatches → orchestration_invariant_failed

After successful equality, populate reviewedSnapshotId /
reviewedSnapshotContentDigest / reviewedSnapshotAuthorizationDigest from
expectedReviewSnapshotRef (not unchecked candidate fields).

implementation.status == blocked AND review.verdict == accepted
  → review_result_invalid (FR-ORCH-058)
changes_required MAY remain allowed when otherwise valid.

candidate task/correlation/logicalReviewAttempt/renderAttempt == expected context
```

Binding equality means exact equality of `ref` + `digest`.

### ValidatedImplementationReport

```ts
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
  /** Copied from trusted candidate envelope after expected equality. */
  policyVersion: AgentPolicyVersion;
  schemaVersion: string;
  declaredExternalBlockCodes?: never;
  // source: PassedValidationImplementationSource
}

interface ValidatedBlockedImplementationReport
  extends ValidatedImplementationProvenance {
  status: "blocked";
  /** Copied from trusted candidate envelope after expected equality. */
  policyVersion: AgentPolicyVersion;
  schemaVersion: string;
  declaredExternalBlockCodes: NonEmptyExternalBlockCodes;
  // source: ExecutorBlockedImplementationSource
  //      | BlockedExternalValidationImplementationSource
}
```

Do NOT store parallel `reportRef` + `digest`; use `report: ArtifactBinding` only.

Invariant:

```text
validatedTreeRevision == tree revision inside the source branch
  (PassedValidationImplementationSource.treeRevision
   OR BlockedExternalValidationImplementationSource.treeRevision
   OR ExecutorBlockedImplementationSource.workspaceMeasurement.treeRevision)

For blocked implementations:
  source.externalBlockCodes
    == declaredExternalBlockCodes
```

### ValidatedReviewResult

```ts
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
```

Do NOT store parallel `reviewRef` + `digest`; use `review: ArtifactBinding` only.

Provenance binding identity:

```text
ValidatedReviewProvenance.review == ReviewCandidateEnvelope.review
```

Validator MUST copy the candidate binding; it MUST NOT mint a new independent binding
or replace ref/digest.

Mandatory validated-review equalities:

```text
reviewedImplementationReport == implementation.report
reviewedEvidenceSetDigest == implementation.reviewerEvidenceSet.digest
executionScopeKey == current ExecutionScopeKey
  == candidate.sourceExecutionScopeKey
  == implementation.executionScopeKey
```

Do NOT store `reviewedImplementationDigest` alone; validated terminal provenance MUST
retain the exact `ArtifactBinding` (ref + digest).

External blocker code chain (any terminal external blocked result):

```text
# validation path
ValidationStageResult.blocked_external.externalBlockCodes
  == BlockedExternalValidationImplementationSource.externalBlockCodes
  == implementation.source.externalBlockCodes
  == implementation.declaredExternalBlockCodes
  == review.externalBlockCodes
  == ExternalBlockedResult.externalBlockCodes

# executor path
ExecutionStageResult.blocked.externalBlockCodes
  == ExecutorBlockedImplementationSource.externalBlockCodes
  == implementation.source.externalBlockCodes
  == implementation.declaredExternalBlockCodes
  == review.externalBlockCodes
  == ExternalBlockedResult.externalBlockCodes
```

Completed implementation and accepted/changes-required review MUST NOT contain codes.
If reviewer returns `changes_required`, terminal code equality is not yet applied, but
source codes MUST be preserved for correction evidence.

### Lifecycle paths

Executor-blocked:

```text
ExecutionStageResult.blocked (blockerEvidence binding + externalBlockCodes)
→ measureWorkspaceRevision
→ WorkspaceRevisionMeasurement (measurement binding)
→ assemble BlockedImplementationReportCandidateEnvelope
→ validate exact executor-blocked source (ref+digest+codes)
→ prepare logical ReviewSnapshotRef
→ reviewer …
```

Completed validation:

```text
ValidationStageResult.passed (validationResult binding)
→ PassedValidationImplementationSource
→ CompletedImplementationReportCandidateEnvelope
→ validate → ValidatedCompletedImplementationReport
→ prepare logical ReviewSnapshotRef
→ reviewer …
```

Validation blocker:

```text
ValidationStageResult.blocked_external (validationResult binding + codes)
→ BlockedExternalValidationImplementationSource
→ BlockedImplementationReportCandidateEnvelope
→ validate → ValidatedBlockedImplementationReport
→ prepare logical ReviewSnapshotRef
→ reviewer …
```

`failed_domain` → correction path with digest-bound validation evidence; no implementation
report.

### CorrectionTrigger / CommitAuthorization / AuditEvent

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

Explicit `CommitTaskWorkflow` (TA012) receives exact `acceptedRevision` from the source
`ReadyForCommitResult`. Audit includes ExecutionScopeKey, source provenance (bindings +
codes), attempt identities, snapshot object/handle digests, authorizeRerun, and start
rejections.

## Relationships

```text
OrchestrationRun
  ├── ExecutionScopeKey / artifactDirectoryKey
  ├── WorkspaceRef / WorkspaceRevisionMeasurement (+ executionScopeKey)
  ├── WorkspaceCleanupTombstone (v2 authorizes commit; v1 cleanup-only)
  ├── ImplementationSourceProvenance
  ├── ImplementationReportCandidateEnvelope (completed | blocked)
  ├── ValidatedImplementationReport (+ source + reviewerEvidenceSet)
  ├── SnapshotObjectRef / ReviewSnapshotAuthorizationPayloadV1 / ReviewSnapshotRef
  ├── ReviewerEvidenceSet
  ├── ReviewCandidateEnvelope (+ evidence digest + sourceExecutionScopeKey)
  ├── ValidatedReviewResult (+ scope/evidence/implementation provenance)
  ├── LocalIdempotencyRecord (canonicalInputDigest)
  ├── RunTaskResult (+ executionScopeKey)
  ├── CommitTaskResult (CommittedResult | CommitFailedResult; TA012)
  └── AuditEvent
```

## Artifact filesystem layout

```text
/var/lib/lewo-agent/runs/<execution-scope-key>/
  metadata/run.json
  executor/ validation/ reviewer/ correction/ snapshots/
```

## Retention

Temporal history (TA013); artifacts 90d design default; security-significant audit 365d
design default; accepted snapshot objects/handles may persist until commit / retention.

## Non-goals

No SQL DDL; no product-schema merge; no Workflow-side JSON validation; no durable Task
Tokens; no caller-controlled numeric budgets; no raw FS paths in history; no executor
revision authority; no mandatory validation-result binding on executor-blocked path;
no Workflow-side artifact digest computation; no assumption that `ArtifactRef` embeds a
digest.
