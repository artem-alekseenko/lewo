# Specification Quality Checklist: Agent Orchestration

**Purpose**: Record completeness and acceptance of the TA001 architecture package
**Created**: 2026-07-31
**Updated**: 2026-08-01 (trust-boundary: validate-impl expectedExecutionScopeKey;
runReviewer evidenceSet equality; ActivityInputDigest classifier wording)
**Feature**: [spec.md](../spec.md)
**Note**: This checklist is operational review aid, not a new product-requirement authority

## Completeness

- [x] `spec.md`, `plan.md`, `research.md`, `data-model.md`, `quickstart.md`, ADR, checklist exist
- [x] Problem, users, scope, non-goals, journeys documented
- [x] FR-ORCH / AC-ORCH / FM-ORCH IDs present with traceability
- [x] Future TA001–TA014 roadmap present without creating `tasks.md`; handoff to
  capability `003-agent-development-control-plane` documented
- [x] No orchestration API TypeSpec/contracts created (explicitly deferred)

## No product requirement invention

- [x] Does not redefine feature `001` product behavior
- [x] Does not alter constitution learning-domain rules
- [x] `.agent/` remains process-policy authority only
- [x] Quickstart marked as design preview / planned

## Trusted validation boundary

- [x] Workflow Worker does not mount artifact filesystem / read contents / run verifier / receive raw JSON
- [x] Workflow never computes artifact digests
- [x] Validators owned exclusively by `agent-report-validator`
- [x] Workflow transitions only on `Validated*` envelopes

## ArtifactBinding provenance

- [x] Nominal `Sha256Digest<Kind>` kinds (`ArtifactDigest`, `SnapshotContentDigest`,
  `AuthorizationDigest`, `SourceBindingDigest`, `EvidenceSetDigest`, `ActivityInputDigest`)
  defined; plain `string` and cross-kind assignment forbidden without decoder
- [x] `ArtifactRef` is not a digest carrier
- [x] Every provenance-critical producing Activity returns ref+digest binding
- [x] Stage results (`ExecutionStageResult`, `ValidationStageResult`) return bindings
- [x] `WorkspaceRevisionMeasurement.measurement` is an `ArtifactBinding`
- [x] Candidate / validated impl use binding fields (no parallel ref+digest)

## Review path bindings

- [x] `runReviewer` as producer returns `review: ArtifactBinding` after atomic publish
- [x] Review candidate does not contain parallel review ref+digest
- [x] Source implementation report is a single `ArtifactBinding`
- [x] Reviewer evidence uses trusted `ReviewerEvidenceSet` (not bare binding array)
- [x] Evidence bindings and evidence-set payload digest verified before model invocation
- [x] `ValidatedReviewProvenance.review` equals candidate review binding
- [x] validate-review key is constructible without Workflow artifact reads
- [x] Bare authoritative `ArtifactRef` does not remain in review/terminal path

## AuthorizationDigest without self-reference

- [x] `AuthorizationDigest` does not hash a structure containing itself
- [x] Digestable authorization payload is versioned and exact
  (`ReviewSnapshotAuthorizationPayloadV1`)
- [x] ReviewSnapshot authorization contains `ExecutionScopeKey`
  (`createdForExecutionScopeKey`)
- [x] Snapshot content / authorization-payload digest mismatches → `artifact_digest_mismatch`

## ReviewerEvidenceSet

- [x] Reviewer evidence set has trusted producer (`validateImplementationReport` /
  `agent-report-validator`) and digest
- [x] Item order is part of identity; duplicates forbidden
- [x] Reviewer / validate-review keys include evidence-set digest
- [x] Validated review preserves evidence identity (`reviewedEvidenceSetDigest`)
- [x] Terminal invariants check evidence identity

## ExecutionScopeKey authority

- [x] `ExecutionScopeKey` is nominal and not caller-controlled on `RunTaskInput`
- [x] Review candidate and validated review contain exact scope
- [x] Terminal invariants check execution scope
- [x] `validateImplementationReport` checks candidate scope against current expected scope
- [x] `ValidatedImplementationReport` cannot inherit unchecked candidate scope
- [x] Idempotency namespace includes request correlation (`ExecutionScopeKey`)
- [x] All local keys begin with `<execution-scope-key>`
- [x] validate-impl key uses `source-binding-digest`
- [x] validate-review key uses candidate review + sourceImplementationReport +
  evidence-set digests
- [x] Authorized rerun does not reuse run-local records from prior correlation
- [x] Infra retry within one scope reuses results only when `canonicalInputDigest` matches
- [x] SnapshotObject MAY reuse globally; ReviewSnapshotRef MUST NOT cross scopes
- [x] FR-ORCH-082 snapshot key uses execution scope, not bare Workflow ID

## Reviewer evidence authority

- [x] `runReviewer` cannot consume an evidence set different from
  `ValidatedImplementationReport.reviewerEvidenceSet`
- [x] Evidence-set equality is checked before model invocation
- [x] `reviewedEvidenceSetDigest` is copied from validated implementation evidence
  provenance only after equality succeeds

## LocalIdempotencyRecord input-digest guard

- [x] Local idempotency cache hit checks `canonicalInputDigest`
- [x] Same key + different input digest → `orchestration_invariant_failed`
- [x] `ActivityInputDigest` classifier wording is consistent across documents
  (semantic-input identity → invariant; not `artifact_digest_mismatch`)
- [x] Applied to listed side-effect Activities (prepareWorkspace through cleanupWorkspace)

## Terminal invariants / failure classification / evidence

- [x] ReadyForCommitResult checks full implementation/review/snapshot/scope/evidence provenance
- [x] ExternalBlockedResult checks current attempts, permitted blocked source, snapshot
  authorization, and scope/evidence equalities
- [x] Terminal failure-code classification is exact (digest / revision / invariant)
- [x] Multi-failure precedence is fixed: digest > revision > invariant
- [x] Terminal failure evidence is `failureEvidence?: ArtifactBinding`
- [x] No remaining softened alternative-choice wording in failure-classification context

## Closed enums

- [x] ADR again contains all declared closed enums including `ValidationStatus` and `WorkflowBlockCode`

## TreeRevision / executor authority

- [x] Executor result is not revision authority
- [x] After executor blocked, Workflow always calls `measureWorkspaceRevision` on `agent-workspace`
- [x] Decoder rejects executor results containing revision

## Policy mismatch

- [x] Exact single-outcome policy mismatch table
- [x] Implementation policy mismatch always → `agent_policy_version_mismatch`
- [x] Schema-invalid implementation always → `implementation_report_invalid`

## Delivery ownership

- [x] TA004: ValidateImplementationReportInput.expectedExecutionScopeKey;
  validated implementation scope invariant; nominal digest / ExecutionScopeKey types;
  authorization payload/envelope; terminal fields; LocalIdempotencyRecord; decoders
- [x] TA005: integration/replay foundation + executable coverage for the TA004 SUT
  (Temporal test server, Workflow-only Worker, committed histories,
  `Worker.runReplayHistory` deployment gate, start/query/cancel identity policies,
  scope observation, queue isolation, input-digest guard, precedence classification,
  policy-version `1.0.0` cancel-history replay). Acceptance scenarios whose
  production SUT is TA006/TA007/TA010/`authorizeRerun` remain normative and become
  executable gates when that owning production phase lands — not faked in TA005
  (see `agent-orchestration/test/TA005-coverage.md`)
- [x] TA006: validateImplementationReport exact scope check;
  trusted ReviewerEvidenceSet construction; evidence-set canonicalization;
  ValidateReviewResult evidence/scope checks; executable wrong-scope /
  review-TOCTOU gates when this SUT lands
- [x] TA007: authorization payload storage; canonical authorization serialization;
  ExecutionScopeKey vs Temporal context; authorization/evidence digest codecs;
  executable authorization-canonicalization / changed-evidence gates when this SUT lands
- [x] TA009: ValidationStageResult bindings and blocked_external codes
- [x] TA010: RunReviewerInput.evidenceSet == implementation.reviewerEvidenceSet
  before model invocation; pre-model evidence-set verification; reviewer key includes
  EvidenceSetDigest; candidate/validated review evidence provenance; executable
  pre-model evidence-equality / validate-review idempotency gates when this SUT lands
- [x] TA011: new evidence set and review authorization per correction iteration

## Alternatives / Ansible / no implementation

- [x] Seven alternatives fully scored
- [x] Ansible deferred to TA013
- [x] No runtime implementation in TA001; ADR Accepted; no commit; TA002/T096+ not started

## Traceability / validation evidence

- [x] FR → ADR/plan/entity/AC/TA matrix present
- [x] Each FR has AC and future owner
- [x] ADR headers: FR-ORCH-001–116, AC-ORCH-001–165, FM-ORCH-001–052
- [x] Validation `git diff --stat` after `git add --intent-to-add` shows full insertions for the untracked package

## Notes

- ADR status is **Accepted** after human architecture review on 2026-08-01.
- Next implementation step after acceptance: TA002 bootstrap (not part of TA001).
