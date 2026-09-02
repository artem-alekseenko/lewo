/**
 * Durable, non-secret evidence for an unsuccessful executor provider process.
 * Raw stdout/stderr, prompts, workspace paths, and credentials never persist.
 */

import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import type { ExecutionScopeKey } from "../contracts/identifiers.js";
import { decodeExecutionScopeKey } from "../decode/artifacts.js";
import { assertExactKeys, assertObject, failDecode } from "../decode/errors.js";
import { atomicPublishBytes } from "../storage/atomic-file.js";
import { failBoundary, isOrchestrationBoundaryError } from "../storage/errors.js";
import { ensureRunNamespace, runRootSegments } from "../storage/layout.js";
import { ensureDirContained, lookupContainedPath } from "../storage/safe-path.js";
import type { AgentProcessResult } from "./process.js";

const DIAGNOSTIC_DIR = "executor-process-diagnostics";

export interface ExecutorProviderProcessDiagnostic {
  schemaVersion: "executor-provider-process-diagnostic/1";
  logicalImplementationAttempt: number;
  renderAttempt: number;
  terminationReason: "exit" | "spawn_error";
  exitCode: number | null;
  signal: string | null;
  stdout: StreamDiagnostic;
  stderr: StreamDiagnostic;
}

export interface StreamDiagnostic {
  capturedByteLength: number;
  observedByteLength: number;
  truncated: boolean;
  capturedSha256Hex: string;
}

export function buildExecutorProviderProcessDiagnostic(input: {
  logicalImplementationAttempt: number;
  renderAttempt: number;
  processResult: AgentProcessResult;
}): ExecutorProviderProcessDiagnostic {
  const { processResult } = input;
  if (processResult.terminationReason !== "exit" && processResult.terminationReason !== "spawn_error") {
    failBoundary("orchestration_invariant_failed", "executor provider process diagnostic has unsupported termination");
  }
  return {
    schemaVersion: "executor-provider-process-diagnostic/1",
    logicalImplementationAttempt: input.logicalImplementationAttempt,
    renderAttempt: input.renderAttempt,
    terminationReason: processResult.terminationReason,
    exitCode: processResult.exitCode,
    signal: processResult.signal,
    stdout: streamDiagnostic(processResult.stdout),
    stderr: streamDiagnostic(processResult.stderr),
  };
}

export function persistExecutorProviderProcessDiagnostic(input: {
  storageRoot: string;
  executionScopeKey: ExecutionScopeKey;
  diagnostic: ExecutorProviderProcessDiagnostic;
}): void {
  const scope = decodeExecutionScopeKey(input.executionScopeKey);
  const diagnostic = decodeExecutorProviderProcessDiagnostic(input.diagnostic);
  ensureRunNamespace(input.storageRoot, scope);
  ensureDirContained(input.storageRoot, [...runRootSegments(scope), DIAGNOSTIC_DIR]);
  try {
    atomicPublishBytes({
      rootAbs: input.storageRoot,
      relativeSegments: diagnosticRelativeSegments(scope, diagnostic),
      bytes: new TextEncoder().encode(`${JSON.stringify(diagnostic)}\n`),
      mode: 0o440,
    });
  } catch (error) {
    if (isOrchestrationBoundaryError(error)) throw error;
    failBoundary("orchestration_invariant_failed", "executor provider process diagnostic persist failed");
  }
}

export function readExecutorProviderProcessDiagnostic(input: {
  storageRoot: string;
  executionScopeKey: ExecutionScopeKey;
  logicalImplementationAttempt: number;
  renderAttempt: number;
}): ExecutorProviderProcessDiagnostic | null {
  const scope = decodeExecutionScopeKey(input.executionScopeKey);
  const lookup = lookupContainedPath(input.storageRoot, diagnosticRelativeSegments(scope, input));
  if (lookup.kind === "missing") return null;
  try {
    return decodeExecutorProviderProcessDiagnostic(JSON.parse(fs.readFileSync(lookup.value, "utf8")));
  } catch (error) {
    if (error instanceof SyntaxError) {
      failBoundary("orchestration_invariant_failed", "executor provider process diagnostic corrupt");
    }
    throw error;
  }
}

export function executorProviderProcessDiagnosticRelativePath(input: {
  executionScopeKey: ExecutionScopeKey;
  logicalImplementationAttempt: number;
  renderAttempt: number;
}): string {
  const scope = decodeExecutionScopeKey(input.executionScopeKey);
  return path.posix.join(...diagnosticRelativeSegments(scope, input));
}

export function decodeExecutorProviderProcessDiagnostic(value: unknown, label = "ExecutorProviderProcessDiagnostic"): ExecutorProviderProcessDiagnostic {
  assertObject(value, label);
  assertExactKeys(value, ["schemaVersion", "logicalImplementationAttempt", "renderAttempt", "terminationReason", "exitCode", "signal", "stdout", "stderr"], label);
  if (value.schemaVersion !== "executor-provider-process-diagnostic/1") failDecode(`${label}.schemaVersion: unsupported`);
  for (const key of ["logicalImplementationAttempt", "renderAttempt"] as const) {
    if (typeof value[key] !== "number" || !Number.isSafeInteger(value[key]) || value[key] < 0) failDecode(`${label}.${key}: invalid`);
  }
  if (value.terminationReason !== "exit" && value.terminationReason !== "spawn_error") failDecode(`${label}.terminationReason: invalid`);
  if (!(value.exitCode === null || (typeof value.exitCode === "number" && Number.isInteger(value.exitCode) && value.exitCode >= 0 && value.exitCode <= 255))) failDecode(`${label}.exitCode: invalid`);
  if (!(value.signal === null || (typeof value.signal === "string" && /^SIG[A-Z0-9]+$/.test(value.signal)))) failDecode(`${label}.signal: invalid`);
  return {
    schemaVersion: "executor-provider-process-diagnostic/1",
    logicalImplementationAttempt: value.logicalImplementationAttempt as number,
    renderAttempt: value.renderAttempt as number,
    terminationReason: value.terminationReason,
    exitCode: value.exitCode,
    signal: value.signal,
    stdout: decodeStreamDiagnostic(value.stdout, `${label}.stdout`),
    stderr: decodeStreamDiagnostic(value.stderr, `${label}.stderr`),
  };
}

function streamDiagnostic(capture: AgentProcessResult["stdout"]): StreamDiagnostic {
  return {
    capturedByteLength: capture.capturedByteLength,
    observedByteLength: capture.observedByteLength,
    truncated: capture.truncated,
    capturedSha256Hex: crypto.createHash("sha256").update(capture.bytes).digest("hex"),
  };
}

function decodeStreamDiagnostic(value: unknown, label: string): StreamDiagnostic {
  assertObject(value, label);
  assertExactKeys(value, ["capturedByteLength", "observedByteLength", "truncated", "capturedSha256Hex"], label);
  for (const key of ["capturedByteLength", "observedByteLength"] as const) {
    if (typeof value[key] !== "number" || !Number.isSafeInteger(value[key]) || value[key] < 0) failDecode(`${label}.${key}: invalid`);
  }
  if (typeof value.truncated !== "boolean" || typeof value.capturedSha256Hex !== "string" || !/^[0-9a-f]{64}$/.test(value.capturedSha256Hex)) failDecode(`${label}: invalid`);
  return {
    capturedByteLength: value.capturedByteLength as number,
    observedByteLength: value.observedByteLength as number,
    truncated: value.truncated as boolean,
    capturedSha256Hex: value.capturedSha256Hex as string,
  };
}

function diagnosticRelativeSegments(scope: ExecutionScopeKey, ids: { logicalImplementationAttempt: number; renderAttempt: number }): readonly string[] {
  const leaf = `v1-${ids.logicalImplementationAttempt}-${ids.renderAttempt}.json`;
  if (!/^v1-\d+-\d+\.json$/.test(leaf)) failBoundary("orchestration_invariant_failed", "executor provider process diagnostic leaf invalid");
  return [...runRootSegments(scope), DIAGNOSTIC_DIR, leaf];
}
