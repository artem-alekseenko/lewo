/**
 * Initial vs Continue-As-New continuation discrimination for DevelopmentRunWorkflow.
 *
 * Single production path: Workflow entry uses this classifier; unit tests cover
 * the same function (no divergent decoder path for tests).
 */

import type {
  DevelopmentRunCheckpoint,
  DevelopmentRunInput,
} from "../contracts/development-run.js";
import {
  DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION,
  DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V2,
  DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V3,
} from "../contracts/development-run.js";
import {
  decodeDevelopmentRunCheckpoint,
  decodeDevelopmentRunInput,
} from "../decode/development-run.js";

export class DevelopmentRunInvocationError extends Error {
  readonly workflowFailureCode = "orchestration_invariant_failed" as const;

  constructor(message: string) {
    super(message);
    this.name = "DevelopmentRunInvocationError";
  }
}

export type DevelopmentRunInvocationClassification =
  | { readonly kind: "initial"; readonly input: DevelopmentRunInput }
  | {
      readonly kind: "continuation";
      readonly checkpoint: DevelopmentRunCheckpoint;
    };

function looksLikeCheckpoint(value: unknown): boolean {
  if (value === null || typeof value !== "object" || !("schemaVersion" in value)) {
    return false;
  }
  const schemaVersion = (value as { schemaVersion?: unknown }).schemaVersion;
  return (
    schemaVersion === DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION ||
    schemaVersion === DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V2 ||
    schemaVersion === DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V3
  );
}

function looksLikeInitialInput(value: unknown): boolean {
  return (
    value !== null &&
    typeof value === "object" &&
    "runTaskRequestCorrelationId" in value &&
    !("schemaVersion" in value) &&
    !("completed" in value)
  );
}

/**
 * External starts may carry `completionBaseline` (TA019 adopt) but never a raw
 * `completed[]`: TrustedTaskCompletion is only ever supervisor-derived.
 */
function hasCompletedInjection(value: unknown): boolean {
  return (
    value !== null &&
    typeof value === "object" &&
    "completed" in value
  );
}

/**
 * Classify DevelopmentRunWorkflow entry payload.
 *
 * @param continuedFromExecutionRunId - from workflowInfo(); non-empty ⇒ continuation
 * @param rawPayload - Temporal Workflow input (untrusted until decoded)
 */
export function classifyDevelopmentRunInvocation(args: {
  readonly continuedFromExecutionRunId: string | undefined | null;
  readonly rawPayload: unknown;
}): DevelopmentRunInvocationClassification {
  const isContinuation =
    typeof args.continuedFromExecutionRunId === "string" &&
    args.continuedFromExecutionRunId.length > 0;

  if (isContinuation) {
    if (
      looksLikeInitialInput(args.rawPayload) ||
      !looksLikeCheckpoint(args.rawPayload)
    ) {
      throw new DevelopmentRunInvocationError(
        "continuation run rejected initial-start / non-checkpoint payload",
      );
    }
    try {
      const checkpoint = decodeDevelopmentRunCheckpoint(args.rawPayload);
      return { kind: "continuation", checkpoint };
    } catch (error) {
      throw new DevelopmentRunInvocationError(
        error instanceof Error ? error.message : "checkpoint decode failed",
      );
    }
  }

  // External / initial start — reject forged continuation payloads.
  if (looksLikeCheckpoint(args.rawPayload) || hasCompletedInjection(args.rawPayload)) {
    throw new DevelopmentRunInvocationError(
      "initial start rejected continuation / completed payload",
    );
  }

  try {
    const input = decodeDevelopmentRunInput(args.rawPayload);
    return { kind: "initial", input };
  } catch (error) {
    throw new DevelopmentRunInvocationError(
      error instanceof Error ? error.message : "initial input decode failed",
    );
  }
}
