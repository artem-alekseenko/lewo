import type { NonEmptyExternalBlockCodes } from "./enums.js";
import type { ArtifactBinding } from "./artifacts.js";
import type { TreeRevision } from "./identifiers.js";

/**
 * Executor stage result. MUST NOT carry TreeRevision.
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
