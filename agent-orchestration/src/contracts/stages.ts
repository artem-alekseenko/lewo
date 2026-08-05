import type { NonEmptyExternalBlockCodes } from "./enums.js";
import type { ArtifactBinding } from "./artifacts.js";
import type { TreeRevision } from "./identifiers.js";

/**
 * Executor / correction stage result. MUST NOT carry TreeRevision.
 *
 * TA011: `render_invalid` is a typed successful Activity outcome for an
 * otherwise-completed model process that emitted malformed/missing structured
 * protocol output. It is not an external blocker, not a correction trigger,
 * and not a Temporal infrastructure failure.
 */
export type ExecutionStageResult =
  | {
      kind: "draft_ready";
      executionDraft: ArtifactBinding;
      workspaceChange: ArtifactBinding;
    }
  | {
      kind: "blocked";
      blockerEvidence: ArtifactBinding;
      externalBlockCodes: NonEmptyExternalBlockCodes;
    }
  | {
      kind: "render_invalid";
    };

export type ValidationStageResult =
  | {
      kind: "passed";
      validationResult: ArtifactBinding;
      validatedTreeRevision: TreeRevision;
    }
  | {
      kind: "failed_domain";
      validationResult: ArtifactBinding;
    }
  | {
      kind: "blocked_external";
      validationResult: ArtifactBinding;
      measuredTreeRevision: TreeRevision;
      externalBlockCodes: NonEmptyExternalBlockCodes;
    }
  | {
      kind: "failed_technical";
      validationResult: ArtifactBinding;
    };
