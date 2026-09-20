/**
 * TA022 — Executor Outcome Contract Parity & Render Diagnostics.
 *
 * Proves production instruction and strict decoder stay contract-identical,
 * reproduces the live T097 string-shorthand failure, covers bounded
 * render_invalid diagnostics, and (correction pass #1) proves production
 * examples are task-isolated and policy-semantically valid.
 */

import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { describe, it } from "node:test";
import { decodeExecutionStageResult } from "../src/decode/stages.js";
import { DecodeError } from "../src/decode/errors.js";
import { buildCorrectionInstruction } from "../src/executor/correction-instruction.js";
import { buildExecutorInstruction } from "../src/executor/instruction.js";
import {
  buildCanonicalDraftReadyOutcomeExample,
  buildCanonicalPopulatedReportContent,
  buildExecutorOutcomeProtocolDescription,
} from "../src/executor/outcome-protocol.js";
import {
  classifyProtocolDecoderCategory,
  decodeAgentOutcome,
  executorOutcomeLeafName,
  readAgentOutcomeResult,
  readCursorFinalOutcome,
} from "../src/executor/outcome.js";
import {
  executorRenderDiagnosticRelativePath,
  persistExecutorRenderProtocolDiagnostic,
  readExecutorRenderProtocolDiagnostic,
} from "../src/executor/render-protocol-diagnostic.js";
import {
  buildExecutorProviderProcessDiagnostic,
  persistExecutorProviderProcessDiagnostic,
  readExecutorProviderProcessDiagnostic,
} from "../src/executor/process-failure-diagnostic.js";
import { ExecutorAttemptInterruptedError, FilesystemExecutorAttemptJournal } from "../src/executor/attempt-journal.js";
import { digestRunExecutorInput } from "../src/canonical/activity-input.js";
import { executorActivityKey } from "../src/pure/activity-keys.js";
import {
  makeExecutorService,
  prepareOwnedWorkspace,
  TA008_TASK_KEY,
} from "./helpers/ta008-fixtures.js";
import { binding } from "./helpers/ta011-fixtures.js";
import { makeTempStorageRoot } from "../src/storage/atomic-file.js";
import type { ExecutionScopeKey } from "../src/contracts/identifiers.js";
import type { RunExecutorInput } from "../src/contracts/executor.js";
import type { RunCorrectionInput } from "../src/contracts/executor.js";
import { SUPPORTED_AGENT_POLICY_VERSION } from "../src/contracts/enums.js";
import { isOrchestrationBoundaryError } from "../src/storage/errors.js";
import { resolveContainedPath } from "../src/storage/safe-path.js";

function baseInput(
  prepared: ReturnType<typeof prepareOwnedWorkspace>,
  overrides?: Partial<RunExecutorInput>,
): RunExecutorInput {
  return {
    workspaceRef: prepared.workspaceRef,
    executionScopeKey: prepared.scope,
    taskKey: TA008_TASK_KEY,
    requestCorrelationId: prepared.correlation,
    logicalImplementationAttempt: 0,
    renderAttempt: 0,
    agentPolicyVersion: SUPPORTED_AGENT_POLICY_VERSION,
    ...overrides,
  };
}

function extractProtocolSection(instruction: string): string {
  const marker = "=== CANONICAL OUTCOME CONTRACT";
  const idx = instruction.indexOf(marker);
  assert.ok(idx >= 0, "instruction must include canonical outcome contract");
  const endFrozen = instruction.indexOf("=== TRUSTED FROZEN TASK DEFINITION ===");
  const endCorrection = instruction.indexOf("=== CORRECTION MODE");
  let end = instruction.length;
  if (endFrozen >= 0) end = Math.min(end, endFrozen);
  if (endCorrection >= 0) end = Math.min(end, endCorrection);
  return instruction.slice(idx, end).trimEnd();
}

/** Extract the populated JSON example embedded in a production instruction. */
function extractPopulatedExampleFromInstruction(instruction: string): unknown {
  const startMarker =
    "not foreign-task authority:\n";
  const start = instruction.indexOf(startMarker);
  assert.ok(start >= 0, "instruction must introduce the populated example");
  const jsonStart = start + startMarker.length;
  const endMarker = "\nFor outcome blocked";
  const end = instruction.indexOf(endMarker, jsonStart);
  assert.ok(end > jsonStart, "instruction must end the populated example");
  return JSON.parse(instruction.slice(jsonStart, end));
}

function assertExamplePolicySemantics(example: unknown, taskKey: string): void {
  const text = JSON.stringify(example);
  assert.doesNotMatch(text, /"generator_command":\s*"manual"/);
  assert.doesNotMatch(text, /migrations\/0007/);
  assert.doesNotMatch(text, /ADR-0007/i);
  assert.doesNotMatch(text, /migration and ADR/i);
  assert.doesNotMatch(text, /npm --prefix agent-orchestration/);
  assert.doesNotMatch(text, /agent-orchestration run test/);
  assert.match(text, /"path":\s*"generated\/example\.json"/);
  assert.match(text, /"generator_command":\s*"example-generator --write"/);
  assert.match(text, /"command":\s*"example-required-test-command"/);
  const parsed = example as {
    reportContent: {
      commandsAttempted: Array<{
        command: string;
        status: string;
        notes: string;
      }>;
      generatedArtifacts: Array<{ path: string; generator_command?: string }>;
      requirementMapping: Array<{ requirement_ref: string }>;
    };
  };
  assert.equal(
    parsed.reportContent.requirementMapping[0]?.requirement_ref,
    taskKey,
  );
  const gitDiff = parsed.reportContent.commandsAttempted.find(
    (c) => c.command === "git diff --check",
  );
  assert.ok(gitDiff);
  assert.equal(gitDiff.status, "passed");
  // No repository-mandatory gate may be recorded as not_run.
  for (const cmd of parsed.reportContent.commandsAttempted) {
    if (cmd.command === "git diff --check") {
      assert.notEqual(cmd.status, "not_run");
    }
    // Only git diff --check may be a real repository-global policy command.
    if (cmd.command !== "git diff --check") {
      assert.match(cmd.command, /^example-/);
    }
  }
  const notRun = parsed.reportContent.commandsAttempted.find(
    (c) => c.status === "not_run",
  );
  assert.ok(notRun);
  assert.match(notRun.notes, /OPTIONAL/i);
  assert.notEqual(notRun.command, "git diff --check");
  const gen = parsed.reportContent.generatedArtifacts[0];
  assert.ok(gen);
  assert.equal(gen.path, "generated/example.json");
  assert.equal(gen.generator_command, "example-generator --write");
}

function assertNoUnrelatedOrchestrationCommands(instruction: string): void {
  assert.doesNotMatch(instruction, /npm --prefix agent-orchestration/);
  assert.doesNotMatch(instruction, /agent-orchestration run test:unit/);
  assert.doesNotMatch(instruction, /cargo test --profile_postgres/);
  assert.match(instruction, /example-required-test-command/);
  assert.match(
    instruction,
    /SYNTHETIC schema placeholders only|SYNTHETIC schema example only/,
  );
}

describe("TA022 A — canonical contract parity", () => {
  it("instructs draft_ready reports not to require deferred partial work", () => {
    const protocol = buildExecutorOutcomeProtocolDescription(
      ".lewo-executor-outcome-v2-0-0.json",
      "t149",
    );
    assert.match(
      protocol,
      /partial, unsatisfied, or blocked requirementMapping entry MUST NEVER have\n\s+required:true in draft_ready/,
    );
    assert.match(
      protocol,
      /deferred,\n\s+neighboring, or future-task work is context-only: record it as\n\s+required:false/,
    );
  });

  it("populated prompt-conforming outcome is accepted by decodeAgentOutcome", () => {
    const example = buildCanonicalDraftReadyOutcomeExample("t097");
    const decoded = decodeAgentOutcome(example);
    assert.equal(decoded.outcome, "draft_ready");
    if (decoded.outcome !== "draft_ready") return;
    assert.equal(
      decoded.reportContent.schemaVersion,
      "executor-draft-report-content/1",
    );
    assert.ok(decoded.reportContent.initialGitObservation !== null);
    assert.ok(decoded.reportContent.requirementMapping.length >= 1);
    assert.ok(decoded.reportContent.commandsAttempted.length >= 1);
    assert.ok(decoded.reportContent.generatedArtifacts.length >= 1);
    assert.ok(decoded.reportContent.deviations.length >= 1);
    assert.deepEqual(
      decoded.reportContent.requirementMapping,
      buildCanonicalPopulatedReportContent("t097").requirementMapping,
    );
  });

  it("production instruction embeds shared protocol description and populated example", () => {
    const ctx = makeExecutorService({ mode: "draft_ready" });
    const prepared = prepareOwnedWorkspace(ctx);
    const input = baseInput(prepared, { taskKey: "t097" });
    const instruction = buildExecutorInstruction(input);
    const leaf = executorOutcomeLeafName({
      logicalImplementationAttempt: input.logicalImplementationAttempt,
      renderAttempt: input.renderAttempt,
    });
    const shared = buildExecutorOutcomeProtocolDescription(leaf, "t097");
    assert.ok(instruction.includes(shared));
    assert.match(instruction, /Scalar\/string shorthand entries in arrays are INVALID/);
    assert.match(instruction, /requirement_ref/);
    assert.match(instruction, /"satisfaction": "satisfied"/);
    assert.match(instruction, /INVALID: "requirementMapping": \["prose description"\]/);
    assert.match(
      instruction,
      /partial, unsatisfied, or blocked requirementMapping entry MUST NEVER have/,
    );
    assert.match(instruction, /required:true in draft_ready/);
    assert.match(instruction, /INVALID: "deviations": \["prose"\]/);
    assert.match(instruction, /Complete non-empty draft_ready example/);
    assert.ok(
      instruction.includes('"schemaVersion": "executor-draft-report-content/1"'),
    );
    assert.match(instruction, /"requirement_ref": "t097"/);
    assert.match(instruction, /"action": "regenerated"/);
    assert.match(instruction, /"justification":/);
    assert.match(
      instruction,
      /generatedArtifacts describes GENERATOR-PRODUCED artifacts only/,
    );
  });

  it("correction instruction shares identical protocol description with executor", () => {
    const ctx = makeExecutorService({ mode: "draft_ready" });
    const prepared = prepareOwnedWorkspace(ctx);
    const execInput: RunExecutorInput = baseInput(prepared, {
      taskKey: "t098",
    });
    const correctionInput: RunCorrectionInput = {
      ...execInput,
      trigger: {
        kind: "validation_failed",
        validationResult: binding("v1", "11"),
        priorDraft: binding("d1", "22"),
      },
    };
    const executorInstruction = buildExecutorInstruction(execInput);
    const correctionInstruction = buildCorrectionInstruction({
      correction: correctionInput,
      evidenceTexts: { primary: "validation evidence", secondary: "draft evidence" },
    });
    const execProtocol = extractProtocolSection(executorInstruction);
    const corrProtocol = extractProtocolSection(correctionInstruction);
    assert.equal(corrProtocol, execProtocol);
  });

  it("t098 executor instruction example has no foreign T097/product contamination", () => {
    const ctx = makeExecutorService({ mode: "draft_ready" });
    const prepared = prepareOwnedWorkspace(ctx);
    const instruction = buildExecutorInstruction(
      baseInput(prepared, { taskKey: "t098" }),
    );
    assert.equal(instruction.includes("T097"), false);
    assert.equal(instruction.includes("t097"), false);
    assert.doesNotMatch(instruction, /ADR-0007/i);
    assert.doesNotMatch(instruction, /migrations\/0007/);
    assert.doesNotMatch(instruction, /migration and ADR/i);
    assert.doesNotMatch(instruction, /"generator_command": "manual"/);
    assertNoUnrelatedOrchestrationCommands(instruction);
    const example = extractPopulatedExampleFromInstruction(instruction);
    assertExamplePolicySemantics(example, "t098");
  });

  it("t098 correction instruction likewise has no T097 contamination", () => {
    const ctx = makeExecutorService({ mode: "draft_ready" });
    const prepared = prepareOwnedWorkspace(ctx);
    const correctionInput: RunCorrectionInput = {
      ...baseInput(prepared, { taskKey: "t098" }),
      trigger: {
        kind: "validation_failed",
        validationResult: binding("v1", "11"),
        priorDraft: binding("d1", "22"),
      },
    };
    const instruction = buildCorrectionInstruction({
      correction: correctionInput,
      evidenceTexts: { primary: "validation evidence", secondary: "draft evidence" },
    });
    assert.equal(instruction.includes("T097"), false);
    assert.equal(instruction.includes("t097"), false);
    assert.doesNotMatch(instruction, /ADR-0007/i);
    assert.doesNotMatch(instruction, /migrations\/0007/);
    assert.doesNotMatch(instruction, /"generator_command": "manual"/);
    assertNoUnrelatedOrchestrationCommands(instruction);
    const example = extractPopulatedExampleFromInstruction(instruction);
    assertExamplePolicySemantics(example, "t098");
  });

  it("t097 and t098 production instructions contain no unrelated orchestration commands", () => {
    const ctx = makeExecutorService({ mode: "draft_ready" });
    const prepared = prepareOwnedWorkspace(ctx);
    for (const taskKey of ["t097", "t098"] as const) {
      const executorInstruction = buildExecutorInstruction(
        baseInput(prepared, { taskKey }),
      );
      assertNoUnrelatedOrchestrationCommands(executorInstruction);
      const correctionInstruction = buildCorrectionInstruction({
        correction: {
          ...baseInput(prepared, { taskKey }),
          trigger: {
            kind: "validation_failed",
            validationResult: binding("v1", "11"),
            priorDraft: binding("d1", "22"),
          },
        },
        evidenceTexts: {
          primary: "validation evidence",
          secondary: "draft evidence",
        },
      });
      assertNoUnrelatedOrchestrationCommands(correctionInstruction);
    }
  });

  it("actual production prompts for t097 and t098 decode via extracted examples", () => {
    const ctx = makeExecutorService({ mode: "draft_ready" });
    const prepared = prepareOwnedWorkspace(ctx);
    for (const taskKey of ["t097", "t098"] as const) {
      const execInput = baseInput(prepared, { taskKey });
      const executorInstruction = buildExecutorInstruction(execInput);
      const extracted = extractPopulatedExampleFromInstruction(executorInstruction);
      assertExamplePolicySemantics(extracted, taskKey);
      const decoded = decodeAgentOutcome(extracted);
      assert.equal(decoded.outcome, "draft_ready");

      const correctionInstruction = buildCorrectionInstruction({
        correction: {
          ...execInput,
          trigger: {
            kind: "validation_failed",
            validationResult: binding("v1", "11"),
            priorDraft: binding("d1", "22"),
          },
        },
        evidenceTexts: {
          primary: "validation evidence",
          secondary: "draft evidence",
        },
      });
      const corrExtracted =
        extractPopulatedExampleFromInstruction(correctionInstruction);
      assert.deepEqual(corrExtracted, extracted);
      assert.equal(decodeAgentOutcome(corrExtracted).outcome, "draft_ready");
      // Protocol sections byte-identical for same taskKey + leaf identity.
      assert.equal(
        extractProtocolSection(correctionInstruction),
        extractProtocolSection(executorInstruction),
      );
    }
  });
});

describe("TA022 B — live T097 incident regressions (strict decoder retained)", () => {
  it("Cursor final result fallback rejects incomplete and unsuccessful CLI envelopes", () => {
    const valid = Buffer.from(JSON.stringify({
      type: "result",
      subtype: "success",
      is_error: false,
      result: JSON.stringify(buildCanonicalDraftReadyOutcomeExample("t097")),
    }));
    const capture = (bytes: Uint8Array, truncated: boolean) => ({
      bytes,
      truncated,
      capturedByteLength: bytes.byteLength,
      observedByteLength: bytes.byteLength,
    });
    assert.equal(readCursorFinalOutcome(capture(valid, false))?.outcome, "draft_ready");
    assert.equal(readCursorFinalOutcome(capture(valid, true)), null);
    const failed = Buffer.from(JSON.stringify({
      type: "result",
      subtype: "error",
      is_error: true,
      result: JSON.stringify(buildCanonicalDraftReadyOutcomeExample("t097")),
    }));
    assert.equal(readCursorFinalOutcome(capture(failed, false)), null);
    const schemaInvalid = Buffer.from(JSON.stringify({
      type: "result",
      subtype: "success",
      is_error: false,
      result: JSON.stringify({ schemaVersion: "executor-agent-outcome/2", outcome: "draft_ready" }),
    }));
    assert.equal(readCursorFinalOutcome(capture(schemaInvalid, false)), null);
  });
  it("rejects requirementMapping string shorthand (live incident shape)", () => {
    assert.throws(
      () =>
        decodeAgentOutcome({
          schemaVersion: "executor-agent-outcome/2",
          outcome: "draft_ready",
          summary: "T097 draft",
          draftMarkdown: "# draft\n",
          externalBlockCodes: [],
          reportContent: {
            ...buildCanonicalPopulatedReportContent("t097"),
            requirementMapping: [
              "T097 migration and ADR-0007 fail-fast policy: implemented",
            ],
          },
        }),
      DecodeError,
    );
  });

  it("rejects deviations string shorthand", () => {
    assert.throws(
      () =>
        decodeAgentOutcome({
          schemaVersion: "executor-agent-outcome/2",
          outcome: "draft_ready",
          summary: "T097 draft",
          draftMarkdown: "# draft\n",
          externalBlockCodes: [],
          reportContent: {
            ...buildCanonicalPopulatedReportContent("t097"),
            deviations: ["touched prior helper for task needs"],
          },
        }),
      DecodeError,
    );
  });
});

describe("TA022 C — render_invalid diagnostics", () => {
  it("plain pre-TA022 { kind: render_invalid } still decodes", () => {
    const decoded = decodeExecutionStageResult({ kind: "render_invalid" });
    assert.equal(decoded.kind, "render_invalid");
    if (decoded.kind !== "render_invalid") return;
    assert.equal(decoded.protocolDiagnostic, undefined);
  });

  it("render_invalid with bounded protocolDiagnostic decodes", () => {
    const diagnostic = {
      schemaVersion: "executor-render-protocol-diagnostic/1" as const,
      logicalImplementationAttempt: 0,
      renderAttempt: 1,
      protocolFailureClass: "schema_invalid" as const,
      outcomeByteLength: 128,
      outcomeSha256Hex: "a".repeat(64),
      decoderCategory: "requirement_mapping" as const,
    };
    const decoded = decodeExecutionStageResult({
      kind: "render_invalid",
      protocolDiagnostic: diagnostic,
    });
    assert.equal(decoded.kind, "render_invalid");
    if (decoded.kind !== "render_invalid") return;
    assert.deepEqual(decoded.protocolDiagnostic, diagnostic);
  });

  it("rejects unbounded free-form reason on render_invalid", () => {
    assert.throws(
      () =>
        decodeExecutionStageResult({
          kind: "render_invalid",
          reason: "executor outcome schema invalid with secrets",
        }),
      DecodeError,
    );
  });

  it("exit 0 without outcome → outcome_missing diagnostic + durable persist", async () => {
    const ctx = makeExecutorService({ mode: "exit_zero_no_outcome" });
    const prepared = prepareOwnedWorkspace(ctx);
    const input = baseInput(prepared);
    const result = await ctx.executor.runExecutor(input);
    assert.equal(result.kind, "render_invalid");
    if (result.kind !== "render_invalid") return;
    assert.ok(result.protocolDiagnostic);
    assert.equal(result.protocolDiagnostic.protocolFailureClass, "outcome_missing");
    assert.equal(result.protocolDiagnostic.logicalImplementationAttempt, 0);
    assert.equal(result.protocolDiagnostic.renderAttempt, 0);
    assert.equal(result.protocolDiagnostic.outcomeByteLength, null);
    assert.equal(result.protocolDiagnostic.outcomeSha256Hex, null);
    assert.equal(result.protocolDiagnostic.decoderCategory, null);

    const durable = readExecutorRenderProtocolDiagnostic({
      storageRoot: ctx.config.capabilities.executorAttemptsRoot,
      executionScopeKey: prepared.scope,
      logicalImplementationAttempt: 0,
      renderAttempt: 0,
    });
    assert.deepEqual(durable, result.protocolDiagnostic);
  });

  it("schema-invalid outcome → schema_invalid + requirement_mapping category", async () => {
    const root = makeTempStorageRoot("lewo-ta022-schema-");
    const worktree = path.join(root, "wt");
    fs.mkdirSync(worktree, { recursive: true });
    const leaf = executorOutcomeLeafName({
      logicalImplementationAttempt: 0,
      renderAttempt: 0,
    });
    const invalid = {
      schemaVersion: "executor-agent-outcome/2",
      outcome: "draft_ready",
      summary: "invalid mapping",
      draftMarkdown: "# draft\n",
      externalBlockCodes: [],
      reportContent: {
        ...buildCanonicalPopulatedReportContent("t097"),
        requirementMapping: ["prose shorthand"],
      },
    };
    const text = `${JSON.stringify(invalid)}\n`;
    fs.writeFileSync(path.join(worktree, leaf), text, "utf8");
    const read = readAgentOutcomeResult({
      workspaceAbsPath: worktree,
      relativeLeafName: leaf,
    });
    assert.equal(read.kind, "protocol_invalid");
    if (read.kind !== "protocol_invalid") return;
    assert.equal(read.protocolFailureClass, "schema_invalid");
    assert.equal(read.decoderCategory, "requirement_mapping");
    assert.equal(read.outcomeByteLength, Buffer.byteLength(text));
    assert.ok(read.outcomeSha256Hex !== null);
    assert.match(read.outcomeSha256Hex!, /^[0-9a-f]{64}$/);
    // Must not surface DecodeError message text as persisted fields.
    assert.ok(!("reason" in read));
  });

  it("malformed JSON → malformed_json class", () => {
    const root = makeTempStorageRoot("lewo-ta022-malformed-");
    const worktree = path.join(root, "wt");
    fs.mkdirSync(worktree, { recursive: true });
    const leaf = executorOutcomeLeafName({
      logicalImplementationAttempt: 0,
      renderAttempt: 1,
    });
    fs.writeFileSync(path.join(worktree, leaf), "{not-json", "utf8");
    const read = readAgentOutcomeResult({
      workspaceAbsPath: worktree,
      relativeLeafName: leaf,
    });
    assert.equal(read.kind, "protocol_invalid");
    if (read.kind !== "protocol_invalid") return;
    assert.equal(read.protocolFailureClass, "malformed_json");
    assert.equal(read.decoderCategory, null);
    assert.ok((read.outcomeByteLength ?? 0) > 0);
  });

  it("classifyProtocolDecoderCategory stays on closed labels", () => {
    assert.equal(
      classifyProtocolDecoderCategory(
        "executorAgentOutcome.reportContent.requirementMapping[0] must be a non-null object",
      ),
      "requirement_mapping",
    );
    assert.equal(
      classifyProtocolDecoderCategory(
        "executorAgentOutcome.reportContent.deviations[0] must be a non-null object",
      ),
      "deviations",
    );
    assert.equal(
      classifyProtocolDecoderCategory("executorAgentOutcome.outcome invalid"),
      "outcome_envelope",
    );
  });

  it("durable diagnostic never contains raw outcome body", () => {
    const root = makeTempStorageRoot("lewo-ta022-persist-");
    const scope = "A".repeat(52) as ExecutionScopeKey;
    const diagnostic = {
      schemaVersion: "executor-render-protocol-diagnostic/1" as const,
      logicalImplementationAttempt: 0,
      renderAttempt: 0,
      protocolFailureClass: "schema_invalid" as const,
      outcomeByteLength: 42,
      outcomeSha256Hex: "c".repeat(64),
      decoderCategory: "deviations" as const,
    };
    persistExecutorRenderProtocolDiagnostic({
      storageRoot: root,
      executionScopeKey: scope,
      diagnostic,
    });
    const durable = readExecutorRenderProtocolDiagnostic({
      storageRoot: root,
      executionScopeKey: scope,
      logicalImplementationAttempt: 0,
      renderAttempt: 0,
    });
    assert.deepEqual(durable, diagnostic);
    const serialized = JSON.stringify(durable);
    assert.doesNotMatch(serialized, /requirementMapping/);
    assert.doesNotMatch(serialized, /draftMarkdown/);
    assert.doesNotMatch(serialized, /SECRET|token|password/i);
  });

  it("provider-process diagnostic records only bounded process metadata", () => {
    const root = makeTempStorageRoot("lewo-ta022-process-");
    const scope = "P".repeat(52) as ExecutionScopeKey;
    const diagnostic = buildExecutorProviderProcessDiagnostic({
      logicalImplementationAttempt: 1,
      renderAttempt: 0,
      processResult: {
        exitCode: 3,
        signal: null,
        terminationReason: "exit",
        spawned: true,
        stdout: {
          bytes: new TextEncoder().encode("provider says SECRET=value"),
          capturedByteLength: 26,
          observedByteLength: 26,
          truncated: false,
        },
        stderr: {
          bytes: new Uint8Array(),
          capturedByteLength: 0,
          observedByteLength: 0,
          truncated: false,
        },
      },
    });
    persistExecutorProviderProcessDiagnostic({
      storageRoot: root,
      executionScopeKey: scope,
      diagnostic,
    });
    const durable = readExecutorProviderProcessDiagnostic({
      storageRoot: root,
      executionScopeKey: scope,
      logicalImplementationAttempt: 1,
      renderAttempt: 0,
    });
    assert.deepEqual(durable, diagnostic);
    assert.equal(durable?.exitCode, 3);
    assert.doesNotMatch(JSON.stringify(durable), /SECRET|provider says/);
  });
});

describe("TA022 D — diagnostic durability (no silent overwrite)", () => {
  const baseDiagnostic = {
    schemaVersion: "executor-render-protocol-diagnostic/1" as const,
    logicalImplementationAttempt: 2,
    renderAttempt: 1,
    protocolFailureClass: "schema_invalid" as const,
    outcomeByteLength: 99,
    outcomeSha256Hex: "d".repeat(64),
    decoderCategory: "requirement_mapping" as const,
  };

  it("identical diagnostic persistence twice is retry-safe / idempotent", () => {
    const root = makeTempStorageRoot("lewo-ta022-diag-same-");
    const scope = "B".repeat(52) as ExecutionScopeKey;
    persistExecutorRenderProtocolDiagnostic({
      storageRoot: root,
      executionScopeKey: scope,
      diagnostic: baseDiagnostic,
    });
    persistExecutorRenderProtocolDiagnostic({
      storageRoot: root,
      executionScopeKey: scope,
      diagnostic: { ...baseDiagnostic },
    });
    const durable = readExecutorRenderProtocolDiagnostic({
      storageRoot: root,
      executionScopeKey: scope,
      logicalImplementationAttempt: 2,
      renderAttempt: 1,
    });
    assert.deepEqual(durable, baseDiagnostic);
  });

  it("conflicting diagnostic for the same leaf fails closed (no overwrite)", () => {
    const root = makeTempStorageRoot("lewo-ta022-diag-conflict-");
    const scope = "C".repeat(52) as ExecutionScopeKey;
    persistExecutorRenderProtocolDiagnostic({
      storageRoot: root,
      executionScopeKey: scope,
      diagnostic: baseDiagnostic,
    });
    assert.throws(
      () =>
        persistExecutorRenderProtocolDiagnostic({
          storageRoot: root,
          executionScopeKey: scope,
          diagnostic: {
            ...baseDiagnostic,
            protocolFailureClass: "malformed_json",
            decoderCategory: null,
          },
        }),
      (err: unknown) =>
        isOrchestrationBoundaryError(err) &&
        err.code === "orchestration_invariant_failed",
    );
    const durable = readExecutorRenderProtocolDiagnostic({
      storageRoot: root,
      executionScopeKey: scope,
      logicalImplementationAttempt: 2,
      renderAttempt: 1,
    });
    assert.deepEqual(durable, baseDiagnostic);
  });

  it("corrupt persisted diagnostic fails closed on read", () => {
    const root = makeTempStorageRoot("lewo-ta022-diag-corrupt-");
    const scope = "D".repeat(52) as ExecutionScopeKey;
    persistExecutorRenderProtocolDiagnostic({
      storageRoot: root,
      executionScopeKey: scope,
      diagnostic: baseDiagnostic,
    });
    const relative = executorRenderDiagnosticRelativePath({
      executionScopeKey: scope,
      logicalImplementationAttempt: 2,
      renderAttempt: 1,
    });
    const abs = resolveContainedPath(root, relative.split("/"));
    // Bypass publish API to simulate on-disk corruption (mode may be 0440).
    fs.chmodSync(abs, 0o600);
    fs.writeFileSync(abs, "{not-a-valid-diagnostic\n", "utf8");
    fs.chmodSync(abs, 0o440);
    assert.throws(
      () =>
        readExecutorRenderProtocolDiagnostic({
          storageRoot: root,
          executionScopeKey: scope,
          logicalImplementationAttempt: 2,
          renderAttempt: 1,
        }),
      (err: unknown) =>
        isOrchestrationBoundaryError(err) &&
        err.code === "orchestration_invariant_failed" &&
        /corrupt/.test(err.message),
    );
  });

  it("crash window: existing diagnostic + physical claim blocks re-spawn before idempotency commit", () => {
    /**
     * Production ordering: claimPhysicalAttempt → spawn → persist diagnostic →
     * idempotency commit. After spawn, a crash before commit leaves the claim
     * held. Retry hits claimPhysicalAttempt and fails closed — it never re-enters
     * persist. Combined with atomicPublishBytes same-byte reuse, this proves
     * silent last-writer-wins cannot occur for the same (logical, render) leaf.
     */
    const root = makeTempStorageRoot("lewo-ta022-diag-crash-");
    const ctx = makeExecutorService({ mode: "draft_ready" });
    const prepared = prepareOwnedWorkspace(ctx);
    const input = baseInput(prepared, {
      logicalImplementationAttempt: 3,
      renderAttempt: 2,
    });
    const diagnostic = {
      ...baseDiagnostic,
      logicalImplementationAttempt: 3,
      renderAttempt: 2,
    };
    // Simulate durable diagnostic written before Activity idempotency commit.
    persistExecutorRenderProtocolDiagnostic({
      storageRoot: root,
      executionScopeKey: prepared.scope,
      diagnostic,
    });
    const journal = new FilesystemExecutorAttemptJournal(root);
    const key = executorActivityKey({
      executionScopeKey: prepared.scope,
      logicalImplementationAttempt: input.logicalImplementationAttempt,
      renderAttempt: input.renderAttempt,
    });
    const digest = digestRunExecutorInput(input);
    journal.claimPhysicalAttempt({
      executionScopeKey: prepared.scope,
      idempotencyKey: key,
      canonicalInputDigest: digest,
    });
    // Retry after crash: same claim identity refuses duplicate spawn.
    assert.throws(
      () =>
        journal.claimPhysicalAttempt({
          executionScopeKey: prepared.scope,
          idempotencyKey: key,
          canonicalInputDigest: digest,
        }),
      (err: unknown) =>
        err instanceof ExecutorAttemptInterruptedError &&
        /already claimed|refusing duplicate/.test(err.message),
    );
    // Pre-existing diagnostic remains intact and same-value persist is idempotent.
    persistExecutorRenderProtocolDiagnostic({
      storageRoot: root,
      executionScopeKey: prepared.scope,
      diagnostic,
    });
    assert.deepEqual(
      readExecutorRenderProtocolDiagnostic({
        storageRoot: root,
        executionScopeKey: prepared.scope,
        logicalImplementationAttempt: 3,
        renderAttempt: 2,
      }),
      diagnostic,
    );
  });
});

describe("TA022 E — diagnostic absence vs corruption / path integrity", () => {
  const baseDiagnostic = {
    schemaVersion: "executor-render-protocol-diagnostic/1" as const,
    logicalImplementationAttempt: 4,
    renderAttempt: 0,
    protocolFailureClass: "outcome_missing" as const,
    outcomeByteLength: null,
    outcomeSha256Hex: null,
    decoderCategory: null,
  };

  function readIds(scope: ExecutionScopeKey, root: string) {
    return readExecutorRenderProtocolDiagnostic({
      storageRoot: root,
      executionScopeKey: scope,
      logicalImplementationAttempt: baseDiagnostic.logicalImplementationAttempt,
      renderAttempt: baseDiagnostic.renderAttempt,
    });
  }

  it("A1. diagnostic never created → read returns null", () => {
    const root = makeTempStorageRoot("lewo-ta022-diag-absent-");
    const scope = "E".repeat(52) as ExecutionScopeKey;
    assert.equal(readIds(scope, root), null);
  });

  it("A2. valid persisted diagnostic → reads successfully", () => {
    const root = makeTempStorageRoot("lewo-ta022-diag-valid-");
    const scope = "F".repeat(52) as ExecutionScopeKey;
    persistExecutorRenderProtocolDiagnostic({
      storageRoot: root,
      executionScopeKey: scope,
      diagnostic: baseDiagnostic,
    });
    assert.deepEqual(readIds(scope, root), baseDiagnostic);
  });

  it("A3. leaf replaced with symlink escape → fail closed (not null)", () => {
    const root = makeTempStorageRoot("lewo-ta022-diag-leaf-link-");
    const outside = makeTempStorageRoot("lewo-ta022-diag-leaf-out-");
    const scope = "G".repeat(52) as ExecutionScopeKey;
    persistExecutorRenderProtocolDiagnostic({
      storageRoot: root,
      executionScopeKey: scope,
      diagnostic: baseDiagnostic,
    });
    const relative = executorRenderDiagnosticRelativePath({
      executionScopeKey: scope,
      logicalImplementationAttempt: baseDiagnostic.logicalImplementationAttempt,
      renderAttempt: baseDiagnostic.renderAttempt,
    });
    const leafAbs = resolveContainedPath(root, relative.split("/"));
    const secret = path.join(outside, "secret-diagnostic.json");
    fs.writeFileSync(
      secret,
      `${JSON.stringify({ ...baseDiagnostic, outcomeByteLength: 999 })}\n`,
      "utf8",
    );
    fs.chmodSync(leafAbs, 0o600);
    fs.unlinkSync(leafAbs);
    fs.symlinkSync(secret, leafAbs);
    assert.throws(
      () => readIds(scope, root),
      (err: unknown) =>
        isOrchestrationBoundaryError(err) &&
        err.code === "orchestration_invariant_failed",
    );
    // Outside content must not have been accepted as a diagnostic read.
    assert.equal(fs.readFileSync(secret, "utf8").includes("999"), true);
  });

  it("A4. diagnostic parent dir replaced with symlink escape → fail closed", () => {
    const root = makeTempStorageRoot("lewo-ta022-diag-parent-link-");
    const outside = makeTempStorageRoot("lewo-ta022-diag-parent-out-");
    const scope = "H".repeat(52) as ExecutionScopeKey;
    persistExecutorRenderProtocolDiagnostic({
      storageRoot: root,
      executionScopeKey: scope,
      diagnostic: baseDiagnostic,
    });
    const relative = executorRenderDiagnosticRelativePath({
      executionScopeKey: scope,
      logicalImplementationAttempt: baseDiagnostic.logicalImplementationAttempt,
      renderAttempt: baseDiagnostic.renderAttempt,
    });
    const segments = relative.split("/");
    const diagDirAbs = resolveContainedPath(root, segments.slice(0, -1));
    const outsideDir = path.join(outside, "executor-render-diagnostics");
    fs.mkdirSync(outsideDir, { recursive: true, mode: 0o750 });
    fs.renameSync(
      path.join(diagDirAbs, segments[segments.length - 1]!),
      path.join(outsideDir, segments[segments.length - 1]!),
    );
    fs.rmdirSync(diagDirAbs);
    fs.symlinkSync(outsideDir, diagDirAbs);
    assert.throws(
      () => readIds(scope, root),
      (err: unknown) =>
        isOrchestrationBoundaryError(err) &&
        err.code === "orchestration_invariant_failed",
    );
  });

  it("A5. corrupt JSON/shape remains fail closed", () => {
    const root = makeTempStorageRoot("lewo-ta022-diag-shape-");
    const scope = "I".repeat(52) as ExecutionScopeKey;
    persistExecutorRenderProtocolDiagnostic({
      storageRoot: root,
      executionScopeKey: scope,
      diagnostic: baseDiagnostic,
    });
    const relative = executorRenderDiagnosticRelativePath({
      executionScopeKey: scope,
      logicalImplementationAttempt: baseDiagnostic.logicalImplementationAttempt,
      renderAttempt: baseDiagnostic.renderAttempt,
    });
    const abs = resolveContainedPath(root, relative.split("/"));
    fs.chmodSync(abs, 0o600);
    fs.writeFileSync(abs, '{"schemaVersion":"not-a-diagnostic"}\n', "utf8");
    fs.chmodSync(abs, 0o440);
    assert.throws(
      () => readIds(scope, root),
      (err: unknown) =>
        isOrchestrationBoundaryError(err) &&
        err.code === "orchestration_invariant_failed" &&
        /corrupt/.test(err.message),
    );
  });

  it("A6. permission / unexpected I/O is not classified as absent", () => {
    const root = makeTempStorageRoot("lewo-ta022-diag-perm-");
    const scope = "J".repeat(52) as ExecutionScopeKey;
    persistExecutorRenderProtocolDiagnostic({
      storageRoot: root,
      executionScopeKey: scope,
      diagnostic: baseDiagnostic,
    });
    const relative = executorRenderDiagnosticRelativePath({
      executionScopeKey: scope,
      logicalImplementationAttempt: baseDiagnostic.logicalImplementationAttempt,
      renderAttempt: baseDiagnostic.renderAttempt,
    });
    const abs = resolveContainedPath(root, relative.split("/"));
    fs.chmodSync(abs, 0o000);
    try {
      assert.throws(
        () => readIds(scope, root),
        (err: unknown) =>
          isOrchestrationBoundaryError(err) &&
          err.code === "orchestration_invariant_failed" &&
          /read failed|corrupt|unavailable|symlink/.test(err.message),
      );
      // Must not silently report absence.
      let absentClassified = false;
      try {
        absentClassified = readIds(scope, root) === null;
      } catch {
        absentClassified = false;
      }
      assert.equal(absentClassified, false);
    } finally {
      fs.chmodSync(abs, 0o440);
    }
  });
});
