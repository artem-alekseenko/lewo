import assert from "node:assert/strict";
import { describe, it } from "node:test";
import type { AgentPolicyVersion } from "../src/contracts/enums.js";
import { decodeValidateImplementationReportInput } from "../src/decode/validate-input.js";
import { ReportValidationRejection } from "../src/validate/errors.js";
import { validateImplementationReport } from "../src/validate/implementation-report.js";
import {
  CORRELATION,
  REPORT_TASK_ID,
  SCOPE_A,
  SCOPE_B,
  TASK,
  TREE,
  TREE_B,
  blockedImplementationReport,
  completedImplementationReport,
  makeBlockedExternalInput,
  makeExecutorBlockedInput,
  makePassedValidationInput,
  memoryReader,
} from "./helpers/ta006-fixtures.js";

describe("validateImplementationReport (TA006)", () => {
  it("1. accepts valid validation/passed implementation", async () => {
    const { input, store } = makePassedValidationInput();
    const result = await validateImplementationReport(
      input,
      memoryReader(store),
    );
    assert.equal(result.status, "completed");
    assert.equal(result.executionScopeKey, SCOPE_A);
    assert.equal(result.taskKey, TASK);
    assert.equal(
      result.reviewerEvidenceSet.payload.items.length,
      2,
    );
    assert.equal(result.policyVersion, "1.0.0");
  });

  it("2. accepts valid validation/blocked_external implementation", async () => {
    const { input, store } = makeBlockedExternalInput();
    const result = await validateImplementationReport(
      input,
      memoryReader(store),
    );
    assert.equal(result.status, "blocked");
    assert.deepEqual(result.declaredExternalBlockCodes, [
      "environment_unavailable",
    ]);
  });

  it("3. accepts valid executor_blocked implementation", async () => {
    const { input, store } = makeExecutorBlockedInput();
    const result = await validateImplementationReport(
      input,
      memoryReader(store),
    );
    assert.equal(result.status, "blocked");
    assert.equal(result.source.kind, "executor_blocked");
    assert.equal(result.reviewerEvidenceSet.payload.items.length, 3);
  });

  it("4. report bytes changed after binding → artifact_digest_mismatch", async () => {
    const { input, store } = makePassedValidationInput();
    store.set(
      input.candidate.report.ref,
      new TextEncoder().encode(completedImplementationReport() + " "),
    );
    await assert.rejects(
      () => validateImplementationReport(input, memoryReader(store)),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "artifact_digest_mismatch",
    );
  });

  it("5. validation result bytes changed → artifact_digest_mismatch", async () => {
    const { input, store } = makePassedValidationInput();
    store.set(
      input.candidate.source.kind === "validation"
        ? input.candidate.source.validationResult.ref
        : "x",
      new TextEncoder().encode('{"mutated":true}'),
    );
    await assert.rejects(
      () => validateImplementationReport(input, memoryReader(store)),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "artifact_digest_mismatch",
    );
  });

  it("6. blocker evidence bytes changed → artifact_digest_mismatch", async () => {
    const { input, store } = makeExecutorBlockedInput();
    assert.equal(input.candidate.source.kind, "executor_blocked");
    if (input.candidate.source.kind !== "executor_blocked") {
      return;
    }
    store.set(
      input.candidate.source.blockerEvidence.ref,
      new TextEncoder().encode('{"mutated":true}'),
    );
    await assert.rejects(
      () => validateImplementationReport(input, memoryReader(store)),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "artifact_digest_mismatch",
    );
  });

  it("7. workspace measurement bytes changed → artifact_digest_mismatch", async () => {
    const { input, store } = makeExecutorBlockedInput();
    assert.equal(input.candidate.source.kind, "executor_blocked");
    if (input.candidate.source.kind !== "executor_blocked") {
      return;
    }
    store.set(
      input.candidate.source.workspaceMeasurement.measurement.ref,
      new TextEncoder().encode('{"mutated":true}'),
    );
    await assert.rejects(
      () => validateImplementationReport(input, memoryReader(store)),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "artifact_digest_mismatch",
    );
  });

  it("8. candidate ExecutionScopeKey != expected → orchestration_invariant_failed", async () => {
    const { input, store } = makePassedValidationInput({
      scope: SCOPE_A,
      expectedScope: SCOPE_B,
    });
    await assert.rejects(
      () => validateImplementationReport(input, memoryReader(store)),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "orchestration_invariant_failed",
    );
  });

  it("9. executor workspaceMeasurement scope != expected → orchestration_invariant_failed", async () => {
    const { input, store } = makeExecutorBlockedInput();
    assert.equal(input.candidate.source.kind, "executor_blocked");
    if (input.candidate.source.kind !== "executor_blocked") {
      return;
    }
    input.candidate.source.workspaceMeasurement.executionScopeKey = SCOPE_B;
    await assert.rejects(
      () => validateImplementationReport(input, memoryReader(store)),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "orchestration_invariant_failed",
    );
  });

  it("10. foreign trusted scope cannot validate same task/correlation/attempt/source", async () => {
    const { input, store } = makePassedValidationInput({
      scope: SCOPE_A,
      expectedScope: SCOPE_B,
    });
    await assert.rejects(
      () => validateImplementationReport(input, memoryReader(store)),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "orchestration_invariant_failed",
    );
  });

  it("11. wrong orchestration taskKey rejected", async () => {
    const { input, store } = makePassedValidationInput();
    input.expectedTaskKey = "wrong-task";
    await assert.rejects(
      () => validateImplementationReport(input, memoryReader(store)),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "orchestration_invariant_failed",
    );
  });

  it("11b. wrong expectedReportTaskId rejected", async () => {
    const { input, store } = makePassedValidationInput();
    input.expectedReportTaskId = "T999" as typeof input.expectedReportTaskId;
    await assert.rejects(
      () => validateImplementationReport(input, memoryReader(store)),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "orchestration_invariant_failed",
    );
  });

  it("12. wrong correlation rejected", async () => {
    const { input, store } = makePassedValidationInput();
    input.expectedRequestCorrelationId = "ffffffff-ffff-4fff-8fff-ffffffffffff";
    await assert.rejects(
      () => validateImplementationReport(input, memoryReader(store)),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "orchestration_invariant_failed",
    );
  });

  it("13. wrong logical implementation attempt rejected", async () => {
    const { input, store } = makePassedValidationInput();
    input.expectedLogicalImplementationAttempt = 9;
    await assert.rejects(
      () => validateImplementationReport(input, memoryReader(store)),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "orchestration_invariant_failed",
    );
  });

  it("14. wrong expected source binding ref rejected", async () => {
    const { input, store } = makePassedValidationInput();
    assert.equal(input.expectedSource.kind, "validation");
    if (input.expectedSource.kind !== "validation") {
      return;
    }
    input.expectedSource.validationResult = {
      ...input.expectedSource.validationResult,
      ref: "other-ref" as typeof input.expectedSource.validationResult.ref,
    };
    await assert.rejects(
      () => validateImplementationReport(input, memoryReader(store)),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "orchestration_invariant_failed",
    );
  });

  it("15. wrong expected source binding digest rejected", async () => {
    const { input, store } = makePassedValidationInput();
    assert.equal(input.expectedSource.kind, "validation");
    if (input.expectedSource.kind !== "validation") {
      return;
    }
    input.expectedSource.validationResult = {
      ...input.expectedSource.validationResult,
      digest:
        "sha256:ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff" as typeof input.expectedSource.validationResult.digest,
    };
    await assert.rejects(
      () => validateImplementationReport(input, memoryReader(store)),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "orchestration_invariant_failed",
    );
  });

  it("16. source externalBlockCodes mismatch rejected", async () => {
    const { input, store } = makeBlockedExternalInput();
    assert.equal(input.expectedSource.kind, "validation");
    if (
      input.expectedSource.kind !== "validation" ||
      input.expectedSource.validationKind !== "blocked_external"
    ) {
      return;
    }
    input.expectedSource.externalBlockCodes = ["normative_conflict"];
    await assert.rejects(
      () => validateImplementationReport(input, memoryReader(store)),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "orchestration_invariant_failed",
    );
  });

  it("17. source TreeRevision mismatch → review_revision_mismatch", async () => {
    const { input, store } = makePassedValidationInput();
    input.expectedTreeRevision = TREE_B;
    await assert.rejects(
      () => validateImplementationReport(input, memoryReader(store)),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "review_revision_mismatch",
    );
  });

  it("18. schema-valid raw status conflicting with candidate → orchestration_invariant_failed", async () => {
    // Raw report is schema-valid blocked; trusted candidate still claims completed.
    const { input, store } = makePassedValidationInput({
      reportText: blockedImplementationReport(),
    });
    await assert.rejects(
      () => validateImplementationReport(input, memoryReader(store)),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "orchestration_invariant_failed",
    );
  });

  it("19. malformed JSON → implementation_report_invalid", async () => {
    const { input, store } = makePassedValidationInput({
      reportText: "{not-json",
    });
    await assert.rejects(
      () => validateImplementationReport(input, memoryReader(store)),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "implementation_report_invalid",
    );
  });

  it("20. schema-invalid implementation → implementation_report_invalid", async () => {
    const { input, store } = makePassedValidationInput({
      reportText: JSON.stringify({
        schema_version: "1.0.0",
        task_id: REPORT_TASK_ID,
        status: "completed",
      }),
    });
    await assert.rejects(
      () => validateImplementationReport(input, memoryReader(store)),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "implementation_report_invalid",
    );
  });

  it("21. candidate envelope policyVersion mismatch via decode → agent_policy_version_mismatch", async () => {
    const { input, store } = makePassedValidationInput();
    // Real boundary: unknown JSON → decode → validate (do not mutate typed object).
    const raw = JSON.parse(JSON.stringify(input)) as {
      candidate: { policyVersion: string };
    };
    raw.candidate.policyVersion = "9.9.9";
    const decoded = decodeValidateImplementationReportInput(raw);
    assert.equal(decoded.candidate.policyVersion, "9.9.9");
    assert.equal(decoded.expectedAgentPolicyVersion, "1.0.0");
    await assert.rejects(
      () => validateImplementationReport(decoded, memoryReader(store)),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "agent_policy_version_mismatch",
    );
  });

  it("21b. forbidden raw policy_version property → implementation_report_invalid", async () => {
    const report = JSON.parse(completedImplementationReport()) as Record<
      string,
      unknown
    >;
    report.policy_version = "1.0.0";
    const { input, store } = makePassedValidationInput({
      reportText: JSON.stringify(report),
    });
    await assert.rejects(
      () => validateImplementationReport(input, memoryReader(store)),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "implementation_report_invalid",
    );
  });

  it("22. completed source with block codes rejected", async () => {
    const { input, store } = makePassedValidationInput();
    (input.candidate.source as { externalBlockCodes?: string[] }).externalBlockCodes =
      ["environment_unavailable"];
    await assert.rejects(
      () => validateImplementationReport(input, memoryReader(store)),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "orchestration_invariant_failed",
    );
  });

  it("validated scope/policy are copied from trusted expected/candidate", async () => {
    const { input, store } = makePassedValidationInput();
    const result = await validateImplementationReport(
      input,
      memoryReader(store),
    );
    assert.equal(result.executionScopeKey, input.expectedExecutionScopeKey);
    assert.equal(result.requestCorrelationId, CORRELATION);
    assert.equal(result.validatedTreeRevision, TREE);
    assert.equal(result.taskKey, input.expectedTaskKey);
    assert.equal(result.reportTaskId, input.expectedReportTaskId);
    assert.equal(
      result.policyVersion,
      input.expectedAgentPolicyVersion as AgentPolicyVersion,
    );
    assert.equal(result.policyVersion, "1.0.0");
  });

  it("reader infrastructure error is not rewritten as artifact_digest_mismatch", async () => {
    const { input } = makePassedValidationInput();
    const reader = {
      async read() {
        throw new Error("simulated reader infrastructure failure");
      },
    };
    await assert.rejects(
      () => validateImplementationReport(input, reader),
      (err: unknown) =>
        err instanceof Error &&
        !(err instanceof ReportValidationRejection) &&
        err.message === "simulated reader infrastructure failure",
    );
  });
});
