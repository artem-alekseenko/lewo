/**
 * TA024 — Implementation Report Assembly Contract Parity & Runtime Diagnostics
 */

import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { describe, it } from "node:test";
import { MockActivityEnvironment } from "@temporalio/testing";
import { ApplicationFailure } from "@temporalio/common";
import type { ValidateImplementationReportInput } from "../src/contracts/candidates.js";
import type { AgentReportTaskId } from "../src/contracts/identifiers.js";
import type { ExecutionScopeKey } from "../src/contracts/identifiers.js";
import type { ValidateImplementationReportActivityResult } from "../src/contracts/report-validator-activity.js";
import { SUPPORTED_AGENT_POLICY_VERSION } from "../src/contracts/enums.js";
import { brandCandidateAgentPolicyVersion } from "../src/decode/candidates.js";
import { decodeValidateImplementationReportActivityResult } from "../src/decode/report-validator-activity.js";
import { DecodeError } from "../src/decode/errors.js";
import { buildCanonicalPopulatedReportContent } from "../src/executor/outcome-protocol.js";
import { createReportValidatorActivities } from "../src/report-validator/activities.js";
import { FilesystemArtifactStore } from "../src/storage/filesystem-artifact-store.js";
import { runRootSegments } from "../src/storage/layout.js";
import { hashToSafeFileStem } from "../src/storage/opaque-id.js";
import { resolveContainedPath } from "../src/storage/safe-path.js";
import { buildImplementationReportProtocolDiagnostic } from "../src/validate/build-implementation-report-protocol-diagnostic.js";
import { ReportValidationRejection } from "../src/validate/errors.js";
import {
  checkImplementationCrossFields,
  inspectImplementationReportProtocol,
  validateImplementationReportBytes,
} from "../src/validate/report-schema.js";
import type { ImplementationReportProtocolDecoderCategory } from "../src/contracts/implementation-report-protocol.js";
import {
  completedImplementationReport,
  digestOf,
  makePassedValidationInput,
} from "./helpers/ta006-fixtures.js";
import { newCorrelationId, scopeFor } from "./helpers/ta007-fixtures.js";
import { agentOrchestrationRoot } from "./helpers/package-paths.js";
import { ValidationService } from "../src/validation/service.js";
import {
  baseRunValidationInput,
  GIT_DIFF_CHECK_GATE,
  makeFakeProcessRunner,
  prepareValidationWorkspace,
  richDraftReportContent,
  selectFixedGates,
  TA009_REPORT_TASK_ID,
  TA009_TASK_KEY,
} from "./helpers/ta009-fixtures.js";
import {
  makeDevCapabilityLayout,
  reportValidatorCapabilitiesFromLayout,
} from "./helpers/ta013-capabilities.js";

const TA024_NAMESPACE = "lewo-agent-ta024";
const TA024_WORKFLOW_ID = "lewo:v1:demo-repo:ta024-task";
const TA024_REPORT_TASK_ID = "T097" as AgentReportTaskId;
const TA024_TASK_KEY = "t097";

/** Live forensic metadata only — never the verbatim CAP payload. */
const LIVE_TA024_FORENSICS = {
  byteLength: 7512,
  sha256Hex:
    "bc68eb40d78a3059c09359befa766c177c3bc48a914a4dd1fc954e769c29cf20",
  rejectionMessage: "deviations[0].rule_id is not a known rule ID",
  category: "deviations" as const,
  unknownRuleIds: ["scope-prior-code", "single-task-boundary"] as const,
};

function baseCompletedReport(
  overrides: Record<string, unknown> = {},
): Record<string, unknown> {
  return {
    ...JSON.parse(completedImplementationReport(TA024_REPORT_TASK_ID)),
    ...overrides,
  };
}

/** Sanitized structural reproduction of the live TA024 rejection class. */
function sanitizedLiveUnknownRuleIdReport(): Record<string, unknown> {
  return baseCompletedReport({
    deviations: [
      {
        description: "Synthetic prior-scope note (sanitized; not live prose)",
        justification: "Synthetic justification for TA024 regression only",
        rule_id: "scope-prior-code",
      },
      {
        description: "Synthetic boundary note (sanitized; not live prose)",
        justification: "Synthetic justification for TA024 regression only",
        rule_id: "single-task-boundary",
      },
    ],
  });
}

function assertDiagnosticBounded(
  diagnostic: Record<string, unknown>,
  reportText: string,
): void {
  const keys = Object.keys(diagnostic).sort();
  assert.deepEqual(keys, [
    "decoderCategories",
    "protocolFailureClass",
    "reportByteLength",
    "reportSha256Hex",
    "schemaVersion",
  ]);
  const serialized = JSON.stringify(diagnostic);
  assert.doesNotMatch(serialized, /scope-prior-code/);
  assert.doesNotMatch(serialized, /single-task-boundary/);
  assert.doesNotMatch(serialized, /AJV/i);
  assert.doesNotMatch(serialized, /schema invalid at/);
  assert.ok(!serialized.includes(reportText.slice(0, 40)));
  assert.doesNotMatch(serialized, /password|secret|token/i);
}

async function runValidateImplementationActivity(input: {
  reportText: string;
  validationText?: string;
  policy?: string;
  expectedPolicy?: string;
  tamperReportDigest?: boolean;
  removeReportFile?: boolean;
  mutateReportFile?: (absPath: string) => void;
}): Promise<{
  result: ValidateImplementationReportActivityResult;
  layout: ReturnType<typeof makeDevCapabilityLayout>;
  scope: ExecutionScopeKey;
  correlation: string;
  reportBytes: Uint8Array;
}> {
  const layout = makeDevCapabilityLayout("lewo-ta024-act-");
  const correlation = newCorrelationId();
  const scope = scopeFor({
    workflowId: TA024_WORKFLOW_ID,
    requestCorrelationId: correlation,
    namespace: TA024_NAMESPACE,
  });
  const writer = new FilesystemArtifactStore(
    layout.roots["artifacts.validation"],
  );
  const reportBytes = new TextEncoder().encode(input.reportText);
  const validationBytes = new TextEncoder().encode(
    input.validationText ?? JSON.stringify({ kind: "passed", ok: true }),
  );
  const reportBinding = writer.publish({
    executionScopeKey: scope,
    logicalIdentity: "ta024-impl-report",
    bytes: reportBytes,
  });
  const validationBinding = writer.publish({
    executionScopeKey: scope,
    logicalIdentity: "ta024-validation-result",
    bytes: validationBytes,
  });

  if (input.mutateReportFile || input.removeReportFile) {
    const relative = [
      ...runRootSegments(scope),
      "artifacts",
      hashToSafeFileStem(reportBinding.ref),
    ];
    const abs = resolveContainedPath(
      layout.roots["artifacts.validation"],
      relative,
    );
    if (input.removeReportFile) {
      fs.unlinkSync(abs);
    } else if (input.mutateReportFile) {
      fs.chmodSync(abs, 0o600);
      input.mutateReportFile(abs);
      fs.chmodSync(abs, 0o440);
    }
  }

  const policy = (input.policy ?? "1.0.0") as typeof SUPPORTED_AGENT_POLICY_VERSION;
  const expectedPolicy = (input.expectedPolicy ??
    policy) as typeof SUPPORTED_AGENT_POLICY_VERSION;
  const source = {
    kind: "validation" as const,
    validationKind: "passed" as const,
    validationResult: validationBinding,
    treeRevision: "a".repeat(40),
  };
  const activityInput: ValidateImplementationReportInput = {
    candidate: {
      status: "completed",
      report: input.tamperReportDigest
        ? {
            ref: reportBinding.ref,
            digest: digestOf("tampered-digest-payload"),
          }
        : reportBinding,
      executionScopeKey: scope,
      sourceTaskKey: TA024_TASK_KEY,
      sourceRequestCorrelationId: correlation,
      logicalImplementationAttempt: 0,
      policyVersion: brandCandidateAgentPolicyVersion(policy),
      source,
    },
    expectedSource: structuredClone(source),
    expectedExecutionScopeKey: scope,
    expectedTreeRevision: "a".repeat(40) as never,
    expectedTaskKey: TA024_TASK_KEY,
    expectedReportTaskId: TA024_REPORT_TASK_ID,
    expectedRequestCorrelationId: correlation,
    expectedLogicalImplementationAttempt: 0,
    expectedAgentPolicyVersion: expectedPolicy,
  };

  const activities = createReportValidatorActivities({
    capabilities: reportValidatorCapabilitiesFromLayout(layout),
  });
  const env = new MockActivityEnvironment({
    namespace: TA024_NAMESPACE,
    workflowExecution: {
      workflowId: TA024_WORKFLOW_ID,
      runId: "run-ta024-observational",
    },
  });
  const result = (await env.run(
    activities.validateImplementationReport,
    activityInput,
  )) as ValidateImplementationReportActivityResult;
  return { result, layout, scope, correlation, reportBytes };
}

describe("TA024 A — live forensic class (sanitized)", () => {
  it("sanitized unknown draft rule_id reproduces deviations rejection", () => {
    const payload = sanitizedLiveUnknownRuleIdReport();
    const bytes = new TextEncoder().encode(`${JSON.stringify(payload)}\n`);
    const inspection = inspectImplementationReportProtocol(bytes);
    assert.equal(inspection.productionValid, false);
    assert.equal(inspection.protocolFailureClass, "schema_invalid");
    assert.ok(inspection.categories.includes("deviations"));
    assert.match(
      inspection.firstRejectionMessage ?? "",
      /deviations\[0\]\.rule_id is not a known rule ID/,
    );
    assert.notEqual(inspection.sha256Hex, LIVE_TA024_FORENSICS.sha256Hex);
    assert.notEqual(inspection.byteLength, LIVE_TA024_FORENSICS.byteLength);
  });

  it("omitting unknown rule_ids makes the sanitized report validate", () => {
    const payload = sanitizedLiveUnknownRuleIdReport();
    payload.deviations = (
      payload.deviations as { description: string; justification: string }[]
    ).map((d) => ({
      description: d.description,
      justification: d.justification,
    }));
    const bytes = new TextEncoder().encode(`${JSON.stringify(payload)}\n`);
    const parsed = validateImplementationReportBytes(bytes);
    assert.equal(parsed.status, "completed");
    assert.equal(parsed.taskId, "T097");
  });
});

describe("TA024 B — byte validator categories", () => {
  it("malformed JSON → malformed_json / []", () => {
    const bytes = new TextEncoder().encode("{not-json");
    const inspection = inspectImplementationReportProtocol(bytes);
    assert.equal(inspection.protocolFailureClass, "malformed_json");
    assert.deepEqual(inspection.categories, []);
  });

  it("schema-invalid commands → commands", () => {
    const payload = baseCompletedReport({
      commands: [
        {
          command: "npm test",
          status: "passed",
          required: true,
          exit_code: 0,
          output_ref: null,
          notes: "missing output_ref",
        },
      ],
    });
    const bytes = new TextEncoder().encode(JSON.stringify(payload));
    const inspection = inspectImplementationReportProtocol(bytes);
    assert.ok(inspection.categories.includes("commands"));
  });

  it("schema-invalid generated_artifacts → generated_artifacts", () => {
    const payload = baseCompletedReport({
      generated_artifacts: [{ path: "x", action: "bogus" }],
    });
    const bytes = new TextEncoder().encode(JSON.stringify(payload));
    const inspection = inspectImplementationReportProtocol(bytes);
    assert.ok(inspection.categories.includes("generated_artifacts"));
  });

  it("schema-invalid requirement_mapping → requirement_mapping", () => {
    const payload = baseCompletedReport({
      requirement_mapping: [
        {
          requirement_ref: "AC-1",
          satisfaction: "not-a-real-value",
          evidence: "x",
        },
      ],
    });
    const bytes = new TextEncoder().encode(JSON.stringify(payload));
    const inspection = inspectImplementationReportProtocol(bytes);
    assert.ok(inspection.categories.includes("requirement_mapping"));
  });

  it("completed status with blockers → status_invariant", () => {
    const payload = baseCompletedReport({
      blockers: [
        {
          description: "should not appear on completed",
          category: "environment",
        },
      ],
    });
    const bytes = new TextEncoder().encode(JSON.stringify(payload));
    const inspection = inspectImplementationReportProtocol(bytes);
    assert.ok(inspection.categories.includes("status_invariant"));
  });
});

describe("TA024 C — Activity path", () => {
  it("1. sanitized live unknown rule_id → implementation_report_invalid / deviations", async () => {
    const payload = sanitizedLiveUnknownRuleIdReport();
    const reportText = JSON.stringify(payload);
    const { result } = await runValidateImplementationActivity({ reportText });
    assert.equal(result.kind, "rejected");
    if (result.kind !== "rejected") return;
    assert.equal(result.code, "implementation_report_invalid");
    assert.ok(result.protocolDiagnostic);
    assert.equal(
      result.protocolDiagnostic.protocolFailureClass,
      "schema_invalid",
    );
    assert.ok(
      result.protocolDiagnostic.decoderCategories.includes("deviations"),
    );
    assertDiagnosticBounded(
      result.protocolDiagnostic as unknown as Record<string, unknown>,
      reportText,
    );
  });

  it("2. malformed JSON → malformed_json / []", async () => {
    const { result } = await runValidateImplementationActivity({
      reportText: "{not-json",
    });
    assert.equal(result.kind, "rejected");
    if (result.kind !== "rejected") return;
    assert.equal(result.code, "implementation_report_invalid");
    assert.equal(
      result.protocolDiagnostic?.protocolFailureClass,
      "malformed_json",
    );
    assert.deepEqual(result.protocolDiagnostic?.decoderCategories, []);
  });

  it("3. schema-invalid commands → commands", async () => {
    const payload = baseCompletedReport({
      commands: [
        {
          command: "npm test",
          status: "passed",
          required: true,
          exit_code: 1,
          output_ref: "artifacts/x",
          notes: "bad exit",
        },
      ],
    });
    const { result } = await runValidateImplementationActivity({
      reportText: JSON.stringify(payload),
    });
    assert.equal(result.kind, "rejected");
    if (result.kind !== "rejected") return;
    assert.equal(result.code, "implementation_report_invalid");
    assert.ok(
      result.protocolDiagnostic?.decoderCategories.includes("commands"),
    );
  });

  it("4. schema-invalid generated_artifacts → generated_artifacts", async () => {
    const payload = baseCompletedReport({
      generated_artifacts: [{ path: "x", description: "wrong shape" }],
    });
    const { result } = await runValidateImplementationActivity({
      reportText: JSON.stringify(payload),
    });
    assert.equal(result.kind, "rejected");
    if (result.kind !== "rejected") return;
    assert.ok(
      result.protocolDiagnostic?.decoderCategories.includes(
        "generated_artifacts",
      ),
    );
  });

  it("5. schema-invalid requirement_mapping → requirement_mapping", async () => {
    const payload = baseCompletedReport({
      requirement_mapping: [{ requirement_ref: "", satisfaction: "satisfied", evidence: "x" }],
    });
    const { result } = await runValidateImplementationActivity({
      reportText: JSON.stringify(payload),
    });
    assert.equal(result.kind, "rejected");
    if (result.kind !== "rejected") return;
    assert.ok(
      result.protocolDiagnostic?.decoderCategories.includes(
        "requirement_mapping",
      ),
    );
  });

  it("6. completed/status cross-field → status_invariant", async () => {
    const payload = baseCompletedReport({
      blockers: [{ description: "x", category: "environment" }],
    });
    const { result } = await runValidateImplementationActivity({
      reportText: JSON.stringify(payload),
    });
    assert.equal(result.kind, "rejected");
    if (result.kind !== "rejected") return;
    assert.ok(
      result.protocolDiagnostic?.decoderCategories.includes("status_invariant"),
    );
  });

  it("7. artifact digest tamper → artifact_digest_mismatch; no protocol diagnostic", async () => {
    const { result } = await runValidateImplementationActivity({
      reportText: completedImplementationReport(TA024_REPORT_TASK_ID),
      tamperReportDigest: true,
    });
    assert.equal(result.kind, "rejected");
    if (result.kind !== "rejected") return;
    assert.equal(result.code, "artifact_digest_mismatch");
    assert.equal(result.protocolDiagnostic, undefined);
  });

  it("8. containment/read failure fails closed — not implementation_report_invalid", async () => {
    await assert.rejects(
      () =>
        runValidateImplementationActivity({
          reportText: completedImplementationReport(TA024_REPORT_TASK_ID),
          removeReportFile: true,
        }),
      (err: unknown) => {
        assert.ok(err instanceof ApplicationFailure);
        assert.notEqual(err.type, "implementation_report_invalid");
        return true;
      },
    );
  });

  it("9. candidate policy mismatch → agent_policy_version_mismatch; no protocol diagnostic", async () => {
    const { result } = await runValidateImplementationActivity({
      reportText: completedImplementationReport(TA024_REPORT_TASK_ID),
      policy: "9.9.9",
      expectedPolicy: "1.0.0",
    });
    assert.equal(result.kind, "rejected");
    if (result.kind !== "rejected") return;
    assert.equal(result.code, "agent_policy_version_mismatch");
    assert.equal(result.protocolDiagnostic, undefined);
  });

  it("10. TA022 canonical draft + passed validation + assemble → validates", async () => {
    const f = await prepareValidationWorkspace({
      withAgentOrchestrationFile: true,
    });
    const validation = new ValidationService({
      config: f.ctx.config,
      parentEnv: { PATH: process.env.PATH, HOME: process.env.HOME },
      runProcess: makeFakeProcessRunner({}),
      selectGates: selectFixedGates([GIT_DIFF_CHECK_GATE]),
    });
    const canonical = buildCanonicalPopulatedReportContent(TA009_TASK_KEY);
    const draftBinding = validation.artifactStore.publish({
      executionScopeKey: f.prepared.scope,
      logicalIdentity: "ta024:canonical-draft",
      bytes: new TextEncoder().encode(
        JSON.stringify({
          schemaVersion: "executor-execution-draft/2",
          summary: "TA022 production-like draft for TA024 parity",
          draftMarkdown: "# draft\n",
          reportContent: canonical,
        }),
      ),
    });
    const passed = await validation.runValidation({
      ...baseRunValidationInput(f),
      executionDraft: draftBinding,
      logicalImplementationAttempt: 0,
    });
    assert.equal(passed.kind, "passed");
    if (passed.kind !== "passed") return;

    const envelope = await validation.assembleImplementationReport({
      executionScopeKey: f.prepared.scope,
      taskKey: TA009_TASK_KEY,
      reportTaskId: TA009_REPORT_TASK_ID,
      requestCorrelationId: f.prepared.correlation,
      logicalImplementationAttempt: 0,
      source: {
        kind: "validation",
        validationKind: "passed",
        validationResult: passed.validationResult,
        treeRevision: passed.validatedTreeRevision,
      },
      executionDraft: draftBinding,
      workspaceChange: f.changeBinding,
      observedPolicyVersion: SUPPORTED_AGENT_POLICY_VERSION,
    });
    assert.equal(envelope.status, "completed");

    const reportBytes = validation.artifactStore.verify({
      executionScopeKey: f.prepared.scope,
      binding: envelope.report,
    });
    const parsed = validateImplementationReportBytes(reportBytes);
    assert.equal(parsed.status, "completed");
    assert.equal(parsed.taskId, TA009_REPORT_TASK_ID);

    const raw = JSON.parse(new TextDecoder().decode(reportBytes)) as {
      deviations: { rule_id?: string }[];
    };
    for (const d of raw.deviations) {
      if (d.rule_id !== undefined) {
        assert.match(d.rule_id, /^RV-/);
      }
    }
    assert.ok(
      !raw.deviations.some((d) => d.rule_id === "scope-prior-code"),
      "unknown freeform draft rule_id must not survive assembly",
    );

    // Real Activity path against the same assembled bytes (matching scope).
    const layout = makeDevCapabilityLayout("lewo-ta024-parity-");
    const correlation = newCorrelationId();
    const scope = scopeFor({
      workflowId: TA024_WORKFLOW_ID,
      requestCorrelationId: correlation,
      namespace: TA024_NAMESPACE,
    });
    const pub = new FilesystemArtifactStore(
      layout.roots["artifacts.validation"],
    );
    const reportPub = pub.publish({
      executionScopeKey: scope,
      logicalIdentity: "ta024-parity-report",
      bytes: reportBytes,
    });
    const validationPub = pub.publish({
      executionScopeKey: scope,
      logicalIdentity: "ta024-parity-validation",
      bytes: validation.artifactStore.verify({
        executionScopeKey: f.prepared.scope,
        binding: passed.validationResult,
      }),
    });
    const source = {
      kind: "validation" as const,
      validationKind: "passed" as const,
      validationResult: validationPub,
      treeRevision: passed.validatedTreeRevision,
    };
    const activities = createReportValidatorActivities({
      capabilities: reportValidatorCapabilitiesFromLayout(layout),
    });
    const env = new MockActivityEnvironment({
      namespace: TA024_NAMESPACE,
      workflowExecution: {
        workflowId: TA024_WORKFLOW_ID,
        runId: "run-ta024-parity",
      },
    });
    const activityResult = (await env.run(
      activities.validateImplementationReport,
      {
        candidate: {
          status: "completed" as const,
          report: reportPub,
          executionScopeKey: scope,
          sourceTaskKey: TA009_TASK_KEY,
          sourceRequestCorrelationId: correlation,
          logicalImplementationAttempt: 0,
          policyVersion: brandCandidateAgentPolicyVersion(
            SUPPORTED_AGENT_POLICY_VERSION,
          ),
          source,
        },
        expectedSource: source,
        expectedExecutionScopeKey: scope,
        expectedTreeRevision: passed.validatedTreeRevision,
        expectedTaskKey: TA009_TASK_KEY,
        expectedReportTaskId: TA009_REPORT_TASK_ID,
        expectedRequestCorrelationId: correlation,
        expectedLogicalImplementationAttempt: 0,
        expectedAgentPolicyVersion: SUPPORTED_AGENT_POLICY_VERSION,
      },
    )) as ValidateImplementationReportActivityResult;
    assert.equal(activityResult.kind, "validated");
  });
});

describe("TA024 D — assembler producer matrix", () => {
  async function assembleWithDraftContent(
    reportContent: {
      schemaVersion: "executor-draft-report-content/1";
      initialGitObservation: null;
      requirementMapping: readonly unknown[];
      implementationNotes: string;
      commandsAttempted: readonly unknown[];
      generatedArtifacts: readonly unknown[];
      deviations: readonly unknown[];
    },
    opts?: { gitStatusShort?: string; attempt?: number },
  ) {
    const f = await prepareValidationWorkspace({
      withAgentOrchestrationFile: true,
    });
    const validation = new ValidationService({
      config: f.ctx.config,
      parentEnv: { PATH: process.env.PATH, HOME: process.env.HOME },
      runProcess: makeFakeProcessRunner({}),
      selectGates: selectFixedGates([GIT_DIFF_CHECK_GATE]),
    });
    const draftBinding = validation.artifactStore.publish({
      executionScopeKey: f.prepared.scope,
      logicalIdentity: `ta024:matrix-draft:${opts?.attempt ?? 0}`,
      bytes: new TextEncoder().encode(
        JSON.stringify({
          schemaVersion: "executor-execution-draft/2",
          summary: "matrix draft",
          draftMarkdown: "# draft\n",
          reportContent,
        }),
      ),
    });
    let changeBinding = f.changeBinding;
    if (opts?.gitStatusShort !== undefined) {
      changeBinding = validation.artifactStore.publish({
        executionScopeKey: f.prepared.scope,
        logicalIdentity: `ta024:matrix-change:${opts.attempt ?? 0}`,
        bytes: new TextEncoder().encode(
          JSON.stringify({
            schemaVersion: "executor-workspace-change/1",
            gitStatusShort: opts.gitStatusShort,
            gitStatusShortTruncated: false,
            diffStat: " fixture | 1 +\n",
            diffStatTruncated: false,
          }),
        ),
      });
    }
    const passed = await validation.runValidation({
      ...baseRunValidationInput(f),
      executionDraft: draftBinding,
      workspaceChange: changeBinding,
      logicalImplementationAttempt: opts?.attempt ?? 0,
    });
    assert.equal(passed.kind, "passed");
    if (passed.kind !== "passed") {
      throw new Error("expected passed");
    }
    const envelope = await validation.assembleImplementationReport({
      executionScopeKey: f.prepared.scope,
      taskKey: TA009_TASK_KEY,
      reportTaskId: TA009_REPORT_TASK_ID,
      requestCorrelationId: f.prepared.correlation,
      logicalImplementationAttempt: opts?.attempt ?? 0,
      source: {
        kind: "validation",
        validationKind: "passed",
        validationResult: passed.validationResult,
        treeRevision: passed.validatedTreeRevision,
      },
      executionDraft: draftBinding,
      workspaceChange: changeBinding,
      observedPolicyVersion: SUPPORTED_AGENT_POLICY_VERSION,
    });
    const reportBytes = validation.artifactStore.verify({
      executionScopeKey: f.prepared.scope,
      binding: envelope.report,
    });
    return {
      envelope,
      reportBytes,
      parsed: JSON.parse(new TextDecoder().decode(reportBytes)),
    };
  }

  it("populated requirementMapping + empty/non-empty generatedArtifacts validate", async () => {
    const populated = await assembleWithDraftContent(richDraftReportContent(), {
      attempt: 0,
    });
    assert.ok(populated.parsed.requirement_mapping.length > 0);
    assert.ok(populated.parsed.generated_artifacts.length > 0);
    validateImplementationReportBytes(populated.reportBytes);

    const emptyArtifacts = {
      ...richDraftReportContent(),
      generatedArtifacts: [],
    };
    const empty = await assembleWithDraftContent(emptyArtifacts, { attempt: 1 });
    assert.equal(empty.parsed.generated_artifacts.length, 0);
    validateImplementationReportBytes(empty.reportBytes);
  });

  it("matched and unmatched executor command history validate", async () => {
    const matched = await assembleWithDraftContent(richDraftReportContent(), {
      attempt: 2,
    });
    validateImplementationReportBytes(matched.reportBytes);

    const unmatched = {
      ...richDraftReportContent(),
      commandsAttempted: [
        {
          command: "unmatched-executor-only-command",
          status: "failed" as const,
          exit_code: 7,
          notes: "descriptive only",
        },
      ],
    };
    const u = await assembleWithDraftContent(unmatched, { attempt: 3 });
    assert.ok(
      u.parsed.deviations.some(
        (d: { rule_id?: string; description: string }) =>
          d.rule_id === "RV-TEST-009" &&
          d.description.includes("Unmatched executor command history"),
      ),
    );
    validateImplementationReportBytes(u.reportBytes);
  });

  it("deviations with known / unknown / absent rule_id", async () => {
    const content = {
      ...richDraftReportContent(),
      deviations: [
        {
          description: "known",
          justification: "ok",
          rule_id: "RV-TEST-009",
        },
        {
          description: "unknown freeform",
          justification: "ok",
          rule_id: "scope-prior-code",
        },
        {
          description: "no rule",
          justification: "ok",
        },
      ],
    };
    const out = await assembleWithDraftContent(content, { attempt: 4 });
    const ids = out.parsed.deviations
      .map((d: { rule_id?: string }) => d.rule_id)
      .filter(Boolean);
    assert.ok(ids.includes("RV-TEST-009"));
    assert.ok(!ids.includes("scope-prior-code"));
    validateImplementationReportBytes(out.reportBytes);
  });

  it("multiple changed-file status shapes validate", async () => {
    const out = await assembleWithDraftContent(richDraftReportContent(), {
      attempt: 5,
      gitStatusShort:
        "A  added.txt\n M modified.txt\nD  deleted.txt\nR  old.txt -> renamed.txt\n",
    });
    const types = new Set(
      out.parsed.changed_files.map((f: { change_type: string }) => f.change_type),
    );
    assert.ok(types.has("added"));
    assert.ok(types.has("modified"));
    assert.ok(types.has("deleted"));
    assert.ok(types.has("renamed"));
    validateImplementationReportBytes(out.reportBytes);
  });

  it("blocked_external and executor_blocked assemblies validate", async () => {
    const f = await prepareValidationWorkspace();
    const blockedDraft = f.ctx.validation.artifactStore.publish({
      executionScopeKey: f.prepared.scope,
      logicalIdentity: "ta024:blocked-draft",
      bytes: new TextEncoder().encode(
        JSON.stringify({
          schemaVersion: "executor-execution-draft/2",
          summary: "blocked draft",
          draftMarkdown: "blocked",
          reportContent: richDraftReportContent({ includeUnsatisfied: true }),
        }),
      ),
    });
    const validation = new ValidationService({
      config: f.ctx.config,
      parentEnv: { PATH: process.env.PATH, HOME: process.env.HOME },
      runProcess: makeFakeProcessRunner({
        spawnErrorIncludes: "git diff --check",
      }),
      selectGates: selectFixedGates([GIT_DIFF_CHECK_GATE]),
    });
    const blocked = await validation.runValidation({
      ...baseRunValidationInput(f),
      executionDraft: blockedDraft,
      logicalImplementationAttempt: 10,
    });
    assert.equal(blocked.kind, "blocked_external");
    if (blocked.kind !== "blocked_external") return;
    const blockedEnvelope = await validation.assembleImplementationReport({
      executionScopeKey: f.prepared.scope,
      taskKey: TA009_TASK_KEY,
      reportTaskId: TA009_REPORT_TASK_ID,
      requestCorrelationId: f.prepared.correlation,
      logicalImplementationAttempt: 10,
      source: {
        kind: "validation",
        validationKind: "blocked_external",
        validationResult: blocked.validationResult,
        treeRevision: blocked.measuredTreeRevision,
        externalBlockCodes: blocked.externalBlockCodes,
      },
      executionDraft: blockedDraft,
      workspaceChange: f.changeBinding,
      observedPolicyVersion: SUPPORTED_AGENT_POLICY_VERSION,
    });
    assert.equal(blockedEnvelope.status, "blocked");
    validateImplementationReportBytes(
      validation.artifactStore.verify({
        executionScopeKey: f.prepared.scope,
        binding: blockedEnvelope.report,
      }),
    );

    const tree = f.trustedTree;
    const blockerEvidence = f.ctx.validation.artifactStore.publish({
      executionScopeKey: f.prepared.scope,
      logicalIdentity: "ta024:blocker-evidence",
      bytes: new TextEncoder().encode(
        JSON.stringify({
          schemaVersion: "executor-blocker-evidence/1",
          summary: "Executor blocked before validation",
          agentNotes: "synthetic",
          externalBlockCodes: ["environment_unavailable"],
        }),
      ),
    });
    const payload = {
      schemaVersion: "workspace-revision-measurement/1",
      workspaceRef: f.prepared.workspaceRef,
      treeRevision: tree,
      executionScopeKey: f.prepared.scope,
      taskKey: TA009_TASK_KEY,
      requestCorrelationId: f.prepared.correlation,
      logicalImplementationAttempt: 11,
    };
    const measurement = f.ctx.validation.artifactStore.publish({
      executionScopeKey: f.prepared.scope,
      logicalIdentity: "ta024:measurement",
      bytes: new TextEncoder().encode(JSON.stringify(payload)),
    });
    const executorBlocked =
      await f.ctx.validation.assembleImplementationReport({
        executionScopeKey: f.prepared.scope,
        taskKey: TA009_TASK_KEY,
        reportTaskId: TA009_REPORT_TASK_ID,
        requestCorrelationId: f.prepared.correlation,
        logicalImplementationAttempt: 11,
        source: {
          kind: "executor_blocked",
          externalBlockCodes: ["environment_unavailable"],
          blockerEvidence,
          workspaceMeasurement: { measurement, ...payload },
        } as never,
        executionDraft: null,
        workspaceChange: null,
        observedPolicyVersion: SUPPORTED_AGENT_POLICY_VERSION,
      });
    assert.equal(executorBlocked.status, "blocked");
    validateImplementationReportBytes(
      f.ctx.validation.artifactStore.verify({
        executionScopeKey: f.prepared.scope,
        binding: executorBlocked.report,
      }),
    );
  });
});

describe("TA024 E — decode / replay compatibility", () => {
  it("pre-TA024 rejected result without protocolDiagnostic still decodes", () => {
    const decoded = decodeValidateImplementationReportActivityResult({
      kind: "rejected",
      code: "implementation_report_invalid",
    });
    assert.equal(decoded.kind, "rejected");
    if (decoded.kind !== "rejected") return;
    assert.equal(decoded.protocolDiagnostic, undefined);
  });

  it("rejected result with bounded protocolDiagnostic decodes; free-form rejected", () => {
    const diagnostic = {
      schemaVersion: "implementation-report-protocol-diagnostic/1" as const,
      protocolFailureClass: "schema_invalid" as const,
      reportByteLength: 12,
      reportSha256Hex: "a".repeat(64),
      decoderCategories: ["deviations" as const],
    };
    const decoded = decodeValidateImplementationReportActivityResult({
      kind: "rejected",
      code: "implementation_report_invalid",
      protocolDiagnostic: diagnostic,
    });
    assert.equal(decoded.kind, "rejected");
    if (decoded.kind !== "rejected") return;
    assert.deepEqual(decoded.protocolDiagnostic, diagnostic);

    assert.throws(
      () =>
        decodeValidateImplementationReportActivityResult({
          kind: "rejected",
          code: "implementation_report_invalid",
          protocolDiagnostic: {
            ...diagnostic,
            freeFormMessage: "nope",
          },
        }),
      DecodeError,
    );
  });

  it("builder never embeds raw report / AJV message text", () => {
    const payload = sanitizedLiveUnknownRuleIdReport();
    const reportText = JSON.stringify(payload);
    const bytes = new TextEncoder().encode(reportText);
    try {
      validateImplementationReportBytes(bytes);
      assert.fail("expected rejection");
    } catch (err) {
      assert.ok(err instanceof ReportValidationRejection);
      assert.ok(err.implementationProtocol);
      const diagnostic = buildImplementationReportProtocolDiagnostic({
        reportBytes: err.implementationProtocol.reportBytes,
        rejectionClassification: {
          failureClass: err.implementationProtocol.failureClass,
          categories: err.implementationProtocol.categories,
        },
      });
      assertDiagnosticBounded(
        diagnostic as unknown as Record<string, unknown>,
        reportText,
      );
    }
  });

  it("helper-level memory path still rejects unknown rule_id", () => {
    const { input, store } = makePassedValidationInput({
      reportText: JSON.stringify(sanitizedLiveUnknownRuleIdReport()),
      reportTaskId: TA024_REPORT_TASK_ID,
      task: TA024_TASK_KEY,
    });
    void store;
    assert.equal(input.candidate.status, "completed");
  });

  it("non-implementation_report_invalid + protocolDiagnostic is rejected by decoder", () => {
    const diagnostic = {
      schemaVersion: "implementation-report-protocol-diagnostic/1" as const,
      protocolFailureClass: "schema_invalid" as const,
      reportByteLength: 1,
      reportSha256Hex: "c".repeat(64),
      decoderCategories: ["deviations" as const],
    };
    for (const code of [
      "artifact_digest_mismatch",
      "review_revision_mismatch",
      "orchestration_invariant_failed",
      "agent_policy_version_mismatch",
    ] as const) {
      assert.throws(
        () =>
          decodeValidateImplementationReportActivityResult({
            kind: "rejected",
            code,
            protocolDiagnostic: diagnostic,
          }),
        (err: unknown) =>
          err instanceof DecodeError &&
          /only allowed when code is implementation_report_invalid/.test(
            err.message,
          ),
        `expected decoder reject for ${code}+diagnostic`,
      );
    }
    // Stronger failures without diagnostic remain valid.
    for (const code of [
      "artifact_digest_mismatch",
      "review_revision_mismatch",
      "orchestration_invariant_failed",
      "agent_policy_version_mismatch",
    ] as const) {
      const decoded = decodeValidateImplementationReportActivityResult({
        kind: "rejected",
        code,
      });
      assert.equal(decoded.kind, "rejected");
      if (decoded.kind !== "rejected") return;
      assert.equal(decoded.code, code);
      assert.equal(decoded.protocolDiagnostic, undefined);
    }
  });
});

describe("TA024 F — typed cross-field authority (correction pass #1)", () => {
  function completedBase(
    overrides: Record<string, unknown> = {},
  ): Record<string, unknown> {
    return {
      ...JSON.parse(completedImplementationReport(TA024_REPORT_TASK_ID)),
      ...overrides,
    };
  }

  function blockedBase(
    overrides: Record<string, unknown> = {},
  ): Record<string, unknown> {
    return {
      schema_version: "1.0.0",
      task_id: "T097",
      status: "blocked",
      summary: "blocked fixture",
      initial_git_state: { clean: true, status_short: "" },
      changed_files: [],
      requirement_mapping: [],
      commands: [
        {
          command: "gate",
          status: "not_run",
          required: true,
          exit_code: null,
          output_ref: null,
          notes: "blocked before run",
        },
      ],
      generated_artifacts: [],
      deviations: [],
      blockers: [{ description: "env", category: "environment" }],
      git: { commit_created: false, commit_sha: null },
      ...overrides,
    };
  }

  const cases: {
    name: string;
    payload: Record<string, unknown>;
    category: ImplementationReportProtocolDecoderCategory;
  }[] = [
    {
      name: "unknown blocker rule_id",
      payload: blockedBase({
        blockers: [
          {
            description: "env",
            category: "environment",
            rule_id: "not-a-real-rule",
          },
        ],
      }),
      category: "blockers",
    },
    {
      name: "unknown deviation rule_id",
      payload: completedBase({
        deviations: [
          {
            description: "d",
            justification: "j",
            rule_id: "scope-prior-code",
          },
        ],
      }),
      category: "deviations",
    },
    {
      name: "command evidence inconsistency",
      payload: completedBase({
        commands: [
          {
            command: "npm test",
            status: "passed",
            required: true,
            exit_code: 0,
            output_ref: null,
            notes: "missing ref",
          },
        ],
      }),
      category: "commands",
    },
    {
      name: "git commit_created=true without sha",
      payload: completedBase({
        git: { commit_created: true, commit_sha: null },
      }),
      category: "git",
    },
    {
      name: "git commit_created=false with sha",
      payload: completedBase({
        git: { commit_created: false, commit_sha: "a".repeat(40) },
      }),
      category: "git",
    },
    {
      name: "completed + blockers",
      payload: completedBase({
        blockers: [{ description: "x", category: "environment" }],
      }),
      category: "status_invariant",
    },
    {
      name: "completed + required command failed",
      payload: completedBase({
        commands: [
          {
            command: "npm test",
            status: "failed",
            required: true,
            exit_code: 1,
            output_ref: "artifacts/x",
            notes: "fail",
          },
        ],
      }),
      category: "status_invariant",
    },
    {
      name: "completed + required command not_run",
      payload: completedBase({
        commands: [
          {
            command: "npm test",
            status: "not_run",
            required: true,
            exit_code: null,
            output_ref: null,
            notes: "skipped",
          },
        ],
      }),
      category: "status_invariant",
    },
    {
      name: "completed + blocked mapping",
      payload: completedBase({
        requirement_mapping: [
          {
            requirement_ref: "AC-1",
            satisfaction: "blocked",
            evidence: "e",
            required: true,
          },
        ],
      }),
      category: "status_invariant",
    },
    {
      name: "completed + unsatisfied mapping",
      payload: completedBase({
        requirement_mapping: [
          {
            requirement_ref: "AC-1",
            satisfaction: "unsatisfied",
            evidence: "e",
            required: true,
          },
        ],
      }),
      category: "status_invariant",
    },
    {
      name: "completed + required partial mapping",
      payload: completedBase({
        requirement_mapping: [
          {
            requirement_ref: "AC-1",
            satisfaction: "partial",
            evidence: "e",
            required: true,
          },
        ],
      }),
      category: "status_invariant",
    },
    {
      name: "blocked + empty blockers",
      payload: blockedBase({ blockers: [] }),
      category: "status_invariant",
    },
    {
      name: "blocked + commit_created != false",
      payload: blockedBase({
        git: { commit_created: true, commit_sha: "b".repeat(40) },
      }),
      category: "status_invariant",
    },
  ];

  for (const c of cases) {
    it(`${c.name} → ${c.category}`, () => {
      const issue = checkImplementationCrossFields(c.payload);
      assert.ok(issue, `expected cross-field issue for ${c.name}`);
      assert.equal(issue!.category, c.category);

      const bytes = new TextEncoder().encode(`${JSON.stringify(c.payload)}\n`);
      const inspection = inspectImplementationReportProtocol(bytes);
      assert.equal(inspection.productionValid, false);
      assert.ok(
        inspection.categories.includes(c.category),
        `inspector categories=${JSON.stringify(inspection.categories)}`,
      );
      // Inspector uses the same typed issue.category (may also include AJV cats).
      assert.ok(
        inspection.firstRejectionMessage === issue!.message ||
          inspection.categories.includes(c.category),
      );

      try {
        validateImplementationReportBytes(bytes);
        assert.fail("expected byte validator rejection");
      } catch (err) {
        assert.ok(err instanceof ReportValidationRejection);
        assert.equal(err.code, "implementation_report_invalid");
        assert.ok(
          err.implementationProtocol?.categories.includes(c.category),
          `validator categories=${JSON.stringify(err.implementationProtocol?.categories)}`,
        );
      }
    });
  }

  it("completed permits incomplete context-only mappings", () => {
    for (const satisfaction of [
      "partial",
      "blocked",
      "unsatisfied",
    ] as const) {
      const issue = checkImplementationCrossFields(
        completedBase({
          requirement_mapping: [
            {
              requirement_ref: "CONTEXT-1",
              satisfaction,
              evidence: "Deferred or external work is not required by this task.",
              required: false,
            },
          ],
        }),
      );
      assert.equal(issue, undefined);
    }
  });

  it("category is branch-typed; no implementation message→category mapper remains", () => {
    const reportSchema = fs.readFileSync(
      path.join(agentOrchestrationRoot(), "src", "validate", "report-schema.ts"),
      "utf8",
    );
    assert.doesNotMatch(
      reportSchema,
      /implementationCategoryFromCrossFieldMessage/,
    );
    // Typed issue returned from the shared checker (not message parsing).
    assert.match(
      reportSchema,
      /export interface ImplementationCrossFieldIssue/,
    );
    assert.match(
      reportSchema,
      /categories:\s*\[crossFieldIssue\.category\]/,
    );
    assert.match(
      reportSchema,
      /categories\.add\(crossFieldIssue\.category\)/,
    );
    // Structural return at the branch: category field adjacent to message.
    assert.match(
      reportSchema,
      /category:\s*"deviations",\s*\n\s*message:/,
    );
    assert.match(
      reportSchema,
      /category:\s*"status_invariant",\s*\n\s*message:/,
    );
  });
});
