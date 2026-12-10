import fs from "node:fs";
import type { ReviewCandidateEnvelope, RunReviewerInput } from "../contracts/review.js";
import type { ExecutionScopeKey } from "../contracts/identifiers.js";
import { digestRunReviewerInput } from "../canonical/activity-input.js";
import {
  sha256AuthorizationDigest,
  verifyAuthorizationDigest,
} from "../canonical/review-snapshot-authorization.js";
import { DecodeError } from "../decode/errors.js";
import { decodeReviewCandidateEnvelope } from "../decode/review.js";
import { measuredInvocationUsage } from "../runtime/model-invocation-resource-usage.js";
import {
  classifyTerminalFailure,
  type TerminalFailureSignals,
} from "../pure/failure-classifier.js";
import { reviewerActivityKey } from "../pure/activity-keys.js";
import { artifactBindingsEqual } from "../validate/artifact-binding.js";
import { digestReviewerEvidenceSetPayload } from "../validate/evidence-set.js";
import { sha256ArtifactDigest } from "../validate/hash.js";
import { validateImplementationReportBytes } from "../validate/report-schema.js";
import { failBoundary } from "../storage/errors.js";
import { FilesystemArtifactStore } from "../storage/filesystem-artifact-store.js";
import { FilesystemLocalIdempotencyStore } from "../storage/local-idempotency-store.js";
import { FilesystemSnapshotAuthorizationStore } from "../storage/snapshot-authorization-store.js";
import { FilesystemSnapshotObjectStore } from "../storage/snapshot-object-store.js";
import { runRootSegments } from "../storage/layout.js";
import { hashToSafeFileStem } from "../storage/opaque-id.js";
import { ensureDirContained, resolveContainedPath } from "../storage/safe-path.js";
import { FilesystemReviewerAttemptJournal } from "./attempt-journal.js";
import type { ReviewerRuntimeConfig } from "./config.js";
import { reviewerEvidenceSetsEqual } from "./evidence-equality.js";
import {
  buildReviewerInstruction,
  parsePriorFindings,
  type PriorReviewFindings,
} from "./instruction.js";
import {
  createReviewerProvider,
  type ReviewerProvider,
} from "./providers/index.js";
import {
  ProcessReviewerModel,
  classifyReviewerProcessSettlement,
  type ReviewerModel,
} from "./model.js";
import { publishReviewResultArtifact } from "./result-publish.js";
import {
  materializeTrustedReviewerView,
  type VerifiedEvidenceItem,
} from "./reviewer-view.js";
import { observeTreeRevisionFromGitArchiveTar } from "./snapshot-observe.js";
import {
  mapAgentProcessSettlementToProvenanceOutcome,
  runSpawnGuardedByModelInvocationProvenance,
  type ModelInvocationProvenanceMode,
  type ModelInvocationProvenanceStore,
} from "../runtime/model-invocation-provenance.js";

export interface ReviewerServiceDeps {
  config: ReviewerRuntimeConfig;
  /** Optional override for tests (fake model with invocation counter). */
  reviewerModel?: ReviewerModel;
  provider?: ReviewerProvider;
  parentEnv?: NodeJS.ProcessEnv;
  /**
   * Production default is `required`. Pre-TA029 tests must pass
   * `test_harness_exempt` explicitly — never a silent production skip.
   */
  modelInvocationProvenanceMode?: ModelInvocationProvenanceMode;
  provenanceStore?: ModelInvocationProvenanceStore;
}

export interface ReviewerRunHooks {
  cancellationSignal?: AbortSignal | undefined;
  onHeartbeat?: ((details: { phase: string }) => void) | undefined;
  /**
   * Trusted ExecutionScopeKey already verified against Temporal Activity
   * context by the Activity wrapper. Service must not trust input alone.
   */
  trustedExecutionScopeKey: ExecutionScopeKey;
}

interface PreModelSuccess {
  snapshotBytes: Uint8Array;
  observedTreeRevision: string;
  verifiedEvidence: VerifiedEvidenceItem[];
}

/**
 * Production reviewer core (TA010).
 *
 * Pre-model check order (ADR / data-model):
 * 1. derive/verify ExecutionScopeKey from trusted Activity context
 * 2. verify scope / authorization / implementation context (+ auth rehash)
 * 3. exact structural evidence-set equality
 * 4. re-hash ReviewerEvidenceSetPayloadV1
 * 5. verify every evidence ArtifactBinding bytes
 * 6. remasure authorized snapshot / Git-faithful TreeRevision
 * 7. fresh sealed reviewer view (passive subject projection + exactly verified evidence)
 * 8. only then invoke model
 *    Physical reviewer process settlement is persisted as model-invocation
 *    provenance before typed timeout/cancel/nonzero/spawn_error mapping.
 *
 * Multi-failure classification: digest > revision > invariant.
 */
export class ReviewerService {
  readonly storageRoot: string;
  readonly artifactStore: FilesystemArtifactStore;
  readonly idempotencyStore: FilesystemLocalIdempotencyStore;
  readonly authorizationStore: FilesystemSnapshotAuthorizationStore;
  readonly snapshotObjectStore: FilesystemSnapshotObjectStore;
  readonly attemptJournal: FilesystemReviewerAttemptJournal;
  private readonly config: ReviewerRuntimeConfig;
  private readonly reviewerModel: ReviewerModel;
  private readonly parentEnv: NodeJS.ProcessEnv;
  private readonly provenanceMode: ModelInvocationProvenanceMode;
  private readonly provenanceStore: ModelInvocationProvenanceStore | undefined;

  constructor(deps: ReviewerServiceDeps) {
    this.config = deps.config;
    const caps = deps.config.capabilities;
    this.storageRoot = caps.reviewerViewsRoot;
    this.artifactStore = new FilesystemArtifactStore(caps.artifacts);
    this.idempotencyStore = new FilesystemLocalIdempotencyStore(
      caps.idempotencyRoot,
    );
    this.authorizationStore = new FilesystemSnapshotAuthorizationStore(
      caps.snapshotAuthorizationsRoot,
    );
    this.snapshotObjectStore = new FilesystemSnapshotObjectStore(
      caps.snapshotObjectsRoot,
    );
    this.attemptJournal = new FilesystemReviewerAttemptJournal(
      caps.reviewerAttemptsRoot,
    );
    this.parentEnv = deps.parentEnv ?? process.env;
    this.provenanceMode = deps.modelInvocationProvenanceMode ?? "required";
    this.provenanceStore = deps.provenanceStore;
    if (deps.reviewerModel !== undefined) {
      this.reviewerModel = deps.reviewerModel;
    } else {
      const provider =
        deps.provider ?? createReviewerProvider(deps.config.backend);
      this.reviewerModel = new ProcessReviewerModel(
        provider,
        deps.config,
        this.parentEnv,
      );
    }
  }

  async runReviewer(
    input: RunReviewerInput,
    hooks: ReviewerRunHooks,
  ): Promise<ReviewCandidateEnvelope> {
    const scope = hooks.trustedExecutionScopeKey;
    if (input.executionScopeKey !== scope) {
      failBoundary(
        "orchestration_invariant_failed",
        "RunReviewerInput.executionScopeKey mismatch versus trusted Activity scope",
      );
    }

    const key = reviewerActivityKey({
      executionScopeKey: scope,
      logicalReviewAttempt: input.logicalReviewAttempt,
      implementationReportDigest: input.implementation.report.digest,
      evidenceSetDigest: input.implementation.reviewerEvidenceSet.digest,
      treeRevision: input.implementation.validatedTreeRevision,
      authorizationDigest: input.reviewSnapshotRef.authorizationDigest,
      renderAttempt: input.renderAttempt,
    });
    const canonicalInputDigest = digestRunReviewerInput(input);

    const cached = this.idempotencyStore.beginOrReuse<unknown>({
      executionScopeKey: scope,
      idempotencyKey: key,
      activityName: "runReviewer",
      canonicalInputDigest,
    });
    if (cached.kind === "reuse") {
      return this.reverifyCachedEnvelope(cached.output, input, scope);
    }

    // Atomic exclusive claim — no lookup→write race across Workers.
    this.attemptJournal.claimPhysicalAttempt({
      executionScopeKey: scope,
      idempotencyKey: key,
      canonicalInputDigest,
    });

    // Transitions to true only via onSpawned at OS child creation.
    let physicalSpawnOccurred = false;
    let provenancePersisted = false;
    try {
      const preModel = this.runPreModelChecks(input, scope);
      const report = preModel.verifiedEvidence.find((item) =>
        artifactBindingsEqual(item.binding, input.implementation.report)
      );
      const view = materializeTrustedReviewerView({
        storageRoot: this.storageRoot,
        executionScopeKey: scope,
        renderAttempt: input.renderAttempt,
        archiveBytes: preModel.snapshotBytes,
        verifiedEvidence: preModel.verifiedEvidence,
        focusPaths: report === undefined ? [] : changedPathsFromReport(report.bytes),
      });
      const instruction = buildReviewerInstruction(input, {
        priorFindings: this.loadPriorReviewFindings(input, scope),
      });
      // Collision-free host capture identity: opaque hash of the complete
      // reviewer physical activity key (scope + logical + digests + render).
      const outputStem = hashToSafeFileStem(key);
      ensureDirContained(this.storageRoot, [
        ...runRootSegments(scope),
        "reviewer-outputs",
      ]);
      const outputDirAbs = resolveContainedPath(this.storageRoot, [
        ...runRootSegments(scope),
        "reviewer-outputs",
        outputStem,
      ]);
      // Create the collision-free capture directory before model start so even
      // fake models share the same host identity layout.
      fs.mkdirSync(outputDirAbs, { recursive: true, mode: 0o700 });

      const modelResult = await runSpawnGuardedByModelInvocationProvenance({
        mode: this.provenanceMode,
        prepareInput: {
          env: this.parentEnv,
          executionScopeKey: scope,
          role: "reviewer",
          idempotencyKey: key,
          taskKey: input.taskKey,
          backend: this.config.backend,
          requestedModel:
            this.config.backend === "cursor"
              ? this.config.cursorModel
              : this.config.codexModel,
          requestedReasoningEffort: this.config.reasoningEffort,
          invocationModel:
            this.config.backend === "cursor"
              ? this.config.cursorInvocationModel
              : this.config.codexModel,
          logicalAttempt: input.logicalReviewAttempt,
          renderAttempt: input.renderAttempt,
          ...(this.provenanceStore !== undefined
            ? { store: this.provenanceStore }
            : {}),
        },
        spawn: () =>
          this.reviewerModel.run({
            reviewerViewAbsPath: view.viewRootAbs,
            instruction,
            outputDirAbs,
            onSpawned: () => {
              physicalSpawnOccurred = true;
            },
            ...(hooks.cancellationSignal !== undefined
              ? { cancellationSignal: hooks.cancellationSignal }
              : {}),
            ...(hooks.onHeartbeat !== undefined
              ? { onHeartbeat: hooks.onHeartbeat }
              : {}),
          }),
        toPersist: (result) => ({
          outcome: mapAgentProcessSettlementToProvenanceOutcome(
            result.processResult,
          ),
          stdoutText: Buffer.from(
            result.processResult.stdout.bytes,
          ).toString("utf8"),
          stderrText: Buffer.from(
            result.processResult.stderr.bytes,
          ).toString("utf8"),
          structuredMetadata: result.processResult.tokenUsage,
        }),
      });
      provenancePersisted = this.provenanceMode === "required";
      if (modelResult.spawned) {
        physicalSpawnOccurred = true;
      }

      classifyReviewerProcessSettlement(modelResult.processResult);
      if (modelResult.reviewResultBytes.byteLength === 0) {
        failBoundary(
          "orchestration_invariant_failed",
          "reviewer model produced empty review result",
        );
      }

      const reviewBinding = publishReviewResultArtifact({
        artifactStore: this.artifactStore,
        executionScopeKey: scope,
        logicalReviewAttempt: input.logicalReviewAttempt,
        implementationReportDigest: input.implementation.report.digest,
        evidenceSetDigest: input.implementation.reviewerEvidenceSet.digest,
        authorizationDigest: input.reviewSnapshotRef.authorizationDigest,
        renderAttempt: input.renderAttempt,
        reviewResultBytes: modelResult.reviewResultBytes,
      });

      const envelope: ReviewCandidateEnvelope = {
        review: reviewBinding,
        reviewSnapshotRef: input.reviewSnapshotRef,
        sourceImplementationReport: input.implementation.report,
        reviewedEvidenceSetDigest: input.implementation.reviewerEvidenceSet.digest,
        sourceExecutionScopeKey: scope,
        expectedTreeRevision: input.implementation.validatedTreeRevision,
        observedSnapshotTreeRevision: preModel.observedTreeRevision,
        snapshotContentDigest:
          input.reviewSnapshotRef.authorization.objectRef.contentDigest,
        snapshotAuthorizationDigest: input.reviewSnapshotRef.authorizationDigest,
        sourceTaskKey: input.taskKey,
        sourceRequestCorrelationId: input.requestCorrelationId,
        logicalReviewAttempt: input.logicalReviewAttempt,
        renderAttempt: input.renderAttempt,
        ...(modelResult.processResult.tokenUsage === undefined ? {} : {
          resourceUsage: measuredInvocationUsage(this.config.backend, modelResult.processResult.tokenUsage),
        }),
      };

      // Re-verify published binding before commit.
      this.artifactStore.verify({
        executionScopeKey: scope,
        binding: reviewBinding,
      });

      return this.idempotencyStore.commit({
        executionScopeKey: scope,
        idempotencyKey: key,
        activityName: "runReviewer",
        canonicalInputDigest,
        output: envelope,
      });
    } catch (error) {
      // Clear claim only when certain no model process was started and no
      // invocation provenance was persisted. Required-mode spawn_error still
      // consumes the physical-attempt claim once provenance exists.
      if (!physicalSpawnOccurred && !provenancePersisted) {
        this.attemptJournal.clearClaim({
          executionScopeKey: scope,
          idempotencyKey: key,
        });
      }
      throw error;
    }
  }

  /** Prior-round findings are guidance only; an unreadable prior review must not stop the review. */
  private loadPriorReviewFindings(
    input: RunReviewerInput,
    trustedScope: ExecutionScopeKey,
  ): PriorReviewFindings {
    if (input.priorReviewResult === undefined) {
      return { kind: "none" };
    }
    try {
      const bytes = this.artifactStore.read({
        executionScopeKey: trustedScope,
        ref: input.priorReviewResult.ref,
      });
      if (sha256ArtifactDigest(bytes) !== input.priorReviewResult.digest) {
        return { kind: "unavailable" };
      }
      return { kind: "loaded", findings: parsePriorFindings(bytes) };
    } catch {
      return { kind: "unavailable" };
    }
  }

  private runPreModelChecks(
    input: RunReviewerInput,
    trustedScope: ExecutionScopeKey,
  ): PreModelSuccess {
    const signals: TerminalFailureSignals = {
      artifactDigestMismatch: false,
      reviewRevisionMismatch: false,
      orchestrationInvariantFailed: false,
    };

    const impl = input.implementation;
    const auth = input.reviewSnapshotRef.authorization;

    // --- 1–2. Scope / authorization / implementation context ---
    if (input.executionScopeKey !== trustedScope) {
      signals.orchestrationInvariantFailed = true;
    }
    if (impl.executionScopeKey !== trustedScope) {
      signals.orchestrationInvariantFailed = true;
    }
    if (auth.createdForExecutionScopeKey !== trustedScope) {
      signals.orchestrationInvariantFailed = true;
    }
    if (impl.taskKey !== input.taskKey) {
      signals.orchestrationInvariantFailed = true;
    }
    if (auth.createdForTaskKey !== input.taskKey) {
      signals.orchestrationInvariantFailed = true;
    }
    if (impl.requestCorrelationId !== input.requestCorrelationId) {
      signals.orchestrationInvariantFailed = true;
    }
    if (auth.createdForRequestCorrelationId !== input.requestCorrelationId) {
      signals.orchestrationInvariantFailed = true;
    }
    if (auth.createdForLogicalReviewAttempt !== input.logicalReviewAttempt) {
      signals.orchestrationInvariantFailed = true;
    }
    if (
      !artifactBindingsEqual(auth.sourceImplementationReport, impl.report)
    ) {
      signals.orchestrationInvariantFailed = true;
    }

    // TreeRevision metadata predicates (revision class).
    if (auth.objectRef.treeRevision !== impl.validatedTreeRevision) {
      signals.reviewRevisionMismatch = true;
    }

    // Authorization payload rehash (digest class).
    try {
      verifyAuthorizationDigest(input.reviewSnapshotRef);
    } catch (error) {
      if (isBoundaryCode(error, "artifact_digest_mismatch")) {
        signals.artifactDigestMismatch = true;
      } else if (isBoundaryCode(error, "orchestration_invariant_failed")) {
        signals.orchestrationInvariantFailed = true;
      } else {
        throw error;
      }
    }
    try {
      const recomputed = sha256AuthorizationDigest(auth);
      if (recomputed !== input.reviewSnapshotRef.authorizationDigest) {
        signals.artifactDigestMismatch = true;
      }
    } catch {
      signals.orchestrationInvariantFailed = true;
    }

    // --- 3. Exact structural evidence equality (before any evidence byte reads) ---
    const evidenceEqual = reviewerEvidenceSetsEqual(
      input.evidenceSet,
      impl.reviewerEvidenceSet,
    );
    if (!evidenceEqual) {
      signals.orchestrationInvariantFailed = true;
    }

    const verifiedEvidence: VerifiedEvidenceItem[] = [];

    // If equality failed, skip evidence digest rehash + byte reads.
    if (evidenceEqual) {
      // --- 4. Independent evidence payload digest rehash ---
      const recomputedEvidence = digestReviewerEvidenceSetPayload(
        impl.reviewerEvidenceSet.payload,
      );
      if (recomputedEvidence.digest !== impl.reviewerEvidenceSet.digest) {
        signals.artifactDigestMismatch = true;
      }
      if (recomputedEvidence.digest !== input.evidenceSet.digest) {
        signals.artifactDigestMismatch = true;
      }

      // --- 5. Verify every evidence ArtifactBinding against ArtifactStore ---
      for (const item of impl.reviewerEvidenceSet.payload.items) {
        try {
          const bytes = this.artifactStore.read({
            executionScopeKey: trustedScope,
            ref: item.ref,
          });
          const actual = sha256ArtifactDigest(bytes);
          if (actual !== item.digest) {
            signals.artifactDigestMismatch = true;
          } else {
            verifiedEvidence.push({
              binding: item,
              bytes,
            });
          }
        } catch (error) {
          if (isBoundaryCode(error, "artifact_digest_mismatch")) {
            signals.artifactDigestMismatch = true;
          } else if (isBoundaryCode(error, "orchestration_invariant_failed")) {
            signals.orchestrationInvariantFailed = true;
          } else {
            throw error;
          }
        }
      }
    }

    // Open run-local authorization (cross-scope / stale rejected).
    let openedAuth = input.reviewSnapshotRef;
    try {
      if (auth.createdForExecutionScopeKey !== trustedScope) {
        signals.orchestrationInvariantFailed = true;
      } else {
        openedAuth = this.authorizationStore.openAndVerify({
          executionScopeKey: trustedScope,
          snapshotId: auth.snapshotId,
          expectedDigest: input.reviewSnapshotRef.authorizationDigest,
        });
      }
    } catch (error) {
      if (isBoundaryCode(error, "artifact_digest_mismatch")) {
        signals.artifactDigestMismatch = true;
      } else if (isBoundaryCode(error, "orchestration_invariant_failed")) {
        signals.orchestrationInvariantFailed = true;
      } else if (isBoundaryCode(error, "review_revision_mismatch")) {
        signals.reviewRevisionMismatch = true;
      } else {
        throw error;
      }
    }

    // Snapshot object content digest verification.
    let snapshotBytes: Uint8Array | undefined;
    try {
      snapshotBytes = this.snapshotObjectStore.verify(openedAuth.authorization.objectRef);
    } catch (error) {
      if (isBoundaryCode(error, "artifact_digest_mismatch")) {
        signals.artifactDigestMismatch = true;
      } else if (isBoundaryCode(error, "orchestration_invariant_failed")) {
        signals.orchestrationInvariantFailed = true;
      } else {
        throw error;
      }
    }

    // --- 6. Remeasure observed tree from immutable snapshot bytes (Git-faithful) ---
    let observedTreeRevision = impl.validatedTreeRevision;
    if (snapshotBytes !== undefined) {
      try {
        observedTreeRevision =
          observeTreeRevisionFromGitArchiveTar(snapshotBytes);
        if (observedTreeRevision !== impl.validatedTreeRevision) {
          signals.reviewRevisionMismatch = true;
        }
        if (
          observedTreeRevision !==
          openedAuth.authorization.objectRef.treeRevision
        ) {
          signals.reviewRevisionMismatch = true;
        }
      } catch (error) {
        if (isBoundaryCode(error, "orchestration_invariant_failed")) {
          signals.orchestrationInvariantFailed = true;
        } else {
          throw error;
        }
      }
    }

    if (
      signals.artifactDigestMismatch ||
      signals.reviewRevisionMismatch ||
      signals.orchestrationInvariantFailed
    ) {
      failBoundary(
        classifyTerminalFailure(signals),
        "reviewer pre-model checks failed",
      );
    }

    if (snapshotBytes === undefined) {
      failBoundary(
        "orchestration_invariant_failed",
        "reviewer snapshot bytes unavailable after pre-model checks",
      );
    }

    if (
      verifiedEvidence.length !==
      impl.reviewerEvidenceSet.payload.items.length
    ) {
      failBoundary(
        "orchestration_invariant_failed",
        "reviewer verified evidence count mismatch",
      );
    }

    return { snapshotBytes, observedTreeRevision, verifiedEvidence };
  }

  /**
   * Idempotency reuse: exact-decode cached envelope, re-run full pre-model
   * verification against current input, re-verify review binding bytes, and
   * compare all trusted provenance to freshly verified facts.
   */
  private reverifyCachedEnvelope(
    rawOutput: unknown,
    input: RunReviewerInput,
    scope: ExecutionScopeKey,
  ): ReviewCandidateEnvelope {
    let envelope: ReviewCandidateEnvelope;
    try {
      envelope = decodeReviewCandidateEnvelope(rawOutput);
    } catch (error) {
      if (error instanceof DecodeError) {
        failBoundary(
          "orchestration_invariant_failed",
          "corrupt cached ReviewCandidateEnvelope",
        );
      }
      throw error;
    }

    // Re-establish complete trusted input state (no model invocation).
    const preModel = this.runPreModelChecks(input, scope);

    if (envelope.sourceExecutionScopeKey !== scope) {
      failBoundary(
        "orchestration_invariant_failed",
        "cached review envelope scope mismatch",
      );
    }
    if (
      !artifactBindingsEqual(
        envelope.sourceImplementationReport,
        input.implementation.report,
      )
    ) {
      failBoundary(
        "orchestration_invariant_failed",
        "cached review envelope implementation binding mismatch",
      );
    }
    if (
      envelope.reviewedEvidenceSetDigest !==
      input.implementation.reviewerEvidenceSet.digest
    ) {
      failBoundary(
        "orchestration_invariant_failed",
        "cached review envelope evidence digest mismatch",
      );
    }
    if (
      envelope.snapshotAuthorizationDigest !==
      input.reviewSnapshotRef.authorizationDigest
    ) {
      failBoundary(
        "orchestration_invariant_failed",
        "cached review envelope authorization digest mismatch",
      );
    }
    if (
      envelope.snapshotContentDigest !==
      input.reviewSnapshotRef.authorization.objectRef.contentDigest
    ) {
      failBoundary(
        "orchestration_invariant_failed",
        "cached review envelope snapshot content digest mismatch",
      );
    }
    if (
      envelope.expectedTreeRevision !==
      input.implementation.validatedTreeRevision
    ) {
      failBoundary(
        "orchestration_invariant_failed",
        "cached review envelope expected tree revision mismatch",
      );
    }
    if (envelope.observedSnapshotTreeRevision !== preModel.observedTreeRevision) {
      failBoundary(
        "orchestration_invariant_failed",
        "cached review envelope observed tree revision mismatch",
      );
    }
    if (
      envelope.reviewSnapshotRef.authorization.snapshotId !==
      input.reviewSnapshotRef.authorization.snapshotId
    ) {
      failBoundary(
        "orchestration_invariant_failed",
        "cached review envelope snapshot id mismatch",
      );
    }
    if (
      envelope.reviewSnapshotRef.authorizationDigest !==
      input.reviewSnapshotRef.authorizationDigest
    ) {
      failBoundary(
        "orchestration_invariant_failed",
        "cached ReviewSnapshotRef digest mismatch",
      );
    }
    if (
      !reviewSnapshotRefsEqual(envelope.reviewSnapshotRef, input.reviewSnapshotRef)
    ) {
      failBoundary(
        "orchestration_invariant_failed",
        "cached ReviewSnapshotRef mismatch",
      );
    }
    if (envelope.logicalReviewAttempt !== input.logicalReviewAttempt) {
      failBoundary(
        "orchestration_invariant_failed",
        "cached review envelope logical review attempt mismatch",
      );
    }
    if (envelope.renderAttempt !== input.renderAttempt) {
      failBoundary(
        "orchestration_invariant_failed",
        "cached review envelope render attempt mismatch",
      );
    }
    if (envelope.sourceTaskKey !== input.taskKey) {
      failBoundary(
        "orchestration_invariant_failed",
        "cached review envelope taskKey mismatch",
      );
    }
    if (envelope.sourceRequestCorrelationId !== input.requestCorrelationId) {
      failBoundary(
        "orchestration_invariant_failed",
        "cached review envelope correlation mismatch",
      );
    }

    // Byte-verify published review artifact.
    this.artifactStore.verify({
      executionScopeKey: scope,
      binding: envelope.review,
    });

    return envelope;
  }
}

function changedPathsFromReport(bytes: Uint8Array): string[] {
  const { raw } = validateImplementationReportBytes(bytes);
  const changedFiles: unknown = raw.changed_files;
  if (!Array.isArray(changedFiles)) return [];
  return changedFiles.flatMap((file: unknown) =>
    typeof file === "object" && file !== null &&
    "path" in file && typeof file.path === "string"
      ? [file.path]
      : [],
  );
}

function reviewSnapshotRefsEqual(
  a: ReviewCandidateEnvelope["reviewSnapshotRef"],
  b: ReviewCandidateEnvelope["reviewSnapshotRef"],
): boolean {
  return (
    a.authorizationDigest === b.authorizationDigest &&
    a.authorization.snapshotId === b.authorization.snapshotId &&
    a.authorization.objectRef.objectId === b.authorization.objectRef.objectId &&
    a.authorization.objectRef.treeRevision ===
      b.authorization.objectRef.treeRevision &&
    a.authorization.objectRef.contentDigest ===
      b.authorization.objectRef.contentDigest &&
    a.authorization.createdForExecutionScopeKey ===
      b.authorization.createdForExecutionScopeKey &&
    a.authorization.createdForTaskKey === b.authorization.createdForTaskKey &&
    a.authorization.createdForRequestCorrelationId ===
      b.authorization.createdForRequestCorrelationId &&
    a.authorization.createdForLogicalReviewAttempt ===
      b.authorization.createdForLogicalReviewAttempt &&
    artifactBindingsEqual(
      a.authorization.sourceImplementationReport,
      b.authorization.sourceImplementationReport,
    )
  );
}

function isBoundaryCode(
  error: unknown,
  code: TerminalFailureSignals extends never ? never : string,
): boolean {
  return (
    typeof error === "object" &&
    error !== null &&
    "code" in error &&
    (error as { code: unknown }).code === code
  );
}
