import type {
  ExternalWorkflowBlockCode,
  NonEmptyExternalBlockCodes,
} from "../contracts/enums.js";
import { EXTERNAL_BLOCK_CODE_ORDER } from "../contracts/enums.js";
import type { AgentProcessResult } from "../executor/process.js";
import type { ValidationGate } from "./gates.js";

export type GateRunStatus = "passed" | "failed" | "not_run";

export type GateFailureClass =
  | "domain"
  | "external"
  | "technical"
  | "unresolved";

export interface GateExecutionRecord {
  gate: ValidationGate;
  status: GateRunStatus;
  exitCode: number | null;
  signal: NodeJS.Signals | null;
  terminationReason: AgentProcessResult["terminationReason"] | "not_run";
  failureClass: GateFailureClass | null;
  externalBlockCodes: readonly ExternalWorkflowBlockCode[];
  /** Actual ArtifactRef string when a log was published; null for not_run. */
  outputLogicalIdentity: string | null;
  notes: string;
}

export type ValidationClassification =
  | { kind: "passed" }
  | { kind: "failed_domain" }
  | {
      kind: "blocked_external";
      externalBlockCodes: NonEmptyExternalBlockCodes;
    }
  | { kind: "failed_technical" };

/**
 * Trusted wrapper classification for a gate subprocess result.
 *
 * stderr/stdout are evidence only — never select ExternalWorkflowBlockCode
 * or promote ordinary non-zero exits into blocked_external.
 *
 * Trusted external paths:
 * - spawn_error (executable could not be spawned) → environment_unavailable
 * - trusted preflight / prerequisite probe supplied by the caller
 * - already-trusted external blocker from a closed contract (not used here)
 *
 * Exit 127 after a successful spawn is controlled by the process under test and
 * is NOT by itself blocked_external — map like any other non-zero exit.
 *
 * normative_conflict is never derived from command output.
 */
export function classifyGateProcessResult(
  result: AgentProcessResult,
  trustedExternal?: {
    codes: readonly ExternalWorkflowBlockCode[];
    notes: string;
  },
): {
  status: GateRunStatus;
  failureClass: GateFailureClass | null;
  externalBlockCodes: readonly ExternalWorkflowBlockCode[];
  notes: string;
  exitCode: number | null;
} {
  if (trustedExternal !== undefined && trustedExternal.codes.length > 0) {
    return {
      status: "not_run",
      failureClass: "external",
      externalBlockCodes: [...trustedExternal.codes],
      notes: trustedExternal.notes,
      exitCode: null,
    };
  }

  if (result.terminationReason === "spawn_error") {
    // Never fabricated an exit code — process did not spawn.
    return {
      status: "not_run",
      failureClass: "external",
      externalBlockCodes: ["environment_unavailable"],
      notes: "required gate executable could not be spawned",
      exitCode: null,
    };
  }

  if (result.terminationReason !== "exit") {
    return {
      status: "failed",
      failureClass: "technical",
      externalBlockCodes: [],
      notes: `unexpected terminationReason=${result.terminationReason}`,
      exitCode: result.exitCode,
    };
  }

  if (result.signal !== null) {
    return {
      status: "failed",
      failureClass: "technical",
      externalBlockCodes: [],
      notes: `process terminated by signal ${result.signal}`,
      exitCode: result.exitCode,
    };
  }

  if (result.exitCode === 0) {
    return {
      status: "passed",
      failureClass: null,
      externalBlockCodes: [],
      notes: "",
      exitCode: 0,
    };
  }

  // Successfully spawned process + any non-zero exit → failed_domain.
  // Exit 127 is not a trusted external authority after shell-free spawn.
  // Only trustedExternal / spawn_error may select ExternalWorkflowBlockCode.
  return {
    status: "failed",
    failureClass: "domain",
    externalBlockCodes: [],
    notes: "required gate failed due to implementation under test",
    exitCode: result.exitCode,
  };
}

/**
 * Aggregate per-gate records into ValidationStageResult kind.
 *
 * Precedence:
 * 1. any unresolved / technical → failed_technical
 * 2. any domain → failed_domain (AC-ORCH-006; no implementation report)
 * 3. any external (and no domain/technical) → blocked_external
 * 4. all passed → passed
 */
export function classifyValidationOutcome(
  records: readonly GateExecutionRecord[],
): ValidationClassification {
  if (records.length === 0) {
    return { kind: "failed_technical" };
  }

  let sawTechnical = false;
  let sawDomain = false;
  let sawUnresolved = false;
  const externalCodes = new Set<ExternalWorkflowBlockCode>();

  for (const record of records) {
    if (record.failureClass === "unresolved") {
      sawUnresolved = true;
      continue;
    }
    if (record.status === "passed") {
      continue;
    }
    if (record.status === "not_run" && record.failureClass === null) {
      // Skipped after prior failure — classification driven by prior record.
      continue;
    }
    if (record.failureClass === "technical") {
      sawTechnical = true;
    } else if (record.failureClass === "domain") {
      sawDomain = true;
    } else if (record.failureClass === "external") {
      for (const code of record.externalBlockCodes) {
        externalCodes.add(code);
      }
    }
  }

  if (sawUnresolved || sawTechnical) {
    return { kind: "failed_technical" };
  }
  if (sawDomain) {
    return { kind: "failed_domain" };
  }
  if (externalCodes.size > 0) {
    const canonical = EXTERNAL_BLOCK_CODE_ORDER.filter((c) =>
      externalCodes.has(c),
    );
    if (canonical.length === 0) {
      return { kind: "failed_technical" };
    }
    return {
      kind: "blocked_external",
      externalBlockCodes: canonical as unknown as NonEmptyExternalBlockCodes,
    };
  }

  // Any required not_run without an external/domain/technical explanation is technical.
  if (records.some((r) => r.status === "not_run")) {
    return { kind: "failed_technical" };
  }

  if (records.every((r) => r.status === "passed")) {
    return { kind: "passed" };
  }

  return { kind: "failed_technical" };
}

/**
 * Map trusted ExternalWorkflowBlockCode → `.agent` implementation-report
 * blocker category. Never derived from subprocess text.
 */
export function mapExternalBlockCodeToBlockerCategory(
  code: ExternalWorkflowBlockCode,
):
  | "environment"
  | "missing_prerequisite"
  | "external_dependency"
  | "normative_conflict"
  | "other" {
  switch (code) {
    case "environment_unavailable":
      return "environment";
    case "external_prerequisite":
      return "missing_prerequisite";
    case "normative_conflict":
      return "normative_conflict";
    default: {
      const _exhaustive: never = code;
      return _exhaustive;
    }
  }
}
