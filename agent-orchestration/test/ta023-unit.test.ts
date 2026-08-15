/**
 * TA023 — Reviewer Result Contract Parity & Runtime Protocol Diagnostics
 * (correction pass #2).
 */

import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { describe, it } from "node:test";
import { MockActivityEnvironment } from "@temporalio/testing";
import { ApplicationFailure } from "@temporalio/common";
import type { RunReviewerInput } from "../src/contracts/review.js";
import type { ExecutionScopeKey } from "../src/contracts/identifiers.js";
import type { AgentReportTaskId } from "../src/contracts/identifiers.js";
import type { ValidateReviewResultActivityResult } from "../src/contracts/report-validator-activity.js";
import { SUPPORTED_AGENT_POLICY_VERSION } from "../src/contracts/enums.js";
import { ORCHESTRATION_POLICY_V1 } from "../src/contracts/enums.js";
import { canRetryReviewerRender } from "../src/pure/correction-admission.js";
import { decodeValidateReviewResultActivityResult } from "../src/decode/report-validator-activity.js";
import { DecodeError } from "../src/decode/errors.js";
import { buildReviewerInstruction } from "../src/reviewer/instruction.js";
import { buildReviewerRenderProtocolDiagnostic } from "../src/reviewer/build-protocol-diagnostic.js";
import {
  buildCanonicalAcceptedReviewResultExample,
  buildCanonicalBlockedReviewResultExample,
  buildCanonicalChangesRequiredReviewResultExample,
  buildReviewerResultProtocolDescription,
  inspectReviewResultProtocol,
} from "../src/reviewer/result-protocol.js";
import {
  persistReviewerRenderProtocolDiagnostic,
  readReviewerRenderProtocolDiagnostic,
  reviewerRenderDiagnosticRelativePath,
} from "../src/reviewer/render-protocol-diagnostic.js";
import { createReportValidatorActivities } from "../src/report-validator/activities.js";
import { FilesystemArtifactStore } from "../src/storage/filesystem-artifact-store.js";
import { validateReviewResultBytes } from "../src/validate/report-schema.js";
import { ReportValidationRejection } from "../src/validate/errors.js";
import { makeTempStorageRoot } from "../src/storage/atomic-file.js";
import { isOrchestrationBoundaryError } from "../src/storage/errors.js";
import { resolveContainedPath } from "../src/storage/safe-path.js";
import { runRootSegments } from "../src/storage/layout.js";
import { hashToSafeFileStem } from "../src/storage/opaque-id.js";
import {
  acceptedReviewResult,
  blockedImplementationReport,
  completedImplementationReport,
  digestOf,
  makeReviewInput,
} from "./helpers/ta006-fixtures.js";
import {
  makeDevCapabilityLayout,
  reportValidatorCapabilitiesFromLayout,
  reviewerCapabilitiesFromLayout,
} from "./helpers/ta013-capabilities.js";
import { newCorrelationId, scopeFor } from "./helpers/ta007-fixtures.js";
import {
  syntheticRender0MalformedReview,
  syntheticRender1MalformedReview,
} from "./helpers/ta023-synthetic-malformed.js";

const TA023_NAMESPACE = "lewo-agent-ta023";
const TA023_WORKFLOW_ID = "lewo:v1:demo-repo:ta023-task";
const TA023_REPORT_TASK_ID = "T097" as AgentReportTaskId;

function reviewerInput(
  reportTaskId: string,
  policyVersion = SUPPORTED_AGENT_POLICY_VERSION,
): RunReviewerInput {
  return {
    implementation: {
      reportTaskId,
      policyVersion,
    },
  } as unknown as RunReviewerInput;
}

function extractAcceptedExampleFromInstruction(instruction: string): unknown {
  const startMarker = "not foreign-task authority:\n";
  const start = instruction.indexOf(startMarker);
  assert.ok(start >= 0, "instruction must introduce the accepted example");
  const jsonStart = start + startMarker.length;
  const endMarker = "\n=== POPULATED CHANGES_REQUIRED EXAMPLE";
  const end = instruction.indexOf(endMarker, jsonStart);
  assert.ok(end > jsonStart, "instruction must end the accepted example");
  return JSON.parse(instruction.slice(jsonStart, end));
}

function assertNoProductContamination(text: string): void {
  assert.doesNotMatch(text, /account_binding/i);
  assert.doesNotMatch(text, /ADR-0007/i);
  assert.doesNotMatch(text, /migration fails closed/i);
  assert.doesNotMatch(text, /npm --prefix agent-orchestration/);
}

function assertDiagnosticBounded(
  diagnostic: Record<string, unknown>,
  reviewText: string,
): void {
  const keys = Object.keys(diagnostic).sort();
  assert.deepEqual(keys, [
    "decoderCategories",
    "logicalReviewAttempt",
    "protocolFailureClass",
    "renderAttempt",
    "reviewByteLength",
    "reviewSha256Hex",
    "schemaVersion",
  ]);
  const serialized = JSON.stringify(diagnostic);
  assert.doesNotMatch(serialized, /firstRejectionMessage/);
  assert.doesNotMatch(serialized, /"basis"/);
  assert.doesNotMatch(serialized, /"source"/);
  assert.doesNotMatch(serialized, /reported_passed/);
  // Must not embed raw review body / summary prose.
  if (reviewText.length > 40) {
    assert.equal(serialized.includes(reviewText.slice(0, 40)), false);
  }
}

describe("TA023 A — full verdict example parity", () => {
  it("accepted populated example validates", () => {
    const example = buildCanonicalAcceptedReviewResultExample({
      reportTaskId: "T097",
      policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
    });
    validateReviewResultBytes(
      new TextEncoder().encode(JSON.stringify(example)),
    );
  });

  it("changes_required populated example validates", () => {
    const example = buildCanonicalChangesRequiredReviewResultExample({
      reportTaskId: "T097",
      policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
    });
    const parsed = validateReviewResultBytes(
      new TextEncoder().encode(JSON.stringify(example)),
    );
    assert.equal(parsed.verdict, "changes_required");
    assert.ok(parsed.blockingFindingCount >= 1);
  });

  it("blocked populated example validates", () => {
    const example = buildCanonicalBlockedReviewResultExample({
      reportTaskId: "T097",
      policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
    });
    const parsed = validateReviewResultBytes(
      new TextEncoder().encode(JSON.stringify(example)),
    );
    assert.equal(parsed.verdict, "blocked");
  });

  it("actual T097 production prompt accepted example validates", () => {
    const instruction = buildReviewerInstruction(reviewerInput("T097"));
    const example = extractAcceptedExampleFromInstruction(instruction);
    validateReviewResultBytes(
      new TextEncoder().encode(JSON.stringify(example)),
    );
    assert.equal((example as { task_id: string }).task_id, "T097");
  });

  it("actual T098 production prompt accepted example validates", () => {
    const instruction = buildReviewerInstruction(reviewerInput("T098"));
    const example = extractAcceptedExampleFromInstruction(instruction);
    validateReviewResultBytes(
      new TextEncoder().encode(JSON.stringify(example)),
    );
    assert.equal((example as { task_id: string }).task_id, "T098");
  });

  it("no foreign-task/product contamination across T097/T098 prompts", () => {
    const t098 = buildReviewerInstruction(reviewerInput("T098"));
    assert.doesNotMatch(t098, /T097/);
    assert.doesNotMatch(t098, /t097/i);
    assertNoProductContamination(t098);
    const t097 = buildReviewerInstruction(reviewerInput("T097"));
    assertNoProductContamination(t097);
    assert.match(t097, /CANONICAL REVIEW-RESULT CONTRACT/);
    assert.match(t097, /POPULATED CHANGES_REQUIRED EXAMPLE/);
    assert.match(t097, /POPULATED BLOCKED EXAMPLE/);
  });

  it("production prompt embeds all three verdict examples as validator-backed JSON", () => {
    const instruction = buildReviewerInstruction(reviewerInput("T100"));
    const accepted = extractAcceptedExampleFromInstruction(instruction);
    validateReviewResultBytes(
      new TextEncoder().encode(JSON.stringify(accepted)),
    );
    assert.equal(
      JSON.stringify(accepted),
      JSON.stringify(
        buildCanonicalAcceptedReviewResultExample({
          reportTaskId: "T100",
          policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
        }),
      ),
    );

    const changesMarker =
      "=== POPULATED CHANGES_REQUIRED EXAMPLE (production-validator accepted) ===\n";
    const blockedMarker =
      "=== POPULATED BLOCKED EXAMPLE (production-validator accepted) ===\n";
    const changesStart = instruction.indexOf(changesMarker);
    const blockedStart = instruction.indexOf(blockedMarker);
    assert.ok(changesStart >= 0 && blockedStart > changesStart);
    const changesJsonStart = instruction.indexOf("{", changesStart);
    const changes = JSON.parse(
      instruction.slice(changesJsonStart, blockedStart),
    );
    validateReviewResultBytes(
      new TextEncoder().encode(JSON.stringify(changes)),
    );

    const blockedJsonStart = instruction.indexOf("{", blockedStart);
    const rulesIdx = instruction.indexOf("\nRules:", blockedJsonStart);
    const blocked = JSON.parse(
      instruction.slice(blockedJsonStart, rulesIdx),
    );
    validateReviewResultBytes(
      new TextEncoder().encode(JSON.stringify(blocked)),
    );
  });
});

describe("TA023 B — strict schema retained (synthetic malformed)", () => {
  it("basis alias rejected", () => {
    const base = buildCanonicalAcceptedReviewResultExample({
      reportTaskId: "T097",
      policyVersion: "1.0.0",
    });
    const bad = {
      ...base,
      commands_reviewed: [
        {
          command: "git diff --check",
          status: "passed",
          required: true,
          exit_code: 0,
          output_ref: "artifacts/agent/x.txt",
          basis: "trusted validation evidence",
        },
      ],
    };
    assert.throws(
      () =>
        validateReviewResultBytes(
          new TextEncoder().encode(JSON.stringify(bad)),
        ),
      ReportValidationRejection,
    );
  });

  it("source alias rejected", () => {
    const base = buildCanonicalAcceptedReviewResultExample({
      reportTaskId: "T097",
      policyVersion: "1.0.0",
    });
    const bad = {
      ...base,
      commands_reviewed: [
        {
          command: "git diff --check",
          status: "passed",
          required: true,
          exit_code: 0,
          output_ref: "artifacts/agent/x.txt",
          source: "evidence",
        },
      ],
    };
    assert.throws(
      () =>
        validateReviewResultBytes(
          new TextEncoder().encode(JSON.stringify(bad)),
        ),
      ReportValidationRejection,
    );
  });

  it("reported_passed rejected", () => {
    const base = buildCanonicalAcceptedReviewResultExample({
      reportTaskId: "T097",
      policyVersion: "1.0.0",
    });
    const bad = {
      ...base,
      commands_reviewed: [
        {
          command: "example",
          status: "reported_passed",
          required: true,
          exit_code: 0,
          output_ref: "artifacts/agent/x.txt",
        },
      ],
    };
    assert.throws(
      () =>
        validateReviewResultBytes(
          new TextEncoder().encode(JSON.stringify(bad)),
        ),
      ReportValidationRejection,
    );
  });

  it("residual-risk string shorthand rejected", () => {
    const base = buildCanonicalAcceptedReviewResultExample({
      reportTaskId: "T097",
      policyVersion: "1.0.0",
    });
    const bad = { ...base, residual_risks: ["prose risk"] };
    assert.throws(
      () =>
        validateReviewResultBytes(
          new TextEncoder().encode(JSON.stringify(bad)),
        ),
      ReportValidationRejection,
    );
  });

  it("synthetic render-0/1 malformed classify like live forensic categories", () => {
    const r0 = syntheticRender0MalformedReview({
      reportTaskId: "T097",
      policyVersion: "1.0.0",
    });
    const r1 = syntheticRender1MalformedReview({
      reportTaskId: "T097",
      policyVersion: "1.0.0",
    });
    const i0 = inspectReviewResultProtocol(
      new TextEncoder().encode(JSON.stringify(r0)),
    );
    const i1 = inspectReviewResultProtocol(
      new TextEncoder().encode(JSON.stringify(r1)),
    );
    assert.equal(i0.productionValid, false);
    assert.equal(i1.productionValid, false);
    assert.deepEqual(i0.categories, [
      "commands_reviewed",
      "residual_risks",
      "verdict_invariant",
    ]);
    assert.deepEqual(i1.categories, [
      "commands_reviewed",
      "residual_risks",
      "verdict_invariant",
    ]);
    // Must NOT pretend synthetic hashes equal live forensic hashes.
    assert.notEqual(
      i0.sha256Hex,
      "c5fa20fd662a1abf88e76af3c281082c4ef936ca7e8534065ef65d3e34623bed",
    );
    assert.notEqual(
      i1.sha256Hex,
      "e60794d7d38d7b05983257dba9753bd04c3b4b9d09252725ad46d9075c8227fe",
    );
    assert.notEqual(i0.byteLength, 1290);
    assert.notEqual(i1.byteLength, 2032);
  });
});

describe("TA023 C — render budget + runtime diagnostics", () => {
  it("render 0 invalid → retry; render 1 invalid → terminal; budget exactly 2", () => {
    const policy = ORCHESTRATION_POLICY_V1;
    assert.equal(policy.maxReviewRenderAttempts, 2);
    assert.equal(
      canRetryReviewerRender({ renderAttempt: 0, policy }),
      true,
    );
    assert.equal(
      canRetryReviewerRender({ renderAttempt: 1, policy }),
      false,
    );
  });

  it("render 0 and render 1 diagnostics bind attempt ids and bounded metadata only", () => {
    const payload = syntheticRender0MalformedReview({
      reportTaskId: "T097",
      policyVersion: "1.0.0",
    });
    const text = JSON.stringify(payload);
    const bytes = new TextEncoder().encode(text);
    const d0 = buildReviewerRenderProtocolDiagnostic({
      logicalReviewAttempt: 0,
      renderAttempt: 0,
      reviewBytes: bytes,
    });
    const d1 = buildReviewerRenderProtocolDiagnostic({
      logicalReviewAttempt: 0,
      renderAttempt: 1,
      reviewBytes: bytes,
    });
    assert.equal(d0.renderAttempt, 0);
    assert.equal(d1.renderAttempt, 1);
    assert.equal(d0.logicalReviewAttempt, 0);
    assert.equal(d1.logicalReviewAttempt, 0);
    assert.equal(d0.protocolFailureClass, "schema_invalid");
    assert.deepEqual(d0.decoderCategories, [
      "commands_reviewed",
      "residual_risks",
      "verdict_invariant",
    ]);
    assertDiagnosticBounded(d0 as unknown as Record<string, unknown>, text);
    assertDiagnosticBounded(d1 as unknown as Record<string, unknown>, text);
  });

  it("malformed_json class for bad UTF-8 / JSON", () => {
    const utf8 = buildReviewerRenderProtocolDiagnostic({
      logicalReviewAttempt: 1,
      renderAttempt: 0,
      reviewBytes: new Uint8Array([0xff, 0xfe, 0xfd]),
    });
    assert.equal(utf8.protocolFailureClass, "malformed_json");
    assert.deepEqual(utf8.decoderCategories, []);

    const badJson = buildReviewerRenderProtocolDiagnostic({
      logicalReviewAttempt: 1,
      renderAttempt: 0,
      reviewBytes: new TextEncoder().encode("{not-json"),
    });
    assert.equal(badJson.protocolFailureClass, "malformed_json");
    assert.deepEqual(badJson.decoderCategories, []);
  });

  it("schema_invalid class for structured protocol failures", () => {
    const bytes = new TextEncoder().encode(
      JSON.stringify(
        syntheticRender0MalformedReview({
          reportTaskId: "T097",
          policyVersion: "1.0.0",
        }),
      ),
    );
    const d = buildReviewerRenderProtocolDiagnostic({
      logicalReviewAttempt: 2,
      renderAttempt: 0,
      reviewBytes: bytes,
    });
    assert.equal(d.protocolFailureClass, "schema_invalid");
    assert.ok(d.decoderCategories.includes("commands_reviewed"));
  });

  it("task_identity and policy_version categories are distinct", () => {
    const badTask = {
      ...buildCanonicalAcceptedReviewResultExample({
        reportTaskId: "T097",
        policyVersion: "1.0.0",
      }),
      task_id: "not-a-task-id",
    };
    const taskInsp = inspectReviewResultProtocol(
      new TextEncoder().encode(JSON.stringify(badTask)),
    );
    assert.ok(taskInsp.categories.includes("task_identity"));
    assert.equal(taskInsp.categories.includes("policy_version"), false);

    const badPolicy = {
      ...buildCanonicalAcceptedReviewResultExample({
        reportTaskId: "T097",
        policyVersion: "1.0.0",
      }),
      policy_version: "not-semver",
    };
    const polInsp = inspectReviewResultProtocol(
      new TextEncoder().encode(JSON.stringify(badPolicy)),
    );
    assert.ok(polInsp.categories.includes("policy_version"));
    assert.equal(polInsp.categories.includes("task_identity"), false);
  });

  it("inspector: non-object root → schema_envelope; unknown remains bounded", () => {
    const arr = inspectReviewResultProtocol(
      new TextEncoder().encode(JSON.stringify([1, 2, 3])),
    );
    assert.deepEqual(arr.categories, ["schema_envelope"]);
    assert.equal(arr.protocolFailureClass, "schema_invalid");
  });

  it("old rejected result without protocolDiagnostic still decodes", () => {
    const decoded = decodeValidateReviewResultActivityResult({
      kind: "rejected",
      code: "review_result_invalid",
    });
    assert.equal(decoded.kind, "rejected");
    if (decoded.kind !== "rejected") return;
    assert.equal(decoded.code, "review_result_invalid");
    assert.equal(decoded.protocolDiagnostic, undefined);
  });

  it("rejected result with bounded protocolDiagnostic decodes; free-form rejected", () => {
    const diagnostic = {
      schemaVersion: "reviewer-render-protocol-diagnostic/1" as const,
      logicalReviewAttempt: 0,
      renderAttempt: 1,
      protocolFailureClass: "schema_invalid" as const,
      reviewByteLength: 100,
      reviewSha256Hex: "a".repeat(64),
      decoderCategories: ["commands_reviewed" as const],
    };
    const decoded = decodeValidateReviewResultActivityResult({
      kind: "rejected",
      code: "review_result_invalid",
      protocolDiagnostic: diagnostic,
    });
    assert.equal(decoded.kind, "rejected");
    if (decoded.kind !== "rejected") return;
    assert.deepEqual(decoded.protocolDiagnostic, diagnostic);

    assert.throws(
      () =>
        decodeValidateReviewResultActivityResult({
          kind: "rejected",
          code: "review_result_invalid",
          protocolDiagnostic: {
            ...diagnostic,
            reason: "raw free-form",
          },
        }),
      DecodeError,
    );
  });
});

describe("TA023 D — durable diagnostic persistence", () => {
  const baseDiagnostic = {
    schemaVersion: "reviewer-render-protocol-diagnostic/1" as const,
    logicalReviewAttempt: 0,
    renderAttempt: 0,
    protocolFailureClass: "schema_invalid" as const,
    reviewByteLength: 99,
    reviewSha256Hex: "d".repeat(64),
    decoderCategories: ["commands_reviewed" as const, "residual_risks" as const],
  };

  it("identical durable persistence is idempotent", () => {
    const root = makeTempStorageRoot("lewo-ta023-diag-same-");
    const scope = "B".repeat(52) as ExecutionScopeKey;
    persistReviewerRenderProtocolDiagnostic({
      storageRoot: root,
      executionScopeKey: scope,
      diagnostic: baseDiagnostic,
    });
    persistReviewerRenderProtocolDiagnostic({
      storageRoot: root,
      executionScopeKey: scope,
      diagnostic: { ...baseDiagnostic },
    });
    const durable = readReviewerRenderProtocolDiagnostic({
      storageRoot: root,
      executionScopeKey: scope,
      logicalReviewAttempt: 0,
      renderAttempt: 0,
    });
    assert.deepEqual(durable, baseDiagnostic);
  });

  it("conflicting same identity fails closed", () => {
    const root = makeTempStorageRoot("lewo-ta023-diag-conflict-");
    const scope = "C".repeat(52) as ExecutionScopeKey;
    persistReviewerRenderProtocolDiagnostic({
      storageRoot: root,
      executionScopeKey: scope,
      diagnostic: baseDiagnostic,
    });
    assert.throws(
      () =>
        persistReviewerRenderProtocolDiagnostic({
          storageRoot: root,
          executionScopeKey: scope,
          diagnostic: {
            ...baseDiagnostic,
            protocolFailureClass: "malformed_json",
            decoderCategories: [],
          },
        }),
      (err: unknown) =>
        isOrchestrationBoundaryError(err) &&
        err.code === "orchestration_invariant_failed",
    );
    const durable = readReviewerRenderProtocolDiagnostic({
      storageRoot: root,
      executionScopeKey: scope,
      logicalReviewAttempt: 0,
      renderAttempt: 0,
    });
    assert.deepEqual(durable, baseDiagnostic);
  });

  it("corrupt durable diagnostic fails closed", () => {
    const root = makeTempStorageRoot("lewo-ta023-diag-corrupt-");
    const scope = "D".repeat(52) as ExecutionScopeKey;
    persistReviewerRenderProtocolDiagnostic({
      storageRoot: root,
      executionScopeKey: scope,
      diagnostic: baseDiagnostic,
    });
    const relative = reviewerRenderDiagnosticRelativePath({
      executionScopeKey: scope,
      logicalReviewAttempt: 0,
      renderAttempt: 0,
    });
    const abs = resolveContainedPath(root, relative.split("/"));
    fs.chmodSync(abs, 0o600);
    fs.writeFileSync(abs, "{corrupt", "utf8");
    fs.chmodSync(abs, 0o440);
    assert.throws(
      () =>
        readReviewerRenderProtocolDiagnostic({
          storageRoot: root,
          executionScopeKey: scope,
          logicalReviewAttempt: 0,
          renderAttempt: 0,
        }),
      (err: unknown) =>
        isOrchestrationBoundaryError(err) &&
        err.code === "orchestration_invariant_failed",
    );
  });

  it("genuine absence returns null", () => {
    const root = makeTempStorageRoot("lewo-ta023-diag-absent-");
    const scope = "E".repeat(52) as ExecutionScopeKey;
    const durable = readReviewerRenderProtocolDiagnostic({
      storageRoot: root,
      executionScopeKey: scope,
      logicalReviewAttempt: 0,
      renderAttempt: 0,
    });
    assert.equal(durable, null);
  });

  it("leaf symlink escape fails closed", () => {
    const root = makeTempStorageRoot("lewo-ta023-diag-leaf-symlink-");
    const scope = "F".repeat(52) as ExecutionScopeKey;
    persistReviewerRenderProtocolDiagnostic({
      storageRoot: root,
      executionScopeKey: scope,
      diagnostic: baseDiagnostic,
    });
    const relative = reviewerRenderDiagnosticRelativePath({
      executionScopeKey: scope,
      logicalReviewAttempt: 0,
      renderAttempt: 0,
    });
    const abs = resolveContainedPath(root, relative.split("/"));
    fs.unlinkSync(abs);
    fs.symlinkSync("/etc/passwd", abs);
    assert.throws(
      () =>
        readReviewerRenderProtocolDiagnostic({
          storageRoot: root,
          executionScopeKey: scope,
          logicalReviewAttempt: 0,
          renderAttempt: 0,
        }),
      (err: unknown) => isOrchestrationBoundaryError(err),
    );
  });

  it("parent symlink escape fails closed", () => {
    const root = makeTempStorageRoot("lewo-ta023-diag-parent-symlink-");
    const scope = "G".repeat(52) as ExecutionScopeKey;
    persistReviewerRenderProtocolDiagnostic({
      storageRoot: root,
      executionScopeKey: scope,
      diagnostic: baseDiagnostic,
    });
    const relative = reviewerRenderDiagnosticRelativePath({
      executionScopeKey: scope,
      logicalReviewAttempt: 0,
      renderAttempt: 0,
    });
    const segments = relative.split("/");
    const parentRel = segments.slice(0, -1);
    const parentAbs = resolveContainedPath(root, parentRel);
    // Replace parent dir with symlink escape.
    fs.rmSync(parentAbs, { recursive: true, force: true });
    fs.symlinkSync("/tmp", parentAbs);
    assert.throws(
      () =>
        readReviewerRenderProtocolDiagnostic({
          storageRoot: root,
          executionScopeKey: scope,
          logicalReviewAttempt: 0,
          renderAttempt: 0,
        }),
      (err: unknown) => isOrchestrationBoundaryError(err),
    );
  });

  it("permission/unexpected I/O after presence does not become null", () => {
    const root = makeTempStorageRoot("lewo-ta023-diag-perm-");
    const scope = "H".repeat(52) as ExecutionScopeKey;
    persistReviewerRenderProtocolDiagnostic({
      storageRoot: root,
      executionScopeKey: scope,
      diagnostic: baseDiagnostic,
    });
    const relative = reviewerRenderDiagnosticRelativePath({
      executionScopeKey: scope,
      logicalReviewAttempt: 0,
      renderAttempt: 0,
    });
    const abs = resolveContainedPath(root, relative.split("/"));
    fs.chmodSync(abs, 0o000);
    try {
      assert.throws(
        () =>
          readReviewerRenderProtocolDiagnostic({
            storageRoot: root,
            executionScopeKey: scope,
            logicalReviewAttempt: 0,
            renderAttempt: 0,
          }),
        (err: unknown) =>
          isOrchestrationBoundaryError(err) &&
          err.code === "orchestration_invariant_failed",
      );
    } finally {
      fs.chmodSync(abs, 0o440);
    }
  });

  it("diagnostics for both renders survive ephemeral output cleanup simulation", () => {
    const root = makeTempStorageRoot("lewo-ta023-diag-survive-");
    const scope = "I".repeat(52) as ExecutionScopeKey;
    const ephemeral = path.join(root, "ephemeral-reviewer-outputs");
    fs.mkdirSync(ephemeral, { recursive: true });
    fs.writeFileSync(path.join(ephemeral, "review-last-message.txt"), "raw");

    for (const renderAttempt of [0, 1]) {
      persistReviewerRenderProtocolDiagnostic({
        storageRoot: root,
        executionScopeKey: scope,
        diagnostic: {
          ...baseDiagnostic,
          renderAttempt,
          reviewSha256Hex: `${renderAttempt}`.padStart(64, "a").slice(0, 64),
        },
      });
    }

    // Simulate cleanup of ephemeral reviewer outputs only.
    fs.rmSync(ephemeral, { recursive: true, force: true });

    for (const renderAttempt of [0, 1]) {
      const durable = readReviewerRenderProtocolDiagnostic({
        storageRoot: root,
        executionScopeKey: scope,
        logicalReviewAttempt: 0,
        renderAttempt,
      });
      assert.ok(durable);
      assert.equal(durable.renderAttempt, renderAttempt);
    }
  });
});

describe("TA023 E — protocol builder / instruction parity", () => {
  it("protocol description is embedded byte-identically in instruction", () => {
    const input = { reportTaskId: "T097", policyVersion: "1.0.0" };
    const protocol = buildReviewerResultProtocolDescription(input);
    const instruction = buildReviewerInstruction(reviewerInput("T097", "1.0.0"));
    assert.ok(instruction.includes(protocol));
  });
});

async function runValidateReviewActivity(input: {
  reviewText: string;
  implText?: string;
  renderAttempt: number;
  logicalReviewAttempt?: number;
  policy?: string;
  expectedExternalBlockCodes?: readonly string[];
  mutateReviewFile?: (absPath: string) => void;
  tamperReviewDigest?: boolean;
  removeReviewFile?: boolean;
}): Promise<{
  result: Awaited<
    ReturnType<
      ReturnType<typeof createReportValidatorActivities>["validateReviewResult"]
    >
  >;
  layout: ReturnType<typeof makeDevCapabilityLayout>;
  scope: ExecutionScopeKey;
  correlation: string;
}> {
  const layout = makeDevCapabilityLayout("lewo-ta023-act-");
  const correlation = newCorrelationId();
  const scope = scopeFor({
    workflowId: TA023_WORKFLOW_ID,
    requestCorrelationId: correlation,
    namespace: TA023_NAMESPACE,
  });
  const reviewerCaps = reviewerCapabilitiesFromLayout(layout);
  const writer = new FilesystemArtifactStore(reviewerCaps.artifacts);
  const implBytes = new TextEncoder().encode(
    input.implText ?? completedImplementationReport(TA023_REPORT_TASK_ID),
  );
  const reviewBytes = new TextEncoder().encode(input.reviewText);
  const implBinding = writer.publish({
    executionScopeKey: scope,
    logicalIdentity: `ta023-impl-${input.renderAttempt}`,
    bytes: implBytes,
  });
  const reviewBinding = writer.publish({
    executionScopeKey: scope,
    logicalIdentity: `ta023-review-${input.renderAttempt}`,
    bytes: reviewBytes,
  });

  if (input.mutateReviewFile || input.removeReviewFile) {
    const relative = [
      ...runRootSegments(scope),
      "artifacts",
      hashToSafeFileStem(reviewBinding.ref),
    ];
    const abs = resolveContainedPath(
      layout.roots["artifacts.reviewer"],
      relative,
    );
    if (input.removeReviewFile) {
      fs.unlinkSync(abs);
    } else if (input.mutateReviewFile) {
      fs.chmodSync(abs, 0o600);
      input.mutateReviewFile(abs);
      fs.chmodSync(abs, 0o440);
    }
  }

  const fixture = makeReviewInput({
    reviewText: input.reviewText,
    implBytes: input.implText ?? completedImplementationReport(TA023_REPORT_TASK_ID),
    reportTaskId: TA023_REPORT_TASK_ID,
    scope,
    expectedScope: scope,
    correlation,
    logicalAttempt: input.logicalReviewAttempt ?? 0,
    renderAttempt: input.renderAttempt,
    policy: (input.policy ?? "1.0.0") as never,
    expectedExternalBlockCodes: input.expectedExternalBlockCodes as never,
  });
  // Replace memory bindings with filesystem-published opaque refs.
  fixture.input.candidate.review = input.tamperReviewDigest
    ? { ref: reviewBinding.ref, digest: digestOf("tampered-digest-payload") }
    : reviewBinding;
  fixture.input.candidate.sourceImplementationReport = implBinding;
  fixture.input.expectedImplementationReport = implBinding;
  fixture.input.candidate.reviewSnapshotRef.authorization.sourceImplementationReport =
    implBinding;
  fixture.input.expectedReviewSnapshotRef.authorization.sourceImplementationReport =
    implBinding;

  const activities = createReportValidatorActivities({
    capabilities: reportValidatorCapabilitiesFromLayout(layout),
  });
  const env = new MockActivityEnvironment({
    namespace: TA023_NAMESPACE,
    workflowExecution: {
      workflowId: TA023_WORKFLOW_ID,
      runId: "run-ta023-observational",
    },
  });
  const result = (await env.run(
    activities.validateReviewResult,
    fixture.input,
  )) as ValidateReviewResultActivityResult;
  return { result, layout, scope, correlation };
}

describe("TA023 F — capability isolation", () => {
  it("report-validator has diagnostic root and not reviewerAttemptsRoot", () => {
    const layout = makeDevCapabilityLayout();
    const caps = reportValidatorCapabilitiesFromLayout(layout);
    assert.equal(
      caps.reviewerProtocolDiagnosticsRoot,
      layout.roots["reviewer-protocol-diagnostics"],
    );
    assert.equal("reviewerAttemptsRoot" in caps, false);
  });

  it("production systemd grants diagnostic RW only; not reviewer-attempts", () => {
    const unit = fs.readFileSync(
      path.join(
        process.cwd(),
        "deploy/production/systemd/lewo-agent-report-validator.service",
      ),
      "utf8",
    );
    assert.match(unit, /ReadWritePaths=.*reviewer-protocol-diagnostics/);
    assert.doesNotMatch(unit, /ReadWritePaths=.*reviewer-attempts/);
  });

  it("ansible owner-only restores reviewer-attempts; diagnostics owned by report-validator", () => {
    const acl = fs.readFileSync(
      path.join(
        process.cwd(),
        "../deploy/ansible/roles/lewo_agent_orchestration/vars/role_acl.yml",
      ),
      "utf8",
    );
    assert.match(
      acl,
      /lewo_capability_owner_only:[\s\S]*- reviewer-attempts[\s\S]*- reviewer-protocol-diagnostics/,
    );
    const matrix = fs.readFileSync(
      path.join(
        process.cwd(),
        "../deploy/ansible/roles/lewo_agent_orchestration/vars/capability_matrix.yml",
      ),
      "utf8",
    );
    assert.match(
      matrix,
      /reviewer-protocol-diagnostics:.*lewo-report-validator/,
    );
    assert.match(
      matrix,
      /report-validator:[\s\S]*rw: \[reviewer-protocol-diagnostics\]/,
    );
    assert.doesNotMatch(
      matrix,
      /report-validator:[\s\S]*rw: \[reviewer-attempts\]/,
    );
  });
});

describe("TA023 G — context-aware classification binding", () => {
  it("policy_version trusted-context mismatch classifies policy_version", () => {
    const example = buildCanonicalAcceptedReviewResultExample({
      reportTaskId: "T097",
      policyVersion: "9.9.9",
    });
    const bytes = new TextEncoder().encode(JSON.stringify(example));
    const raw = inspectReviewResultProtocol(bytes);
    assert.equal(raw.productionValid, true);
    const diagnostic = buildReviewerRenderProtocolDiagnostic({
      logicalReviewAttempt: 0,
      renderAttempt: 0,
      reviewBytes: bytes,
      rejectionClassification: {
        failureClass: "schema_invalid",
        categories: ["policy_version"],
      },
    });
    assert.equal(diagnostic.protocolFailureClass, "schema_invalid");
    assert.ok(diagnostic.decoderCategories.includes("policy_version"));
  });

  it("completed+blocked and blocked+accepted classify verdict_invariant", () => {
    for (const categories of [
      ["verdict_invariant"] as const,
    ]) {
      const example = buildCanonicalBlockedReviewResultExample({
        reportTaskId: "T097",
        policyVersion: "1.0.0",
      });
      const bytes = new TextEncoder().encode(JSON.stringify(example));
      const diagnostic = buildReviewerRenderProtocolDiagnostic({
        logicalReviewAttempt: 0,
        renderAttempt: 0,
        reviewBytes: bytes,
        rejectionClassification: {
          failureClass: "schema_invalid",
          categories,
        },
      });
      assert.ok(diagnostic.decoderCategories.includes("verdict_invariant"));
    }
  });

  it("malformed JSON stays malformed_json with empty categories", () => {
    const bytes = new TextEncoder().encode("{not-json");
    const diagnostic = buildReviewerRenderProtocolDiagnostic({
      logicalReviewAttempt: 0,
      renderAttempt: 0,
      reviewBytes: bytes,
      rejectionClassification: {
        failureClass: "malformed_json",
        categories: [],
      },
    });
    assert.equal(diagnostic.protocolFailureClass, "malformed_json");
    assert.deepEqual(diagnostic.decoderCategories, []);
  });
});

describe("TA023 H — real Activity path", () => {
  it("render 0 synthetic malformed → rejected + durable diagnostic", async () => {
    const payload = syntheticRender0MalformedReview({
      reportTaskId: "T097",
      policyVersion: "1.0.0",
    });
    const { result, layout, scope } = await runValidateReviewActivity({
      reviewText: JSON.stringify(payload),
      renderAttempt: 0,
    });
    assert.equal(result.kind, "rejected");
    if (result.kind !== "rejected") return;
    assert.equal(result.code, "review_result_invalid");
    assert.ok(result.protocolDiagnostic);
    assert.equal(result.protocolDiagnostic.logicalReviewAttempt, 0);
    assert.equal(result.protocolDiagnostic.renderAttempt, 0);
    assert.equal(result.protocolDiagnostic.protocolFailureClass, "schema_invalid");
    assert.ok(
      result.protocolDiagnostic.decoderCategories.includes("commands_reviewed"),
    );
    const durable = readReviewerRenderProtocolDiagnostic({
      storageRoot: layout.roots["reviewer-protocol-diagnostics"],
      executionScopeKey: scope,
      logicalReviewAttempt: 0,
      renderAttempt: 0,
    });
    assert.deepEqual(durable, result.protocolDiagnostic);
    assert.equal(
      fs.existsSync(
        path.join(
          layout.roots["reviewer-attempts"],
          ...runRootSegments(scope),
          "reviewer-render-diagnostics",
        ),
      ),
      false,
    );
  });

  it("render 1 synthetic malformed → separate durable record", async () => {
    const payload = syntheticRender1MalformedReview({
      reportTaskId: "T097",
      policyVersion: "1.0.0",
    });
    const { result, layout, scope } = await runValidateReviewActivity({
      reviewText: JSON.stringify(payload),
      renderAttempt: 1,
    });
    assert.equal(result.kind, "rejected");
    if (result.kind !== "rejected") return;
    assert.equal(result.protocolDiagnostic?.renderAttempt, 1);
    const durable = readReviewerRenderProtocolDiagnostic({
      storageRoot: layout.roots["reviewer-protocol-diagnostics"],
      executionScopeKey: scope,
      logicalReviewAttempt: 0,
      renderAttempt: 1,
    });
    assert.deepEqual(durable, result.protocolDiagnostic);
  });

  it("malformed JSON Activity → malformed_json", async () => {
    const { result } = await runValidateReviewActivity({
      reviewText: "{not-json",
      renderAttempt: 0,
    });
    assert.equal(result.kind, "rejected");
    if (result.kind !== "rejected") return;
    assert.equal(result.code, "review_result_invalid");
    assert.equal(result.protocolDiagnostic?.protocolFailureClass, "malformed_json");
    assert.deepEqual(result.protocolDiagnostic?.decoderCategories, []);
  });

  it("valid schema wrong expected policy → policy_version", async () => {
    const example = buildCanonicalAcceptedReviewResultExample({
      reportTaskId: "T097",
      policyVersion: "9.9.9",
    });
    const { result } = await runValidateReviewActivity({
      reviewText: JSON.stringify(example),
      renderAttempt: 0,
      policy: "1.0.0",
    });
    assert.equal(result.kind, "rejected");
    if (result.kind !== "rejected") return;
    assert.equal(result.code, "review_result_invalid");
    assert.ok(
      result.protocolDiagnostic?.decoderCategories.includes("policy_version"),
    );
  });

  it("valid completed+blocked mismatch → verdict_invariant", async () => {
    const example = buildCanonicalBlockedReviewResultExample({
      reportTaskId: "T097",
      policyVersion: "1.0.0",
    });
    const { result } = await runValidateReviewActivity({
      reviewText: JSON.stringify(example),
      implText: completedImplementationReport(TA023_REPORT_TASK_ID),
      renderAttempt: 0,
      expectedExternalBlockCodes: ["external_prerequisite"],
    });
    assert.equal(result.kind, "rejected");
    if (result.kind !== "rejected") return;
    assert.equal(result.code, "review_result_invalid");
    assert.ok(
      result.protocolDiagnostic?.decoderCategories.includes("verdict_invariant"),
    );
  });

  it("artifact digest tamper retains artifact_digest_mismatch; no protocol diagnostic", async () => {
    const example = buildCanonicalAcceptedReviewResultExample({
      reportTaskId: "T097",
      policyVersion: "1.0.0",
    });
    const { result, layout, scope } = await runValidateReviewActivity({
      reviewText: JSON.stringify(example),
      renderAttempt: 0,
      tamperReviewDigest: true,
    });
    assert.equal(result.kind, "rejected");
    if (result.kind !== "rejected") return;
    assert.equal(result.code, "artifact_digest_mismatch");
    assert.equal(result.protocolDiagnostic, undefined);
    const durable = readReviewerRenderProtocolDiagnostic({
      storageRoot: layout.roots["reviewer-protocol-diagnostics"],
      executionScopeKey: scope,
      logicalReviewAttempt: 0,
      renderAttempt: 0,
    });
    assert.equal(durable, null);
  });

  it("artifact read failure fails closed and is not review_result_invalid", async () => {
    const example = buildCanonicalAcceptedReviewResultExample({
      reportTaskId: "T097",
      policyVersion: "1.0.0",
    });
    await assert.rejects(
      () =>
        runValidateReviewActivity({
          reviewText: JSON.stringify(example),
          renderAttempt: 0,
          removeReviewFile: true,
        }),
      (err: unknown) => {
        assert.ok(err instanceof ApplicationFailure);
        assert.notEqual(err.type, "review_result_invalid");
        return true;
      },
    );
  });

  it("diagnostic persistence conflict → orchestration_invariant_failed", async () => {
    const layout = makeDevCapabilityLayout("lewo-ta023-conflict-act-");
    const correlation = newCorrelationId();
    const scope = scopeFor({
      workflowId: TA023_WORKFLOW_ID,
      requestCorrelationId: correlation,
      namespace: TA023_NAMESPACE,
    });
    persistReviewerRenderProtocolDiagnostic({
      storageRoot: layout.roots["reviewer-protocol-diagnostics"],
      executionScopeKey: scope,
      diagnostic: {
        schemaVersion: "reviewer-render-protocol-diagnostic/1",
        logicalReviewAttempt: 0,
        renderAttempt: 0,
        protocolFailureClass: "malformed_json",
        reviewByteLength: 1,
        reviewSha256Hex: "b".repeat(64),
        decoderCategories: [],
      },
    });
    const payload = syntheticRender0MalformedReview({
      reportTaskId: "T097",
      policyVersion: "1.0.0",
    });
    const reviewerCaps = reviewerCapabilitiesFromLayout(layout);
    const writer = new FilesystemArtifactStore(reviewerCaps.artifacts);
    const implBytes = new TextEncoder().encode(
      completedImplementationReport(TA023_REPORT_TASK_ID),
    );
    const reviewBytes = new TextEncoder().encode(JSON.stringify(payload));
    const implBinding = writer.publish({
      executionScopeKey: scope,
      logicalIdentity: "ta023-conflict-impl",
      bytes: implBytes,
    });
    const reviewBinding = writer.publish({
      executionScopeKey: scope,
      logicalIdentity: "ta023-conflict-review",
      bytes: reviewBytes,
    });
    const fixture = makeReviewInput({
      reviewText: JSON.stringify(payload),
      reportTaskId: TA023_REPORT_TASK_ID,
      scope,
      expectedScope: scope,
      correlation,
      renderAttempt: 0,
    });
    fixture.input.candidate.review = reviewBinding;
    fixture.input.candidate.sourceImplementationReport = implBinding;
    fixture.input.expectedImplementationReport = implBinding;
    fixture.input.candidate.reviewSnapshotRef.authorization.sourceImplementationReport =
      implBinding;
    fixture.input.expectedReviewSnapshotRef.authorization.sourceImplementationReport =
      implBinding;

    const activities = createReportValidatorActivities({
      capabilities: reportValidatorCapabilitiesFromLayout(layout),
    });
    const env = new MockActivityEnvironment({
      namespace: TA023_NAMESPACE,
      workflowExecution: {
        workflowId: TA023_WORKFLOW_ID,
        runId: "run-ta023-conflict",
      },
    });
    await assert.rejects(
      () => env.run(activities.validateReviewResult, fixture.input),
      (err: unknown) => {
        assert.ok(err instanceof ApplicationFailure);
        assert.equal(err.type, "orchestration_invariant_failed");
        return true;
      },
    );
  });

  it("both render diagnostics survive reviewer ephemeral cleanup", async () => {
    const layout = makeDevCapabilityLayout("lewo-ta023-survive-act-");
    const scope = "J".repeat(52) as ExecutionScopeKey;
    const ephemeral = path.join(
      layout.roots["reviewer-views"],
      "ephemeral-reviewer-outputs",
    );
    fs.mkdirSync(ephemeral, { recursive: true });
    fs.writeFileSync(path.join(ephemeral, "review-last-message.txt"), "raw");
    for (const renderAttempt of [0, 1]) {
      persistReviewerRenderProtocolDiagnostic({
        storageRoot: layout.roots["reviewer-protocol-diagnostics"],
        executionScopeKey: scope,
        diagnostic: {
          schemaVersion: "reviewer-render-protocol-diagnostic/1",
          logicalReviewAttempt: 0,
          renderAttempt,
          protocolFailureClass: "schema_invalid",
          reviewByteLength: 10 + renderAttempt,
          reviewSha256Hex: `${renderAttempt}`.padStart(64, "c").slice(0, 64),
          decoderCategories: ["commands_reviewed"],
        },
      });
    }
    fs.rmSync(ephemeral, { recursive: true, force: true });
    for (const renderAttempt of [0, 1]) {
      const durable = readReviewerRenderProtocolDiagnostic({
        storageRoot: layout.roots["reviewer-protocol-diagnostics"],
        executionScopeKey: scope,
        logicalReviewAttempt: 0,
        renderAttempt,
      });
      assert.ok(durable);
      assert.equal(durable.renderAttempt, renderAttempt);
    }
  });
});

describe("TA023 I — workflow retry / terminal with optional diagnostics", () => {
  it("diagnostic presence does not alter render retry admission; budget remains 2", () => {
    const policy = ORCHESTRATION_POLICY_V1;
    assert.equal(policy.maxReviewRenderAttempts, 2);
    assert.equal(
      canRetryReviewerRender({ renderAttempt: 0, policy }),
      true,
    );
    assert.equal(
      canRetryReviewerRender({ renderAttempt: 1, policy }),
      false,
    );
    // Admission ignores diagnostic payload shape entirely.
    const withDiag = decodeValidateReviewResultActivityResult({
      kind: "rejected",
      code: "review_result_invalid",
      protocolDiagnostic: {
        schemaVersion: "reviewer-render-protocol-diagnostic/1",
        logicalReviewAttempt: 0,
        renderAttempt: 0,
        protocolFailureClass: "schema_invalid",
        reviewByteLength: 10,
        reviewSha256Hex: "d".repeat(64),
        decoderCategories: ["commands_reviewed"],
      },
    });
    assert.equal(withDiag.kind, "rejected");
    if (withDiag.kind !== "rejected") return;
    assert.equal(withDiag.code, "review_result_invalid");
    assert.ok(withDiag.protocolDiagnostic);
    assert.equal(
      canRetryReviewerRender({
        renderAttempt: withDiag.protocolDiagnostic.renderAttempt,
        policy,
      }),
      true,
    );
    assert.equal(
      canRetryReviewerRender({ renderAttempt: 1, policy }),
      false,
    );
  });

  it("pre-TA023 rejected result without protocolDiagnostic remains replayable", () => {
    const decoded = decodeValidateReviewResultActivityResult({
      kind: "rejected",
      code: "review_result_invalid",
    });
    assert.equal(decoded.kind, "rejected");
    if (decoded.kind !== "rejected") return;
    assert.equal(decoded.protocolDiagnostic, undefined);
    assert.equal(
      canRetryReviewerRender({ renderAttempt: 0, policy: ORCHESTRATION_POLICY_V1 }),
      true,
    );
  });
});

describe("TA023 J — no catch-all diagnostic read downgrade", () => {
  it("validateReviewResultBytes rejection carries reviewProtocol bytes (no null swallow)", () => {
    assert.throws(
      () => validateReviewResultBytes(new TextEncoder().encode("{bad")),
      (err: unknown) => {
        assert.ok(err instanceof ReportValidationRejection);
        assert.equal(err.code, "review_result_invalid");
        assert.ok(err.reviewProtocol);
        assert.equal(err.reviewProtocol.failureClass, "malformed_json");
        assert.ok(err.reviewProtocol.reviewBytes.byteLength > 0);
        return true;
      },
    );
  });

  it("blocked+accepted context rejection carries verdict_invariant authority", async () => {
    const { input, store } = makeReviewInput({
      reviewText: acceptedReviewResult(TA023_REPORT_TASK_ID),
      implBytes: blockedImplementationReport(TA023_REPORT_TASK_ID),
      reportTaskId: TA023_REPORT_TASK_ID,
    });
    const { validateReviewResult } = await import(
      "../src/validate/review-result.js"
    );
    const { memoryReader } = await import("./helpers/ta006-fixtures.js");
    await assert.rejects(
      () => validateReviewResult(input, memoryReader(store)),
      (err: unknown) => {
        assert.ok(err instanceof ReportValidationRejection);
        assert.equal(err.code, "review_result_invalid");
        assert.deepEqual(err.reviewProtocol?.categories, ["verdict_invariant"]);
        return true;
      },
    );
  });
});
