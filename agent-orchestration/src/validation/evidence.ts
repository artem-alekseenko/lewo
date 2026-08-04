import type { ArtifactBinding } from "../contracts/artifacts.js";
import type {
  ExecutionScopeKey,
  TreeRevision,
} from "../contracts/identifiers.js";
import type {
  ExternalWorkflowBlockCode,
  NonEmptyExternalBlockCodes,
} from "../contracts/enums.js";
import type { ValidationStageResult } from "../contracts/stages.js";
import type { ArtifactStore } from "../storage/filesystem-artifact-store.js";
import { sha256HexDigest } from "../validate/hash.js";
import type { BoundedStreamCapture } from "../executor/process.js";
import { redactSecrets } from "../executor/result-publish.js";
import type { GateExecutionRecord } from "./classify.js";
import type { ValidationClassification } from "./classify.js";

/**
 * Versioned durable validation-result artifact.
 * Gate `log` bindings are the actual ArtifactStore refs — never invented paths.
 */
export interface ValidationResultArtifactV1 {
  schemaVersion: "validation-result/1";
  classification: ValidationClassification["kind"];
  externalBlockCodes: readonly ExternalWorkflowBlockCode[];
  /**
   * Trusted TreeRevision measured after gates for passed / blocked_external.
   * null for failed_domain / failed_technical.
   */
  treeRevision: TreeRevision | null;
  gates: readonly ValidationGateEvidenceV1[];
}

export interface ValidationGateEvidenceV1 {
  id: string;
  commandIdentity: string;
  argv: readonly string[];
  required: true;
  selectionReason: string;
  status: "passed" | "failed" | "not_run";
  exitCode: number | null;
  signal: NodeJS.Signals | null;
  terminationReason: string;
  failureClass: string | null;
  externalBlockCodes: readonly ExternalWorkflowBlockCode[];
  notes: string;
  /**
   * Actual persisted gate-log ArtifactBinding for executed gates.
   * null for `not_run` (no log published).
   */
  log: ArtifactBinding | null;
  /** Bounded observational metadata about the captured streams. */
  logMeta: StreamEvidenceView | null;
}

export interface StreamEvidenceView {
  capturedByteLength: number;
  observedByteLength: number;
  truncated: boolean;
  capturedSha256: `sha256:${string}`;
}

export function publishValidationStageResult(input: {
  artifactStore: ArtifactStore;
  executionScopeKey: ExecutionScopeKey;
  logicalImplementationAttempt: number;
  classification: ValidationClassification;
  records: readonly GateExecutionRecord[];
  logBindings: ReadonlyMap<string, ArtifactBinding>;
  logViews: ReadonlyMap<string, StreamEvidenceView>;
  treeRevision: TreeRevision | null;
  credentialSecrets: readonly string[];
}): ValidationStageResult {
  const externalBlockCodes: ExternalWorkflowBlockCode[] =
    input.classification.kind === "blocked_external"
      ? [...input.classification.externalBlockCodes]
      : [];

  const gates: ValidationGateEvidenceV1[] = input.records.map((record) => {
    const logBinding = input.logBindings.get(record.gate.id) ?? null;
    const logMeta = input.logViews.get(record.gate.id) ?? null;
    if (record.status === "not_run") {
      if (logBinding !== null || logMeta !== null) {
        throw new Error(
          "not_run gate must not publish an unattached gate-log binding",
        );
      }
    } else if (logBinding === null) {
      throw new Error(
        `executed gate ${record.gate.id} missing persisted log ArtifactBinding`,
      );
    }
    return {
      id: record.gate.id,
      commandIdentity: record.gate.commandIdentity,
      argv: record.gate.argv.map((a) =>
        redactSecrets(a, input.credentialSecrets),
      ),
      required: true,
      selectionReason: record.gate.selectionReason,
      status: record.status,
      exitCode: record.exitCode,
      signal: record.signal,
      terminationReason: record.terminationReason,
      failureClass: record.failureClass,
      externalBlockCodes: [...record.externalBlockCodes],
      notes: redactSecrets(record.notes, input.credentialSecrets),
      log: logBinding,
      logMeta,
    };
  });

  // Every published log binding must appear on exactly one gate record.
  for (const gateId of input.logBindings.keys()) {
    if (!input.records.some((r) => r.gate.id === gateId)) {
      throw new Error(
        `dead gate-log binding published for unknown gate ${gateId}`,
      );
    }
  }

  const payload: ValidationResultArtifactV1 = {
    schemaVersion: "validation-result/1",
    classification: input.classification.kind,
    externalBlockCodes,
    treeRevision: input.treeRevision,
    gates,
  };

  const validationResult = input.artifactStore.publish({
    executionScopeKey: input.executionScopeKey,
    logicalIdentity: `validation:result:${input.logicalImplementationAttempt}`,
    bytes: encodeJson(payload),
  });

  switch (input.classification.kind) {
    case "passed": {
      if (input.treeRevision === null) {
        throw new Error("passed classification requires trusted TreeRevision");
      }
      return {
        kind: "passed",
        validationResult,
        validatedTreeRevision: input.treeRevision,
      };
    }
    case "failed_domain":
      return { kind: "failed_domain", validationResult };
    case "blocked_external": {
      if (input.treeRevision === null) {
        throw new Error(
          "blocked_external classification requires trusted TreeRevision",
        );
      }
      return {
        kind: "blocked_external",
        validationResult,
        measuredTreeRevision: input.treeRevision,
        externalBlockCodes: input.classification
          .externalBlockCodes as NonEmptyExternalBlockCodes,
      };
    }
    case "failed_technical":
      return { kind: "failed_technical", validationResult };
    default: {
      const _exhaustive: never = input.classification;
      return _exhaustive;
    }
  }
}

export function publishGateLogBinding(input: {
  artifactStore: ArtifactStore;
  executionScopeKey: ExecutionScopeKey;
  logicalImplementationAttempt: number;
  gateId: string;
  stdout: BoundedStreamCapture;
  stderr: BoundedStreamCapture;
  credentialSecrets: readonly string[];
}): { binding: ArtifactBinding; view: StreamEvidenceView } {
  const stdoutText = redactSecrets(
    new TextDecoder().decode(input.stdout.bytes),
    input.credentialSecrets,
  );
  const stderrText = redactSecrets(
    new TextDecoder().decode(input.stderr.bytes),
    input.credentialSecrets,
  );
  const body = encodeJson({
    schemaVersion: "validation-gate-log/1",
    gateId: input.gateId,
    stdout: {
      text: stdoutText,
      truncated: input.stdout.truncated,
      capturedByteLength: input.stdout.capturedByteLength,
      observedByteLength: input.stdout.observedByteLength,
    },
    stderr: {
      text: stderrText,
      truncated: input.stderr.truncated,
      capturedByteLength: input.stderr.capturedByteLength,
      observedByteLength: input.stderr.observedByteLength,
    },
  });
  const binding = input.artifactStore.publish({
    executionScopeKey: input.executionScopeKey,
    logicalIdentity: `validation:log:${input.logicalImplementationAttempt}:${input.gateId}`,
    bytes: body,
  });
  const combined = new TextEncoder().encode(`${stdoutText}\n${stderrText}`);
  const view: StreamEvidenceView = {
    capturedByteLength:
      input.stdout.capturedByteLength + input.stderr.capturedByteLength,
    observedByteLength:
      input.stdout.observedByteLength + input.stderr.observedByteLength,
    truncated: input.stdout.truncated || input.stderr.truncated,
    capturedSha256: sha256HexDigest(combined),
  };
  return { binding, view };
}

function encodeJson(value: unknown): Uint8Array {
  return new TextEncoder().encode(`${JSON.stringify(value)}\n`);
}
