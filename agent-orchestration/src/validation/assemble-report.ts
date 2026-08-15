import type {
  BlockedImplementationReportCandidateEnvelope,
  CompletedImplementationReportCandidateEnvelope,
  ImplementationReportCandidateEnvelope,
} from "../contracts/candidates.js";
import type { AgentReportTaskId } from "../contracts/identifiers.js";
import type { ExecutionScopeKey } from "../contracts/identifiers.js";
import type { ExternalWorkflowBlockCode } from "../contracts/enums.js";
import type { ImplementationSourceProvenance } from "../contracts/sources.js";
import {
  brandCandidateAgentPolicyVersion,
  decodeCandidateAgentPolicyVersion,
} from "../decode/candidates.js";
import { decodeExecutionDraftBytes } from "../decode/executor-draft.js";
import {
  assertValidationResultConsistentWithSource,
  decodeValidationResultArtifactV1,
} from "../decode/validation-result.js";
import { DecodeError } from "../decode/errors.js";
import { decodeWorkspaceChangeBytes } from "../decode/workspace-change.js";
import type { ExecutorAttemptedCommand } from "../executor/draft-report-content.js";
import { failBoundary } from "../storage/errors.js";
import type { ArtifactStore } from "../storage/filesystem-artifact-store.js";
import { loadKnownRuleIds } from "../validate/known-rule-ids.js";
import type { ValidationResultArtifactV1 } from "./evidence.js";
import { mapExternalBlockCodeToBlockerCategory } from "./classify.js";

/**
 * Deterministic raw `.agent` implementation-report assembly.
 *
 * Authority split:
 * - Untrusted executor draft may supply report content (summary, requirement
 *   mapping, implementation notes, descriptive command history, artifacts,
 *   deviations) after strict decode/bounds. Draft deviation `rule_id` values
 *   are retained only when they are known production policy ids.
 * - Trusted TA009 validation evidence owns authoritative validation command
 *   results and output_ref bindings.
 * - Envelope metadata (scope, source, policyVersion, attempt, sourceTaskKey)
 *   is assembly-owned orchestration identity.
 * - Raw report.task_id is trusted reportTaskId (AgentReportTaskId), never
 *   interchangeable with orchestration taskKey.
 * - initial_git_state uses trusted prepareWorkspace clean-worktree authority
 *   (TA007), not post-executor dirty workspaceChange.
 */

export function assembleImplementationReportCandidate(input: {
  artifactStore: ArtifactStore;
  executionScopeKey: ExecutionScopeKey;
  taskKey: string;
  reportTaskId: AgentReportTaskId;
  requestCorrelationId: string;
  logicalImplementationAttempt: number;
  source: ImplementationSourceProvenance;
  observedPolicyVersion: string;
  executionDraftBytes: Uint8Array | null;
  workspaceChangeBytes: Uint8Array | null;
  validationResultBytes: Uint8Array | null;
  blockerEvidenceBytes: Uint8Array | null;
}): ImplementationReportCandidateEnvelope {
  const policyVersion = decodeCandidateAgentPolicyVersion(
    input.observedPolicyVersion,
    "AssembleImplementationReportInput.observedPolicyVersion",
  );

  if (input.source.kind === "validation") {
    if (input.source.validationKind === "passed") {
      if (
        input.executionDraftBytes === null ||
        input.workspaceChangeBytes === null ||
        input.validationResultBytes === null
      ) {
        failBoundary(
          "orchestration_invariant_failed",
          "passed assembly requires draft/change/validation bytes",
        );
      }
      const raw = buildCompletedRawReport({
        reportTaskId: input.reportTaskId,
        executionDraftBytes: input.executionDraftBytes,
        workspaceChangeBytes: input.workspaceChangeBytes,
        validationResultBytes: input.validationResultBytes,
        source: input.source,
      });
      const report = input.artifactStore.publish({
        executionScopeKey: input.executionScopeKey,
        logicalIdentity: `assemble:impl-report:${input.logicalImplementationAttempt}`,
        bytes: encodeJson(raw),
      });
      const envelope: CompletedImplementationReportCandidateEnvelope = {
        status: "completed",
        report,
        executionScopeKey: input.executionScopeKey,
        sourceTaskKey: input.taskKey,
        sourceRequestCorrelationId: input.requestCorrelationId,
        logicalImplementationAttempt: input.logicalImplementationAttempt,
        policyVersion,
        source: input.source,
      };
      return envelope;
    }

    if (
      input.executionDraftBytes === null ||
      input.workspaceChangeBytes === null ||
      input.validationResultBytes === null
    ) {
      failBoundary(
        "orchestration_invariant_failed",
        "blocked_external assembly requires draft/change/validation bytes",
      );
    }
    const raw = buildBlockedRawReport({
      reportTaskId: input.reportTaskId,
      executionDraftBytes: input.executionDraftBytes,
      workspaceChangeBytes: input.workspaceChangeBytes,
      validationResultBytes: input.validationResultBytes,
      source: input.source,
      externalBlockCodes: [...input.source.externalBlockCodes],
    });
    const report = input.artifactStore.publish({
      executionScopeKey: input.executionScopeKey,
      logicalIdentity: `assemble:impl-report:${input.logicalImplementationAttempt}`,
      bytes: encodeJson(raw),
    });
    const envelope: BlockedImplementationReportCandidateEnvelope = {
      status: "blocked",
      report,
      executionScopeKey: input.executionScopeKey,
      sourceTaskKey: input.taskKey,
      sourceRequestCorrelationId: input.requestCorrelationId,
      logicalImplementationAttempt: input.logicalImplementationAttempt,
      policyVersion,
      source: input.source,
    };
    return envelope;
  }

  // executor_blocked — MUST NOT invent a validation-result binding.
  if (input.blockerEvidenceBytes === null) {
    failBoundary(
      "orchestration_invariant_failed",
      "executor_blocked assembly requires blockerEvidence bytes",
    );
  }
  if (
    input.validationResultBytes !== null ||
    input.executionDraftBytes !== null ||
    input.workspaceChangeBytes !== null
  ) {
    failBoundary(
      "orchestration_invariant_failed",
      "executor_blocked assembly must not use validation/draft bindings",
    );
  }
  const raw = buildExecutorBlockedRawReport({
    reportTaskId: input.reportTaskId,
    blockerEvidenceBytes: input.blockerEvidenceBytes,
    externalBlockCodes: [...input.source.externalBlockCodes],
  });
  const report = input.artifactStore.publish({
    executionScopeKey: input.executionScopeKey,
    logicalIdentity: `assemble:impl-report:${input.logicalImplementationAttempt}`,
    bytes: encodeJson(raw),
  });
  const envelope: BlockedImplementationReportCandidateEnvelope = {
    status: "blocked",
    report,
    executionScopeKey: input.executionScopeKey,
    sourceTaskKey: input.taskKey,
    sourceRequestCorrelationId: input.requestCorrelationId,
    logicalImplementationAttempt: input.logicalImplementationAttempt,
    policyVersion,
    source: input.source,
  };
  return envelope;
}

function buildCompletedRawReport(input: {
  reportTaskId: AgentReportTaskId;
  executionDraftBytes: Uint8Array;
  workspaceChangeBytes: Uint8Array;
  validationResultBytes: Uint8Array;
  source: Extract<ImplementationSourceProvenance, { kind: "validation" }>;
}): Record<string, unknown> {
  const draft = decodeDraftOrFail(input.executionDraftBytes);
  const change = decodeChangeOrFail(input.workspaceChangeBytes);
  const validation = decodeValidationOrFail(
    input.validationResultBytes,
    input.source,
  );
  const { commands, historyDeviations } = assembleTrustedCommands({
    validation,
    attempted: draft.reportContent.commandsAttempted,
    requireAllPassed: true,
  });

  return {
    schema_version: "1.0.0",
    task_id: input.reportTaskId,
    status: "completed",
    summary: draft.summary || "Validation passed.",
    initial_git_state: trustedInitialGitState(),
    changed_files: changedFilesFromStatus(change.gitStatusShort),
    requirement_mapping: requirementMappingFromDraft(draft, "completed"),
    commands,
    generated_artifacts: generatedArtifactsFromDraft(draft),
    deviations: [
      ...deviationsFromDraft(draft),
      ...historyDeviations,
    ],
    blockers: [],
    git: {
      commit_created: false,
      commit_sha: null,
    },
  };
}

function buildBlockedRawReport(input: {
  reportTaskId: AgentReportTaskId;
  executionDraftBytes: Uint8Array;
  workspaceChangeBytes: Uint8Array;
  validationResultBytes: Uint8Array;
  source: Extract<ImplementationSourceProvenance, { kind: "validation" }>;
  externalBlockCodes: readonly ExternalWorkflowBlockCode[];
}): Record<string, unknown> {
  const draft = decodeDraftOrFail(input.executionDraftBytes);
  const change = decodeChangeOrFail(input.workspaceChangeBytes);
  const validation = decodeValidationOrFail(
    input.validationResultBytes,
    input.source,
  );
  const { commands, historyDeviations } = assembleTrustedCommands({
    validation,
    attempted: draft.reportContent.commandsAttempted,
    requireAllPassed: false,
  });
  const primaryCode = input.externalBlockCodes[0]!;
  const category = mapExternalBlockCodeToBlockerCategory(primaryCode);

  return {
    schema_version: "1.0.0",
    task_id: input.reportTaskId,
    status: "blocked",
    summary:
      draft.summary ||
      "Validation blocked by external environment prerequisite.",
    initial_git_state: trustedInitialGitState(),
    changed_files: changedFilesFromStatus(change.gitStatusShort),
    requirement_mapping: requirementMappingFromDraft(draft, "blocked"),
    commands,
    generated_artifacts: generatedArtifactsFromDraft(draft),
    deviations: [
      ...deviationsFromDraft(draft),
      ...historyDeviations,
    ],
    blockers: [
      {
        description: truncate(
          `Trusted external blocker codes=${input.externalBlockCodes.join(",")}`,
          4_000,
        ),
        category,
        rule_id: "RV-TEST-008",
      },
    ],
    git: {
      commit_created: false,
      commit_sha: null,
    },
  };
}

function generatedArtifactsFromDraft(
  draft: ReturnType<typeof decodeExecutionDraftBytes>,
): Record<string, unknown>[] {
  return draft.reportContent.generatedArtifacts.map((a) => {
    const entry: Record<string, unknown> = {
      path: a.path,
      action: a.action,
    };
    if (a.generator_command !== undefined) {
      entry.generator_command = a.generator_command;
    }
    if (a.notes !== undefined) {
      entry.notes = a.notes;
    }
    return entry;
  });
}

function buildExecutorBlockedRawReport(input: {
  reportTaskId: AgentReportTaskId;
  blockerEvidenceBytes: Uint8Array;
  externalBlockCodes: readonly ExternalWorkflowBlockCode[];
}): Record<string, unknown> {
  const blocker = parseJsonObject(input.blockerEvidenceBytes, "blockerEvidence");
  const summary =
    readStringField(blocker, "summary") ?? "Executor blocked before validation.";
  const agentNotes = readStringField(blocker, "agentNotes") ?? "";
  const primaryCode = input.externalBlockCodes[0]!;
  const category = mapExternalBlockCodeToBlockerCategory(primaryCode);

  // No trusted command execution evidence — never invent output_ref / pass-fail.
  const historyNotes = descriptiveBlockerHistoryNotes(blocker);
  const commands = [
    {
      command: "executor-stage",
      status: "not_run",
      required: true,
      exit_code: null,
      output_ref: null,
      notes: truncate(
        `Executor blocked before validation; codes=${input.externalBlockCodes.join(",")}${
          historyNotes ? `; ${historyNotes}` : ""
        }`,
        4_000,
      ),
    },
  ];

  return {
    schema_version: "1.0.0",
    task_id: input.reportTaskId,
    status: "blocked",
    summary: truncate(summary, 4_000),
    initial_git_state: trustedInitialGitState(),
    changed_files: [],
    requirement_mapping: [],
    commands,
    generated_artifacts: [],
    deviations: [],
    blockers: [
      {
        description: truncate(
          `${summary}${agentNotes ? `; ${agentNotes}` : ""} codes=${input.externalBlockCodes.join(",")}`,
          4_000,
        ),
        category,
        rule_id: "RV-TEST-008",
      },
    ],
    git: {
      commit_created: false,
      commit_sha: null,
    },
  };
}

/**
 * TA007 prepareWorkspace delivers a clean detached worktree. That fact is the
 * trusted initial-state authority — not the post-executor dirty workspaceChange.
 */
function trustedInitialGitState(): Record<string, unknown> {
  return {
    clean: true,
    status_short: "",
    notes:
      "Trusted: prepareWorkspace delivers a clean detached worktree (TA007). Post-executor workspaceChange is not initial_git_state authority.",
  };
}

function requirementMappingFromDraft(
  draft: ReturnType<typeof decodeExecutionDraftBytes>,
  mode: "completed" | "blocked",
): Record<string, unknown>[] {
  const mapping = draft.reportContent.requirementMapping;
  if (mapping.length === 0) {
    void mode;
    return [];
  }
  return mapping.map((m) => ({
    requirement_ref: m.requirement_ref,
    satisfaction: m.satisfaction,
    evidence: m.evidence,
    required: m.required,
  }));
}

/**
 * Copy untrusted draft deviations into the final `.agent` report.
 *
 * Draft `rule_id` is descriptive executor narrative only (TA022). The final
 * report may retain `rule_id` solely when it is a known production policy id;
 * unknown freeform ids are omitted so the assembler never publishes a
 * predictably schema-invalid report. Description/justification remain.
 */
function deviationsFromDraft(
  draft: ReturnType<typeof decodeExecutionDraftBytes>,
): Record<string, unknown>[] {
  const knownRuleIds = loadKnownRuleIds();
  return draft.reportContent.deviations.map((d) => {
    const entry: Record<string, unknown> = {
      description: d.description,
      justification: d.justification,
    };
    if (
      typeof d.rule_id === "string" &&
      d.rule_id.length > 0 &&
      knownRuleIds.has(d.rule_id)
    ) {
      entry.rule_id = d.rule_id;
    }
    return entry;
  });
}

/**
 * Final `.agent.commands[]` come only from trusted ValidationGateEvidence.
 * Executor attempts are reconciled into notes / deviations — never copied as
 * trusted required/output_ref authority.
 */
function assembleTrustedCommands(input: {
  validation: ValidationResultArtifactV1;
  attempted: readonly ExecutorAttemptedCommand[];
  requireAllPassed: boolean;
}): {
  commands: Record<string, unknown>[];
  historyDeviations: Record<string, unknown>[];
} {
  const matched = new Set<number>();
  const commands = input.validation.gates.map((gate) => {
    const history = collectMatchingHistory(
      input.attempted,
      gate.commandIdentity,
      matched,
    );
    const historyNote = formatHistoryNote(history);
    const baseNotes = gate.notes || gate.selectionReason;

    if (gate.status === "passed") {
      if (gate.log === null) {
        failBoundary(
          "orchestration_invariant_failed",
          "passed gate missing log ArtifactBinding",
        );
      }
      return {
        command: gate.commandIdentity,
        status: "passed",
        required: true,
        exit_code: 0,
        output_ref: gate.log.ref,
        notes: truncate(
          historyNote
            ? `${baseNotes || "Validation pass."} ${historyNote}`
            : baseNotes || "Validation pass.",
          4_000,
        ),
      };
    }
    if (gate.status === "not_run") {
      return {
        command: gate.commandIdentity,
        status: "not_run",
        required: true,
        exit_code: null,
        output_ref: null,
        notes: truncate(
          historyNote
            ? `${baseNotes || "Required gate not run after prior blocker."} ${historyNote}`
            : baseNotes || "Required gate not run after prior blocker.",
          4_000,
        ),
      };
    }
    if (gate.log === null) {
      failBoundary(
        "orchestration_invariant_failed",
        "failed gate missing log ArtifactBinding",
      );
    }
    return {
      command: gate.commandIdentity,
      status: "failed",
      required: true,
      exit_code: gate.exitCode,
      output_ref: gate.log.ref,
      notes: truncate(
        historyNote ? `${baseNotes} ${historyNote}` : baseNotes,
        4_000,
      ),
    };
  });

  if (input.requireAllPassed) {
    if (
      commands.length === 0 ||
      !commands.some((c) => c.status === "passed" && c.required === true)
    ) {
      failBoundary(
        "orchestration_invariant_failed",
        "completed assembly requires at least one passed required gate",
      );
    }
  }

  const historyDeviations: Record<string, unknown>[] = [];
  for (let i = 0; i < input.attempted.length; i += 1) {
    if (matched.has(i)) {
      continue;
    }
    const attempt = input.attempted[i]!;
    historyDeviations.push({
      description: truncate(
        `Unmatched executor command history: ${attempt.command} (status=${attempt.status}, exit=${attempt.exit_code === null ? "null" : String(attempt.exit_code)})`,
        4_000,
      ),
      justification:
        "Preserved as descriptive history only; not trusted validation command evidence.",
      rule_id: "RV-TEST-009",
    });
  }

  return { commands, historyDeviations };
}

function collectMatchingHistory(
  attempted: readonly ExecutorAttemptedCommand[],
  commandIdentity: string,
  matched: Set<number>,
): ExecutorAttemptedCommand[] {
  const out: ExecutorAttemptedCommand[] = [];
  for (let i = 0; i < attempted.length; i += 1) {
    const attempt = attempted[i]!;
    if (attempt.command === commandIdentity) {
      matched.add(i);
      out.push(attempt);
    }
  }
  return out;
}

function formatHistoryNote(history: readonly ExecutorAttemptedCommand[]): string {
  if (history.length === 0) {
    return "";
  }
  const failed = history.filter((h) => h.status === "failed");
  if (failed.length > 0) {
    const exit = failed[0]!.exit_code;
    return `Executor history reported a previous exit ${
      exit === null ? "unknown" : String(exit)
    } before rerun.`;
  }
  if (history.length > 1) {
    return `Executor history reported ${history.length} prior attempts before validation.`;
  }
  const only = history[0]!;
  if (only.status === "passed" && only.exit_code !== null) {
    return `Executor history reported a prior exit ${only.exit_code}.`;
  }
  return "";
}

function descriptiveBlockerHistoryNotes(
  blocker: Record<string, unknown>,
): string {
  const attempted = blocker.commandsAttempted;
  if (!Array.isArray(attempted) || attempted.length === 0) {
    return "";
  }
  const parts: string[] = [];
  for (const item of attempted) {
    if (typeof item !== "object" || item === null) {
      continue;
    }
    const rec = item as Record<string, unknown>;
    if (typeof rec.command !== "string") {
      continue;
    }
    const status =
      rec.status === "passed" ||
      rec.status === "failed" ||
      rec.status === "not_run"
        ? rec.status
        : "unknown";
    const exit =
      typeof rec.exit_code === "number" && Number.isInteger(rec.exit_code)
        ? String(rec.exit_code)
        : "null";
    parts.push(`${rec.command} (${status}, exit=${exit})`);
  }
  if (parts.length === 0) {
    return "";
  }
  return `Executor descriptive history: ${parts.join("; ")}`;
}

function decodeDraftOrFail(bytes: Uint8Array) {
  try {
    return decodeExecutionDraftBytes(bytes, "executionDraft");
  } catch (error) {
    if (error instanceof DecodeError) {
      failBoundary(
        "orchestration_invariant_failed",
        `executionDraft decode failed: ${error.message}`,
      );
    }
    throw error;
  }
}

function decodeChangeOrFail(bytes: Uint8Array) {
  try {
    return decodeWorkspaceChangeBytes(bytes, "workspaceChange");
  } catch (error) {
    if (error instanceof DecodeError) {
      failBoundary(
        "orchestration_invariant_failed",
        `workspaceChange decode failed: ${error.message}`,
      );
    }
    throw error;
  }
}

function decodeValidationOrFail(
  bytes: Uint8Array,
  source: Extract<ImplementationSourceProvenance, { kind: "validation" }>,
): ValidationResultArtifactV1 {
  let artifact: ValidationResultArtifactV1;
  try {
    const text = new TextDecoder("utf-8", { fatal: true }).decode(bytes);
    artifact = decodeValidationResultArtifactV1(JSON.parse(text));
  } catch (error) {
    if (error instanceof DecodeError) {
      failBoundary(
        "orchestration_invariant_failed",
        `validationResult decode failed: ${error.message}`,
      );
    }
    failBoundary(
      "orchestration_invariant_failed",
      "validationResult malformed",
    );
  }
  try {
    assertValidationResultConsistentWithSource({ source, artifact });
  } catch (error) {
    if (error instanceof DecodeError) {
      failBoundary(
        "orchestration_invariant_failed",
        `validationResult/source inconsistency: ${error.message}`,
      );
    }
    throw error;
  }
  return artifact;
}

function changedFilesFromStatus(statusShort: string): Record<string, unknown>[] {
  const files: Record<string, unknown>[] = [];
  for (const line of statusShort.split("\n")) {
    if (line.trim().length === 0) {
      continue;
    }
    const match = line.match(/^(.)(.) (.+)$/);
    if (!match) {
      continue;
    }
    const pathPart = match[3]!.includes(" -> ")
      ? match[3]!.split(" -> ").pop()!.trim()
      : match[3]!.trim();
    const x = match[1]!;
    let change_type = "modified";
    if (x === "A" || x === "?") {
      change_type = "added";
    } else if (x === "D") {
      change_type = "deleted";
    } else if (x === "R") {
      change_type = "renamed";
    }
    files.push({ path: pathPart, change_type });
  }
  return files;
}

function parseJsonObject(
  bytes: Uint8Array,
  label: string,
): Record<string, unknown> {
  let text: string;
  try {
    text = new TextDecoder("utf-8", { fatal: true }).decode(bytes);
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      `${label}: malformed UTF-8`,
    );
  }
  let parsed: unknown;
  try {
    parsed = JSON.parse(text) as unknown;
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      `${label}: malformed JSON`,
    );
  }
  if (typeof parsed !== "object" || parsed === null || Array.isArray(parsed)) {
    failBoundary(
      "orchestration_invariant_failed",
      `${label}: must be a JSON object`,
    );
  }
  return parsed as Record<string, unknown>;
}

function readStringField(
  obj: Record<string, unknown>,
  key: string,
): string | undefined {
  const value = obj[key];
  return typeof value === "string" ? value : undefined;
}

function truncate(text: string, max: number): string {
  if (text.length <= max) {
    return text;
  }
  return text.slice(0, max);
}

function encodeJson(value: unknown): Uint8Array {
  return new TextEncoder().encode(`${JSON.stringify(value)}\n`);
}

/** Exported for tests that need to brand an observed SemVer. */
export function brandObservedPolicyVersion(
  value: string,
): ReturnType<typeof brandCandidateAgentPolicyVersion> {
  return decodeCandidateAgentPolicyVersion(value, "observedPolicyVersion");
}
