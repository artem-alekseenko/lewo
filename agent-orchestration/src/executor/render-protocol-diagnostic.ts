/**
 * Durable bounded executor render-protocol diagnostics (TA022).
 *
 * Survives reserved outcome-leaf cleanup so operators can classify
 * render_invalid / execution_draft_invalid without recovering Codex logs.
 * Never stores raw outcome JSON, stdout/stderr, secrets, or prompts.
 *
 * Persistence uses atomicPublishBytes (same-byte reuse / conflict fail-closed).
 * Silent last-writer-wins overwrite is forbidden.
 */

import fs from "node:fs";
import path from "node:path";
import type { ExecutionScopeKey } from "../contracts/identifiers.js";
import type { ExecutorRenderProtocolDiagnostic } from "../contracts/executor-protocol.js";
import { decodeExecutionScopeKey } from "../decode/artifacts.js";
import { DecodeError } from "../decode/errors.js";
import { decodeExecutorRenderProtocolDiagnostic } from "../decode/executor-protocol-diagnostic.js";
import { atomicPublishBytes } from "../storage/atomic-file.js";
import {
  failBoundary,
  isOrchestrationBoundaryError,
} from "../storage/errors.js";
import { ensureRunNamespace, runRootSegments } from "../storage/layout.js";
import {
  ensureDirContained,
  lookupContainedPath,
} from "../storage/safe-path.js";

const DIAGNOSTIC_DIR = "executor-render-diagnostics";

export { decodeExecutorRenderProtocolDiagnostic };

export function persistExecutorRenderProtocolDiagnostic(input: {
  storageRoot: string;
  executionScopeKey: ExecutionScopeKey;
  diagnostic: ExecutorRenderProtocolDiagnostic;
}): void {
  const scope = decodeExecutionScopeKey(input.executionScopeKey);
  ensureRunNamespace(input.storageRoot, scope);
  ensureDirContained(input.storageRoot, [
    ...runRootSegments(scope),
    DIAGNOSTIC_DIR,
  ]);
  const relativeSegments = diagnosticRelativeSegments(scope, input.diagnostic);
  const bytes = new TextEncoder().encode(
    `${JSON.stringify(input.diagnostic)}\n`,
  );
  try {
    // Same identity + same bytes → idempotent reuse (crash/retry safe).
    // Same identity + different bytes → fail closed (never overwrite).
    atomicPublishBytes({
      rootAbs: input.storageRoot,
      relativeSegments,
      bytes,
      mode: 0o440,
    });
  } catch (error) {
    if (isOrchestrationBoundaryError(error)) {
      throw error;
    }
    failBoundary(
      "orchestration_invariant_failed",
      "executor render protocol diagnostic persist failed",
    );
  }
}

/**
 * Read a durable render-protocol diagnostic.
 *
 * - Genuinely absent leaf → null
 * - Containment / symlink / path-integrity failure → fail closed
 * - Corrupt JSON/shape → fail closed
 * - Permission / unexpected I/O (including TOCTOU after presence proof) → fail closed
 *
 * Never collapses unsafe storage into “absent”.
 */
export function readExecutorRenderProtocolDiagnostic(input: {
  storageRoot: string;
  executionScopeKey: ExecutionScopeKey;
  logicalImplementationAttempt: number;
  renderAttempt: number;
}): ExecutorRenderProtocolDiagnostic | null {
  const scope = decodeExecutionScopeKey(input.executionScopeKey);
  const relativeSegments = diagnosticRelativeSegments(scope, {
    logicalImplementationAttempt: input.logicalImplementationAttempt,
    renderAttempt: input.renderAttempt,
  });
  // lookupContainedPath: true absence → missing; symlink/escape/unsafe → throw.
  const lookup = lookupContainedPath(input.storageRoot, relativeSegments);
  if (lookup.kind === "missing") {
    return null;
  }
  let text: string;
  try {
    text = fs.readFileSync(lookup.value, "utf8");
  } catch {
    // Presence was already proven; ENOENT/EACCES/other I/O must not become null.
    failBoundary(
      "orchestration_invariant_failed",
      "executor render protocol diagnostic read failed",
    );
  }
  try {
    return decodeExecutorRenderProtocolDiagnostic(JSON.parse(text));
  } catch (error) {
    if (error instanceof DecodeError || error instanceof SyntaxError) {
      failBoundary(
        "orchestration_invariant_failed",
        "executor render protocol diagnostic corrupt",
      );
    }
    throw error;
  }
}

function diagnosticRelativeSegments(
  scope: ExecutionScopeKey,
  ids: {
    logicalImplementationAttempt: number;
    renderAttempt: number;
  },
): readonly string[] {
  const leaf = `v1-${ids.logicalImplementationAttempt}-${ids.renderAttempt}.json`;
  if (!/^v1-\d+-\d+\.json$/.test(leaf)) {
    failBoundary(
      "orchestration_invariant_failed",
      "executor render protocol diagnostic leaf invalid",
    );
  }
  return [...runRootSegments(scope), DIAGNOSTIC_DIR, leaf];
}

/** Path helper for tests / operators (contained under storage root). */
export function executorRenderDiagnosticRelativePath(input: {
  executionScopeKey: ExecutionScopeKey;
  logicalImplementationAttempt: number;
  renderAttempt: number;
}): string {
  const scope = decodeExecutionScopeKey(input.executionScopeKey);
  return path.posix.join(...diagnosticRelativeSegments(scope, input));
}
