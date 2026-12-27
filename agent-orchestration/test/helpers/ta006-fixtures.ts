import { createHash } from "node:crypto";
import type { ArtifactBinding } from "../../src/contracts/artifacts.js";
import type { ValidateImplementationReportInput } from "../../src/contracts/candidates.js";
import type { AgentPolicyVersion } from "../../src/contracts/enums.js";
import type {
  ReviewSnapshotRef,
  ValidateReviewResultInput,
} from "../../src/contracts/review.js";
import type { ImplementationSourceProvenance } from "../../src/contracts/sources.js";
import { brandExecutionScopeKey } from "../../src/decode/artifacts.js";
import { brandCandidateAgentPolicyVersion } from "../../src/decode/candidates.js";
import {
  brandArtifactDigest,
  decodeAuthorizationDigest,
  decodeEvidenceSetDigest,
  decodeSnapshotContentDigest,
} from "../../src/decode/digests.js";
import type { ArtifactByteReader } from "../../src/validate/artifact-byte-reader.js";
import { sha256ArtifactDigest } from "../../src/validate/hash.js";

export const SCOPE_A = brandExecutionScopeKey(
  "Z2OT4FIFNI6BT32V7AS5BSOR7DSLCBWCIB4EMBFPEK55L5LGIAMQ",
);
export const SCOPE_B = brandExecutionScopeKey(
  "BAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
);
export const TREE =
  "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
export const TREE_B =
  "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
/** Orchestration taskKey (canonical lowercase KEY_PATTERN). */
export const TASK = "demo-task";
/** `.agent` implementation-report / review-result task_id (AgentReportTaskId). */
export const REPORT_TASK_ID = "T006" as import("../../src/contracts/identifiers.js").AgentReportTaskId;
export const CORRELATION = "01234567-89ab-4cde-8901-23456789abcd";
export const POLICY = "1.0.0" as AgentPolicyVersion;

export function digestOf(bytes: Uint8Array | string): ReturnType<
  typeof brandArtifactDigest
> {
  const buf =
    typeof bytes === "string" ? new TextEncoder().encode(bytes) : bytes;
  return sha256ArtifactDigest(buf);
}

export function binding(ref: string, bytes: Uint8Array | string): ArtifactBinding {
  return {
    ref: ref as ArtifactBinding["ref"],
    digest: digestOf(bytes),
  };
}

export function memoryReader(
  store: Map<string, Uint8Array>,
): ArtifactByteReader {
  return {
    async read(ref) {
      const bytes = store.get(ref);
      if (bytes === undefined) {
        throw new Error(`missing artifact ${ref}`);
      }
      return bytes;
    },
  };
}

export function completedImplementationReport(taskId = REPORT_TASK_ID): string {
  return JSON.stringify({
    schema_version: "1.0.0",
    task_id: taskId,
    status: "completed",
    summary: "TA006 completed implementation fixture.",
    initial_git_state: {
      clean: true,
      status_short: "",
    },
    changed_files: [
      {
        path: "agent-orchestration/src/validate/index.ts",
        change_type: "added",
      },
    ],
    requirement_mapping: [
      {
        requirement_ref: "AC-ORCH-159",
        satisfaction: "satisfied",
        evidence: "scope equality enforced",
        required: true,
      },
    ],
    commands: [
      {
        command: "npm --prefix agent-orchestration run typecheck",
        status: "passed",
        required: true,
        exit_code: 0,
        output_ref: "artifacts/agent/typecheck.txt",
        notes: "ok",
      },
    ],
    generated_artifacts: [],
    deviations: [],
    blockers: [],
    git: {
      commit_created: false,
      commit_sha: null,
    },
  });
}

export function blockedImplementationReport(taskId = REPORT_TASK_ID): string {
  return JSON.stringify({
    schema_version: "1.0.0",
    task_id: taskId,
    status: "blocked",
    summary: "TA006 blocked implementation fixture.",
    initial_git_state: {
      clean: true,
      status_short: "",
    },
    changed_files: [],
    requirement_mapping: [
      {
        requirement_ref: "external docker",
        satisfaction: "blocked",
        evidence: "environment unavailable",
        required: true,
      },
    ],
    commands: [
      {
        command: "docker info",
        status: "not_run",
        required: true,
        exit_code: null,
        output_ref: null,
        notes: "Docker Engine unavailable",
      },
    ],
    generated_artifacts: [],
    deviations: [],
    blockers: [
      {
        description: "Docker Engine unavailable",
        category: "environment",
      },
    ],
    git: {
      commit_created: false,
      commit_sha: null,
    },
  });
}

export function acceptedReviewResult(taskId = REPORT_TASK_ID): string {
  return JSON.stringify({
    schema_version: "1.0.0",
    task_id: taskId,
    policy_version: POLICY,
    verdict: "accepted",
    summary: "TA006 accepted review fixture.",
    findings: [],
    scope_violations: [],
    commands_reviewed: [
      {
        command: "npm --prefix agent-orchestration run typecheck",
        status: "passed",
        required: true,
        exit_code: 0,
        output_ref: "artifacts/agent/typecheck.txt",
      },
    ],
    residual_risks: [],
    external_blockers: [],
  });
}

export function changesRequiredReviewResult(taskId = REPORT_TASK_ID): string {
  return JSON.stringify({
    schema_version: "1.0.0",
    task_id: taskId,
    policy_version: POLICY,
    verdict: "changes_required",
    summary: "TA006 changes_required review fixture.",
    findings: [
      {
        id: "F001",
        rule_id: "RV-CORE-001",
        severity: "high",
        category: "correctness",
        blocking: true,
        file: "agent-orchestration/src/validate/index.ts",
        line_start: 1,
        line_end: 2,
        problem: "missing coverage",
        evidence: "no test for path",
        required_fix: "add test",
      },
    ],
    scope_violations: [],
    commands_reviewed: [
      {
        command: "npm --prefix agent-orchestration run test:unit",
        status: "passed",
        required: true,
        exit_code: 0,
        output_ref: "artifacts/agent/unit.txt",
      },
    ],
    residual_risks: [],
    external_blockers: [],
  });
}

export function validationResultBytes(kind: string): string {
  return JSON.stringify({ kind, ok: true });
}

export function makePassedValidationInput(opts?: {
  reportText?: string;
  validationText?: string;
  scope?: typeof SCOPE_A;
  task?: string;
  reportTaskId?: typeof REPORT_TASK_ID;
  correlation?: string;
  attempt?: number;
  tree?: string;
  policy?: AgentPolicyVersion;
  expectedScope?: typeof SCOPE_A;
  reportRef?: string;
  validationRef?: string;
}): {
  input: ValidateImplementationReportInput;
  store: Map<string, Uint8Array>;
  reportBytes: Uint8Array;
  validationBytes: Uint8Array;
} {
  const reportTaskId = opts?.reportTaskId ?? REPORT_TASK_ID;
  const reportText =
    opts?.reportText ?? completedImplementationReport(reportTaskId);
  const validationText =
    opts?.validationText ?? validationResultBytes("passed");
  const reportBytes = new TextEncoder().encode(reportText);
  const validationBytes = new TextEncoder().encode(validationText);
  const reportRef = opts?.reportRef ?? "impl-report-1";
  const validationRef = opts?.validationRef ?? "validation-1";
  const report = binding(reportRef, reportBytes);
  const validationResult = binding(validationRef, validationBytes);
  const scope = opts?.scope ?? SCOPE_A;
  const expectedScope = opts?.expectedScope ?? scope;
  const tree = opts?.tree ?? TREE;
  const policy = opts?.policy ?? POLICY;
  const source: ImplementationSourceProvenance = {
    kind: "validation",
    validationKind: "passed",
    validationResult,
    treeRevision: tree,
  };
  const store = new Map<string, Uint8Array>([
    [reportRef, reportBytes],
    [validationRef, validationBytes],
  ]);
  const input: ValidateImplementationReportInput = {
    candidate: {
      status: "completed",
      report,
      executionScopeKey: scope,
      sourceTaskKey: opts?.task ?? TASK,
      sourceRequestCorrelationId: opts?.correlation ?? CORRELATION,
      logicalImplementationAttempt: opts?.attempt ?? 0,
      policyVersion: brandCandidateAgentPolicyVersion(policy),
      source,
    },
    expectedSource: structuredClone(source),
    expectedExecutionScopeKey: expectedScope,
    expectedTreeRevision: tree,
    expectedTaskKey: opts?.task ?? TASK,
    expectedReportTaskId: reportTaskId,
    expectedRequestCorrelationId: opts?.correlation ?? CORRELATION,
    expectedLogicalImplementationAttempt: opts?.attempt ?? 0,
    expectedAgentPolicyVersion: policy,
  };
  return { input, store, reportBytes, validationBytes };
}

export function makeBlockedExternalInput(): {
  input: ValidateImplementationReportInput;
  store: Map<string, Uint8Array>;
} {
  const reportText = blockedImplementationReport();
  const validationText = validationResultBytes("blocked_external");
  const reportBytes = new TextEncoder().encode(reportText);
  const validationBytes = new TextEncoder().encode(validationText);
  const report = binding("impl-blocked-1", reportBytes);
  const validationResult = binding("validation-blocked-1", validationBytes);
  const source: ImplementationSourceProvenance = {
    kind: "validation",
    validationKind: "blocked_external",
    validationResult,
    treeRevision: TREE,
    externalBlockCodes: ["environment_unavailable"],
  };
  const store = new Map<string, Uint8Array>([
    ["impl-blocked-1", reportBytes],
    ["validation-blocked-1", validationBytes],
  ]);
  const input: ValidateImplementationReportInput = {
    candidate: {
      status: "blocked",
      report,
      executionScopeKey: SCOPE_A,
      sourceTaskKey: TASK,
      sourceRequestCorrelationId: CORRELATION,
      logicalImplementationAttempt: 0,
      policyVersion: brandCandidateAgentPolicyVersion(POLICY),
      source,
    },
    expectedSource: structuredClone(source),
    expectedExecutionScopeKey: SCOPE_A,
    expectedTreeRevision: TREE,
    expectedTaskKey: TASK,
    expectedReportTaskId: REPORT_TASK_ID,
    expectedRequestCorrelationId: CORRELATION,
    expectedLogicalImplementationAttempt: 0,
    expectedAgentPolicyVersion: POLICY,
  };
  return { input, store };
}

export function makeExecutorBlockedInput(): {
  input: ValidateImplementationReportInput;
  store: Map<string, Uint8Array>;
  measurementBytes: Uint8Array;
  blockerBytes: Uint8Array;
} {
  const reportText = blockedImplementationReport();
  const reportBytes = new TextEncoder().encode(reportText);
  const blockerBytes = new TextEncoder().encode(
    JSON.stringify({ blocker: "executor" }),
  );
  const measurementBytes = new TextEncoder().encode(
    JSON.stringify({ measurement: true, tree: TREE }),
  );
  const report = binding("impl-exec-1", reportBytes);
  const blockerEvidence = binding("blocker-1", blockerBytes);
  const measurement = binding("measure-1", measurementBytes);
  const source: ImplementationSourceProvenance = {
    kind: "executor_blocked",
    blockerEvidence,
    externalBlockCodes: ["environment_unavailable"],
    workspaceMeasurement: {
      measurement,
      workspaceRef: { __brand: "WorkspaceRef", id: "ws-1" },
      treeRevision: TREE,
      executionScopeKey: SCOPE_A,
      taskKey: TASK,
      requestCorrelationId: CORRELATION,
      logicalImplementationAttempt: 0,
    },
  };
  const store = new Map<string, Uint8Array>([
    ["impl-exec-1", reportBytes],
    ["blocker-1", blockerBytes],
    ["measure-1", measurementBytes],
  ]);
  const input: ValidateImplementationReportInput = {
    candidate: {
      status: "blocked",
      report,
      executionScopeKey: SCOPE_A,
      sourceTaskKey: TASK,
      sourceRequestCorrelationId: CORRELATION,
      logicalImplementationAttempt: 0,
      policyVersion: brandCandidateAgentPolicyVersion(POLICY),
      source,
    },
    expectedSource: structuredClone(source),
    expectedExecutionScopeKey: SCOPE_A,
    expectedTreeRevision: TREE,
    expectedTaskKey: TASK,
    expectedReportTaskId: REPORT_TASK_ID,
    expectedRequestCorrelationId: CORRELATION,
    expectedLogicalImplementationAttempt: 0,
    expectedAgentPolicyVersion: POLICY,
  };
  return { input, store, measurementBytes, blockerBytes };
}

export function makeReviewSnapshotRef(
  impl: ArtifactBinding,
  opts?: {
    tree?: string;
    snapshotId?: string;
    scope?: typeof SCOPE_A;
    task?: string;
    correlation?: string;
    logicalAttempt?: number;
    contentDigest?: string;
    authorizationDigest?: string;
  },
): ReviewSnapshotRef {
  const tree = opts?.tree ?? TREE;
  const contentDigest = decodeSnapshotContentDigest(
    opts?.contentDigest ?? `sha256:${"c".repeat(64)}`,
  );
  const authorizationDigest = decodeAuthorizationDigest(
    opts?.authorizationDigest ?? `sha256:${"d".repeat(64)}`,
  );
  return {
    authorization: {
      schemaVersion: "review-snapshot-authorization/2",
      sourceRepositoryKey: "demo-repo",
      sourceBaseRevision: "a".repeat(40),
      snapshotId: opts?.snapshotId ?? "snap-1",
      objectRef: {
        objectId: "obj-1",
        treeRevision: tree,
        contentDigest,
      },
      sourceWorkspaceRef: { __brand: "WorkspaceRef", id: "ws-1" },
      sourceImplementationReport: impl,
      createdForExecutionScopeKey: opts?.scope ?? SCOPE_A,
      createdForTaskKey: opts?.task ?? TASK,
      createdForRequestCorrelationId: opts?.correlation ?? CORRELATION,
      createdForLogicalReviewAttempt: opts?.logicalAttempt ?? 0,
    },
    authorizationDigest,
  };
}

export function blockedReviewResult(taskId = REPORT_TASK_ID): string {
  return JSON.stringify({
    schema_version: "1.0.0",
    task_id: taskId,
    policy_version: POLICY,
    verdict: "blocked",
    summary: "TA006 blocked review fixture.",
    findings: [],
    scope_violations: [],
    commands_reviewed: [
      {
        command: "docker info",
        status: "not_run",
        required: true,
        exit_code: null,
        output_ref: null,
        notes: "Docker Engine unavailable",
      },
    ],
    residual_risks: [],
    external_blockers: [
      {
        description: "Docker Engine unavailable",
        category: "environment",
        rule_id: "RV-CORE-010",
      },
    ],
  });
}

export function makeReviewInput(opts?: {
  reviewText?: string;
  implBytes?: string;
  evidenceDigest?: string;
  scope?: typeof SCOPE_A;
  expectedScope?: typeof SCOPE_A;
  tree?: string;
  expectedTree?: string;
  task?: string;
  reportTaskId?: typeof REPORT_TASK_ID;
  correlation?: string;
  logicalAttempt?: number;
  renderAttempt?: number;
  policy?: string;
  implRef?: string;
  reviewRef?: string;
  expectedImplRef?: string;
  expectedImplDigestFrom?: string;
  expectedExternalBlockCodes?: ValidateReviewResultInput["expectedExternalBlockCodes"];
}): {
  input: ValidateReviewResultInput;
  store: Map<string, Uint8Array>;
  reviewBytes: Uint8Array;
  implBinding: ArtifactBinding;
} {
  const reportTaskId = opts?.reportTaskId ?? REPORT_TASK_ID;
  const reviewText = opts?.reviewText ?? acceptedReviewResult(reportTaskId);
  const implText = opts?.implBytes ?? completedImplementationReport(reportTaskId);
  const reviewBytes = new TextEncoder().encode(reviewText);
  const implBytes = new TextEncoder().encode(implText);
  const implRef = opts?.implRef ?? "impl-report-1";
  const reviewRef = opts?.reviewRef ?? "review-1";
  const implBinding = binding(implRef, implBytes);
  const reviewBinding = binding(reviewRef, reviewBytes);
  const evidenceDigest = decodeEvidenceSetDigest(
    opts?.evidenceDigest ?? `sha256:${"e".repeat(64)}`,
  );
  const tree = opts?.tree ?? TREE;
  const expectedTree = opts?.expectedTree ?? tree;
  const scope = opts?.scope ?? SCOPE_A;
  const expectedScope = opts?.expectedScope ?? scope;
  const task = opts?.task ?? TASK;
  const correlation = opts?.correlation ?? CORRELATION;
  const logicalAttempt = opts?.logicalAttempt ?? 0;
  const snapshot = makeReviewSnapshotRef(implBinding, {
    tree,
    scope,
    task,
    correlation,
    logicalAttempt,
  });
  const expectedImpl =
    opts?.expectedImplRef !== undefined || opts?.expectedImplDigestFrom !== undefined
      ? {
          ref: (opts.expectedImplRef ?? implRef) as ArtifactBinding["ref"],
          digest:
            opts.expectedImplDigestFrom !== undefined
              ? digestOf(opts.expectedImplDigestFrom)
              : implBinding.digest,
        }
      : implBinding;

  const store = new Map<string, Uint8Array>([
    [implRef, implBytes],
    [reviewRef, reviewBytes],
  ]);

  const input: ValidateReviewResultInput = {
    candidate: {
      review: reviewBinding,
      reviewSnapshotRef: structuredClone(snapshot),
      sourceImplementationReport: implBinding,
      reviewedEvidenceSetDigest: evidenceDigest,
      sourceExecutionScopeKey: scope,
      expectedTreeRevision: tree,
      observedSnapshotTreeRevision: tree,
      snapshotContentDigest: snapshot.authorization.objectRef.contentDigest,
      snapshotAuthorizationDigest: snapshot.authorizationDigest,
      sourceTaskKey: task,
      sourceRequestCorrelationId: correlation,
      logicalReviewAttempt: logicalAttempt,
      renderAttempt: opts?.renderAttempt ?? 0,
    },
    expectedImplementationReport: expectedImpl,
    expectedEvidenceSetDigest: evidenceDigest,
    expectedReviewSnapshotRef: structuredClone(snapshot),
    expectedExecutionScopeKey: expectedScope,
    expectedTreeRevision: expectedTree,
    expectedPolicyVersion: opts?.policy ?? POLICY,
    expectedTaskKey: task,
    expectedReportTaskId: reportTaskId,
    expectedRequestCorrelationId: correlation,
    expectedLogicalReviewAttempt: logicalAttempt,
    expectedRenderAttempt: opts?.renderAttempt ?? 0,
    ...(opts?.expectedExternalBlockCodes !== undefined
      ? { expectedExternalBlockCodes: opts.expectedExternalBlockCodes }
      : {}),
  };
  return { input, store, reviewBytes, implBinding };
}

/** Deterministic hex helper for tests that need distinct digests. */
export function sha256Hex(text: string): string {
  return createHash("sha256").update(text).digest("hex");
}

/** CLI artifact-map entry list from an in-memory store. */
export function artifactMapEntries(
  store: Map<string, Uint8Array>,
): Array<{ ref: string; path: string }> {
  return [...store.keys()].map((ref) => ({ ref, path: `${ref}.bin` }));
}
