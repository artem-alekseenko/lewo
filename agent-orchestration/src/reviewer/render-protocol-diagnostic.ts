/**
 * Durable bounded reviewer render-protocol diagnostics (TA023).
 *
 * Survives ephemeral reviewer-view / reviewer-output cleanup so operators can
 * classify review_result_invalid without recovering Codex last-message bytes.
 * Never stores raw review JSON, summaries, findings, stdout/stderr, secrets,
 * prompts, or rejection message text.
 *
 * Persisted under the dedicated `reviewer-protocol-diagnostics` capability
 * (not reviewer-attempts). Persistence uses atomicPublishBytes (same-byte
 * reuse / conflict fail-closed). Silent last-writer-wins overwrite is forbidden.
 */

import fs from "node:fs";
import path from "node:path";
import type { ExecutionScopeKey } from "../contracts/identifiers.js";
import type { ReviewerRenderProtocolDiagnostic } from "../contracts/reviewer-protocol.js";
import { decodeExecutionScopeKey } from "../decode/artifacts.js";
import { DecodeError } from "../decode/errors.js";
import { decodeReviewerRenderProtocolDiagnostic } from "../decode/reviewer-protocol-diagnostic.js";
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

const DIAGNOSTIC_DIR = "reviewer-render-diagnostics";

export { decodeReviewerRenderProtocolDiagnostic };

export function persistReviewerRenderProtocolDiagnostic(input: {
  storageRoot: string;
  executionScopeKey: ExecutionScopeKey;
  diagnostic: ReviewerRenderProtocolDiagnostic;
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
      "reviewer render protocol diagnostic persist failed",
    );
  }
}

/**
 * Read a durable reviewer render-protocol diagnostic.
 *
 * - Genuinely absent leaf → null
 * - Containment / symlink / path-integrity failure → fail closed
 * - Corrupt JSON/shape → fail closed
 * - Permission / unexpected I/O after presence proof → fail closed
 */
export function readReviewerRenderProtocolDiagnostic(input: {
  storageRoot: string;
  executionScopeKey: ExecutionScopeKey;
  logicalReviewAttempt: number;
  renderAttempt: number;
}): ReviewerRenderProtocolDiagnostic | null {
  const scope = decodeExecutionScopeKey(input.executionScopeKey);
  const relativeSegments = diagnosticRelativeSegments(scope, {
    logicalReviewAttempt: input.logicalReviewAttempt,
    renderAttempt: input.renderAttempt,
  });
  const lookup = lookupContainedPath(input.storageRoot, relativeSegments);
  if (lookup.kind === "missing") {
    return null;
  }
  let text: string;
  try {
    text = fs.readFileSync(lookup.value, "utf8");
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer render protocol diagnostic read failed",
    );
  }
  try {
    return decodeReviewerRenderProtocolDiagnostic(JSON.parse(text));
  } catch (error) {
    if (error instanceof DecodeError || error instanceof SyntaxError) {
      failBoundary(
        "orchestration_invariant_failed",
        "reviewer render protocol diagnostic corrupt",
      );
    }
    throw error;
  }
}

function diagnosticRelativeSegments(
  scope: ExecutionScopeKey,
  ids: {
    logicalReviewAttempt: number;
    renderAttempt: number;
  },
): readonly string[] {
  const leaf = `v1-${ids.logicalReviewAttempt}-${ids.renderAttempt}.json`;
  if (!/^v1-\d+-\d+\.json$/.test(leaf)) {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer render protocol diagnostic leaf invalid",
    );
  }
  return [...runRootSegments(scope), DIAGNOSTIC_DIR, leaf];
}

export function reviewerRenderDiagnosticRelativePath(input: {
  executionScopeKey: ExecutionScopeKey;
  logicalReviewAttempt: number;
  renderAttempt: number;
}): string {
  const scope = decodeExecutionScopeKey(input.executionScopeKey);
  return path.posix.join(...diagnosticRelativeSegments(scope, input));
}
