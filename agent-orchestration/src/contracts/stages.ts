import type { NonEmptyExternalBlockCodes } from "./enums.js";
import type { ArtifactBinding } from "./artifacts.js";
import type { TreeRevision } from "./identifiers.js";
import type { ExecutorRenderProtocolDiagnostic } from "./executor-protocol.js";
import type { ModelInvocationResourceUsageV1 } from "./resource-usage.js";

/**
 * Executor / correction stage result. MUST NOT carry TreeRevision.
 *
 * TA011: `render_invalid` is a typed successful Activity outcome for an
 * model process that emitted malformed/missing structured protocol output, or
 * an unsuccessful provider process with bounded durable diagnostics. It is
 * retried only under a fresh render identity, never by replaying a physical
 * Activity attempt.
 *
 * TA022: `render_invalid` MAY carry optional bounded `protocolDiagnostic`.
 * Pre-TA022 Event History values `{ kind: "render_invalid" }` remain valid.
 * Diagnostics never include raw outcome JSON, stdout/stderr, secrets, or prompts.
 */
export type ExecutionStageResult =
  | {
      kind: "draft_ready";
      executionDraft: ArtifactBinding;
      workspaceChange: ArtifactBinding;
      resourceUsage?: ModelInvocationResourceUsageV1;
    }
  | {
      kind: "blocked";
      blockerEvidence: ArtifactBinding;
      externalBlockCodes: NonEmptyExternalBlockCodes;
      resourceUsage?: ModelInvocationResourceUsageV1;
    }
  | {
      kind: "render_invalid";
      protocolDiagnostic?: ExecutorRenderProtocolDiagnostic;
      resourceUsage?: ModelInvocationResourceUsageV1;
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
