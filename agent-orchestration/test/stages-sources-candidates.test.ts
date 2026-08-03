import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { DecodeError } from "../src/decode/errors.js";
import { decodeExecutionStageResult } from "../src/decode/stages.js";
import { decodeImplementationSourceProvenance } from "../src/decode/sources.js";
import { decodeImplementationReportCandidateEnvelope } from "../src/decode/candidates.js";

const DIGEST =
  "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const DIGEST2 =
  "sha256:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";
const SCOPE = "Z2OT4FIFNI6BT32V7AS5BSOR7DSLCBWCIB4EMBFPEK55L5LGIAMQ";
const TREE = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

function binding(ref: string, digest = DIGEST) {
  return { ref, digest };
}

describe("ExecutionStageResult decoding", () => {
  it("accepts draft_ready", () => {
    const result = decodeExecutionStageResult({
      kind: "draft_ready",
      executionDraft: binding("draft-1"),
      workspaceChange: binding("change-1", DIGEST2),
    });
    assert.equal(result.kind, "draft_ready");
  });

  it("accepts blocked with canonical codes", () => {
    const result = decodeExecutionStageResult({
      kind: "blocked",
      blockerEvidence: binding("blocker-1"),
      externalBlockCodes: ["environment_unavailable", "external_prerequisite"],
    });
    assert.equal(result.kind, "blocked");
  });

  it("rejects executor revision field", () => {
    assert.throws(
      () =>
        decodeExecutionStageResult({
          kind: "blocked",
          blockerEvidence: binding("blocker-1"),
          externalBlockCodes: ["external_prerequisite"],
          treeRevision: TREE,
        }),
      DecodeError,
    );
  });

  it("rejects empty externalBlockCodes", () => {
    assert.throws(
      () =>
        decodeExecutionStageResult({
          kind: "blocked",
          blockerEvidence: binding("blocker-1"),
          externalBlockCodes: [],
        }),
      DecodeError,
    );
  });

  it("rejects duplicate codes", () => {
    assert.throws(
      () =>
        decodeExecutionStageResult({
          kind: "blocked",
          blockerEvidence: binding("blocker-1"),
          externalBlockCodes: [
            "external_prerequisite",
            "external_prerequisite",
          ],
        }),
      DecodeError,
    );
  });

  it("rejects unknown code", () => {
    assert.throws(
      () =>
        decodeExecutionStageResult({
          kind: "blocked",
          blockerEvidence: binding("blocker-1"),
          externalBlockCodes: ["not_a_real_code"],
        }),
      DecodeError,
    );
  });

  it("rejects non-canonical code order", () => {
    assert.throws(
      () =>
        decodeExecutionStageResult({
          kind: "blocked",
          blockerEvidence: binding("blocker-1"),
          externalBlockCodes: ["normative_conflict", "external_prerequisite"],
        }),
      DecodeError,
    );
  });
});

describe("implementation source decoding", () => {
  it("accepts passed validation without codes", () => {
    const source = decodeImplementationSourceProvenance({
      kind: "validation",
      validationKind: "passed",
      validationResult: binding("val-1"),
      treeRevision: TREE,
    });
    assert.equal(source.kind, "validation");
    if (source.kind === "validation") {
      assert.equal(source.validationKind, "passed");
    }
  });

  it("rejects passed validation with codes", () => {
    assert.throws(
      () =>
        decodeImplementationSourceProvenance({
          kind: "validation",
          validationKind: "passed",
          validationResult: binding("val-1"),
          treeRevision: TREE,
          externalBlockCodes: ["external_prerequisite"],
        }),
      DecodeError,
    );
  });

  it("accepts blocked external validation", () => {
    const source = decodeImplementationSourceProvenance({
      kind: "validation",
      validationKind: "blocked_external",
      validationResult: binding("val-1"),
      treeRevision: TREE,
      externalBlockCodes: ["environment_unavailable"],
    });
    assert.equal(source.kind, "validation");
  });

  it("accepts executor blocked", () => {
    const source = decodeImplementationSourceProvenance({
      kind: "executor_blocked",
      blockerEvidence: binding("blocker-1"),
      externalBlockCodes: ["normative_conflict"],
      workspaceMeasurement: {
        measurement: binding("meas-1", DIGEST2),
        workspaceRef: { id: "ws-1" },
        treeRevision: TREE,
        executionScopeKey: SCOPE,
        taskKey: "demo-task",
        requestCorrelationId: "01234567-89ab-4cde-8901-23456789abcd",
        logicalImplementationAttempt: 0,
      },
    });
    assert.equal(source.kind, "executor_blocked");
  });
});

describe("candidate envelope decoding", () => {
  const passedSource = {
    kind: "validation",
    validationKind: "passed",
    validationResult: binding("val-1"),
    treeRevision: TREE,
  };
  const blockedSource = {
    kind: "validation",
    validationKind: "blocked_external",
    validationResult: binding("val-1"),
    treeRevision: TREE,
    externalBlockCodes: ["external_prerequisite"],
  };

  it("accepts completed with passed source", () => {
    const envelope = decodeImplementationReportCandidateEnvelope({
      status: "completed",
      report: binding("report-1"),
      executionScopeKey: SCOPE,
      sourceTaskKey: "demo-task",
      sourceRequestCorrelationId: "01234567-89ab-4cde-8901-23456789abcd",
      logicalImplementationAttempt: 0,
      policyVersion: "1.0.0",
      source: passedSource,
    });
    assert.equal(envelope.status, "completed");
    assert.equal(envelope.policyVersion, "1.0.0");
  });

  it("rejects completed candidate with blocked source", () => {
    assert.throws(
      () =>
        decodeImplementationReportCandidateEnvelope({
          status: "completed",
          report: binding("report-1"),
          executionScopeKey: SCOPE,
          sourceTaskKey: "demo-task",
          sourceRequestCorrelationId: "01234567-89ab-4cde-8901-23456789abcd",
          logicalImplementationAttempt: 0,
          policyVersion: "1.0.0",
          source: blockedSource,
        }),
      DecodeError,
    );
  });

  it("rejects blocked candidate with passed source", () => {
    assert.throws(
      () =>
        decodeImplementationReportCandidateEnvelope({
          status: "blocked",
          report: binding("report-1"),
          executionScopeKey: SCOPE,
          sourceTaskKey: "demo-task",
          sourceRequestCorrelationId: "01234567-89ab-4cde-8901-23456789abcd",
          logicalImplementationAttempt: 0,
          policyVersion: "1.0.0",
          source: passedSource,
        }),
      DecodeError,
    );
  });

  it("accepts blocked candidate with blocked-external source", () => {
    const envelope = decodeImplementationReportCandidateEnvelope({
      status: "blocked",
      report: binding("report-1"),
      executionScopeKey: SCOPE,
      sourceTaskKey: "demo-task",
      sourceRequestCorrelationId: "01234567-89ab-4cde-8901-23456789abcd",
      logicalImplementationAttempt: 0,
      policyVersion: "1.0.0",
      source: blockedSource,
    });
    assert.equal(envelope.status, "blocked");
  });

  it("decodes non-supported SemVer candidate policyVersion (mismatch deferred to validate)", () => {
    const envelope = decodeImplementationReportCandidateEnvelope({
      status: "completed",
      report: binding("report-1"),
      executionScopeKey: SCOPE,
      sourceTaskKey: "demo-task",
      sourceRequestCorrelationId: "01234567-89ab-4cde-8901-23456789abcd",
      logicalImplementationAttempt: 0,
      policyVersion: "9.9.9",
      source: passedSource,
    });
    assert.equal(envelope.policyVersion, "9.9.9");
  });

  it("rejects non-SemVer candidate policyVersion at decode", () => {
    assert.throws(
      () =>
        decodeImplementationReportCandidateEnvelope({
          status: "completed",
          report: binding("report-1"),
          executionScopeKey: SCOPE,
          sourceTaskKey: "demo-task",
          sourceRequestCorrelationId: "01234567-89ab-4cde-8901-23456789abcd",
          logicalImplementationAttempt: 0,
          policyVersion: "not-a-version",
          source: passedSource,
        }),
      DecodeError,
    );
  });
});
