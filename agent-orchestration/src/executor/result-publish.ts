import type { ArtifactBinding } from "../contracts/artifacts.js";
import type { ExecutorBackend } from "../contracts/executor.js";
import type { ExecutionStageResult } from "../contracts/stages.js";
import type { ExecutionScopeKey } from "../contracts/identifiers.js";
import type { NonEmptyExternalBlockCodes } from "../contracts/enums.js";
import type { ArtifactStore } from "../storage/filesystem-artifact-store.js";
import { sha256HexDigest } from "../validate/hash.js";
import type { AgentOutcomeParsed } from "./outcome.js";
import type { AgentProcessResult } from "./process.js";
import type { WorkspaceChangeObservationV1 } from "./worktree-observe.js";
import type { ExecutorDraftReportContentV1 } from "./draft-report-content.js";

/** Credential-bearing allowlisted child env keys that must never persist verbatim. */
export const CREDENTIAL_ENV_KEYS = [
  "OPENAI_API_KEY",
  "CODEX_API_KEY",
  "CURSOR_API_KEY",
  "ANTHROPIC_API_KEY",
  "CLAUDE_CODE_OAUTH_TOKEN",
] as const;

export interface ExecutorProcessEvidenceV1 {
  schemaVersion: "executor-process-evidence/1";
  backend: ExecutorBackend;
  executable: string;
  args: readonly string[];
  exitCode: number | null;
  signal: NodeJS.Signals | null;
  terminationReason: AgentProcessResult["terminationReason"];
  stdout: StreamEvidenceView;
  stderr: StreamEvidenceView;
}

export interface StreamEvidenceView {
  capturedByteLength: number;
  observedByteLength: number;
  truncated: boolean;
  capturedSha256: `sha256:${string}`;
}

export function publishDraftReadyResult(input: {
  artifactStore: ArtifactStore;
  executionScopeKey: ExecutionScopeKey;
  logicalImplementationAttempt: number;
  renderAttempt: number;
  agentOutcome: Extract<AgentOutcomeParsed, { outcome: "draft_ready" }>;
  workspaceChange: WorkspaceChangeObservationV1;
  processEvidence: ExecutorProcessEvidenceV1;
  /** Exact credential values to strip from agent-controlled text. Never serialized. */
  credentialSecrets: readonly string[];
}): ExecutionStageResult {
  const draftPayload = {
    schemaVersion: "executor-execution-draft/2",
    summary: redactSecrets(input.agentOutcome.summary, input.credentialSecrets),
    draftMarkdown: redactSecrets(
      input.agentOutcome.draftMarkdown,
      input.credentialSecrets,
    ),
    processEvidence: sanitizeProcessEvidence(input.processEvidence),
    // Production TA008 path: structured provider outcome → execution-draft/2.
    // Already strictly decoded/bounded at the agent-outcome boundary.
    reportContent: redactReportContent(
      input.agentOutcome.reportContent,
      input.credentialSecrets,
    ),
  };
  const changePayload = {
    ...redactWorkspaceChange(input.workspaceChange, input.credentialSecrets),
    processEvidenceRefNote:
      "process stdout/stderr bounds recorded in executionDraft.processEvidence",
  };

  const executionDraft = input.artifactStore.publish({
    executionScopeKey: input.executionScopeKey,
    logicalIdentity: `executor:draft:${input.logicalImplementationAttempt}:render:${input.renderAttempt}`,
    bytes: encodeJson(draftPayload),
  });
  const workspaceChange = input.artifactStore.publish({
    executionScopeKey: input.executionScopeKey,
    logicalIdentity: `executor:workspace-change:${input.logicalImplementationAttempt}:render:${input.renderAttempt}`,
    bytes: encodeJson(changePayload),
  });

  return {
    kind: "draft_ready",
    executionDraft,
    workspaceChange,
  };
}

export function publishBlockedResult(input: {
  artifactStore: ArtifactStore;
  executionScopeKey: ExecutionScopeKey;
  logicalImplementationAttempt: number;
  renderAttempt: number;
  agentOutcome: Extract<AgentOutcomeParsed, { outcome: "blocked" }>;
  workspaceChange: WorkspaceChangeObservationV1;
  processEvidence: ExecutorProcessEvidenceV1;
  externalBlockCodes: NonEmptyExternalBlockCodes;
  credentialSecrets: readonly string[];
}): ExecutionStageResult {
  const blockerPayload = {
    schemaVersion: "executor-blocker-evidence/1",
    summary: redactSecrets(input.agentOutcome.summary, input.credentialSecrets),
    agentNotes: redactSecrets(
      input.agentOutcome.draftMarkdown,
      input.credentialSecrets,
    ),
    workspaceChange: redactWorkspaceChange(
      input.workspaceChange,
      input.credentialSecrets,
    ),
    processEvidence: sanitizeProcessEvidence(input.processEvidence),
    externalBlockCodes: input.externalBlockCodes,
  };
  const blockerEvidence: ArtifactBinding = input.artifactStore.publish({
    executionScopeKey: input.executionScopeKey,
    logicalIdentity: `executor:blocker:${input.logicalImplementationAttempt}:render:${input.renderAttempt}`,
    bytes: encodeJson(blockerPayload),
  });
  return {
    kind: "blocked",
    blockerEvidence,
    externalBlockCodes: input.externalBlockCodes,
  };
}

export function buildProcessEvidence(input: {
  backend: ExecutorBackend;
  executable: string;
  args: readonly string[];
  processResult: AgentProcessResult;
  /** Absolute owned worktree path — redacted from persisted evidence args. */
  workspaceAbsPath: string;
}): ExecutorProcessEvidenceV1 {
  return {
    schemaVersion: "executor-process-evidence/1",
    backend: input.backend,
    executable: basenameOnly(input.executable),
    // Args may contain the instruction prompt; never include env.
    // Absolute workspace paths are redacted (not Temporal/result authority).
    args: input.args.map((arg) =>
      arg === input.workspaceAbsPath ? "<workspace>" : arg,
    ),
    exitCode: input.processResult.exitCode,
    signal: input.processResult.signal,
    terminationReason: input.processResult.terminationReason,
    stdout: streamView(input.processResult.stdout),
    stderr: streamView(input.processResult.stderr),
  };
}

/**
 * Collect exact credential values from the child env for redaction.
 * The returned list is never serialized into artifacts.
 */
export function collectCredentialSecrets(
  childEnv: NodeJS.ProcessEnv,
): readonly string[] {
  const secrets: string[] = [];
  for (const key of CREDENTIAL_ENV_KEYS) {
    const value = childEnv[key];
    if (typeof value === "string" && value.length > 0) {
      secrets.push(value);
    }
  }
  return secrets;
}

function streamView(capture: AgentProcessResult["stdout"]): StreamEvidenceView {
  return {
    capturedByteLength: capture.capturedByteLength,
    observedByteLength: capture.observedByteLength,
    truncated: capture.truncated,
    capturedSha256: sha256HexDigest(capture.bytes),
  };
}

/**
 * Trusted publication boundary: strip any accidental raw stream text fields and
 * env-shaped keys. Never copies stdout/stderr bytes into persisted evidence.
 */
function sanitizeProcessEvidence(
  evidence: ExecutorProcessEvidenceV1,
): ExecutorProcessEvidenceV1 {
  const clone: ExecutorProcessEvidenceV1 = {
    schemaVersion: "executor-process-evidence/1",
    backend: evidence.backend,
    executable: evidence.executable,
    args: [...evidence.args],
    exitCode: evidence.exitCode,
    signal: evidence.signal,
    terminationReason: evidence.terminationReason,
    stdout: {
      capturedByteLength: evidence.stdout.capturedByteLength,
      observedByteLength: evidence.stdout.observedByteLength,
      truncated: evidence.stdout.truncated,
      capturedSha256: evidence.stdout.capturedSha256,
    },
    stderr: {
      capturedByteLength: evidence.stderr.capturedByteLength,
      observedByteLength: evidence.stderr.observedByteLength,
      truncated: evidence.stderr.truncated,
      capturedSha256: evidence.stderr.capturedSha256,
    },
  };
  return clone;
}

function redactWorkspaceChange(
  change: WorkspaceChangeObservationV1,
  secrets: readonly string[],
): WorkspaceChangeObservationV1 {
  return {
    ...change,
    gitStatusShort: redactSecrets(change.gitStatusShort, secrets),
    diffStat: redactSecrets(change.diffStat, secrets),
  };
}

export function redactSecrets(
  text: string,
  secrets: readonly string[],
): string {
  let out = text;
  for (const secret of secrets) {
    if (secret.length === 0) {
      continue;
    }
    out = out.split(secret).join("[REDACTED]");
  }
  return out;
}

function redactReportContent(
  content: ExecutorDraftReportContentV1,
  secrets: readonly string[],
): ExecutorDraftReportContentV1 {
  return {
    schemaVersion: "executor-draft-report-content/1",
    initialGitObservation:
      content.initialGitObservation === null
        ? null
        : {
            clean: content.initialGitObservation.clean,
            status_short: redactSecrets(
              content.initialGitObservation.status_short,
              secrets,
            ),
            notes: redactSecrets(content.initialGitObservation.notes, secrets),
          },
    requirementMapping: content.requirementMapping.map((m) => ({
      ...m,
      evidence: redactSecrets(m.evidence, secrets),
    })),
    implementationNotes: redactSecrets(content.implementationNotes, secrets),
    commandsAttempted: content.commandsAttempted.map((c) => ({
      command: redactSecrets(c.command, secrets),
      status: c.status,
      exit_code: c.exit_code,
      notes: redactSecrets(c.notes, secrets),
    })),
    generatedArtifacts: content.generatedArtifacts.map((a) => ({
      path: redactSecrets(a.path, secrets),
      action: a.action,
      ...(a.generator_command !== undefined
        ? { generator_command: redactSecrets(a.generator_command, secrets) }
        : {}),
      ...(a.notes !== undefined
        ? { notes: redactSecrets(a.notes, secrets) }
        : {}),
    })),
    deviations: content.deviations.map((d) => ({
      description: redactSecrets(d.description, secrets),
      justification: redactSecrets(d.justification, secrets),
      ...(d.rule_id !== undefined
        ? { rule_id: redactSecrets(d.rule_id, secrets) }
        : {}),
    })),
  };
}

function encodeJson(value: unknown): Uint8Array {
  return new TextEncoder().encode(`${JSON.stringify(value)}\n`);
}

function basenameOnly(executable: string): string {
  const parts = executable.split(/[/\\]/);
  return parts[parts.length - 1] ?? executable;
}
