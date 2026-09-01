/**
 * Test-only Workflow bundle for TA016 terminal mapping probes.
 *
 * Exports production DevelopmentRunWorkflow plus a controllable
 * `RunTaskWorkflow` stub (same Temporal type name). Production Workflow API
 * and the production `dist/workflows` bundle are unchanged.
 *
 * Stub behavior is selected by the sole plan taskKey:
 * - t070 → typed FailedResult (identity matches)
 * - t071 → malformed child result
 * - t072 → taskKey identity mismatch
 * - t073 → requestCorrelationId identity mismatch
 * - t074 → executionScopeKey identity mismatch
 * - t080 → identity-valid FailedResult with NO resourceUsage (TA030 B1/B2)
 */

import { workflowInfo } from "@temporalio/workflow";
import type { RunTaskInput } from "../../src/contracts/identifiers.js";
import { decodeRunTaskWorkflowInput } from "../../src/decode/input.js";
import { deriveExecutionScopeKey } from "../../src/pure/execution-scope.js";
import { buildFailedResult } from "../../src/pure/terminal-results.js";

export { DevelopmentRunWorkflow } from "../../src/workflows/development-run.js";
export {
  getArtifactRefs,
  getAttemptSummary,
  getCurrentStage,
  getDevelopmentRunStatus,
  getRunStatus,
  requestCancellation,
} from "../../src/workflows/definitions.js";

function matchingIdentity(input: RunTaskInput) {
  const info = workflowInfo();
  return {
    executionScopeKey: deriveExecutionScopeKey({
      namespace: info.namespace,
      workflowId: info.workflowId,
      requestCorrelationId: input.requestCorrelationId,
    }),
    taskKey: input.taskKey,
    requestCorrelationId: input.requestCorrelationId,
    correctionAttempts: 0,
  };
}

/**
 * Controllable child for DevelopmentRun terminal mapping tests.
 * Registered under the production child type name `RunTaskWorkflow`.
 */
export async function RunTaskWorkflow(rawInput: unknown): Promise<unknown> {
  const input = decodeRunTaskWorkflowInput(rawInput);
  const identity = matchingIdentity(input);

  switch (input.taskKey) {
    case "t070":
      return buildFailedResult(identity, "implementation_report_invalid");
    case "t071":
      return { outcome: "ready_for_commit", notAValidRunTaskResult: true };
    case "t072":
      return buildFailedResult(
        { ...identity, taskKey: "t999" },
        "implementation_report_invalid",
      );
    case "t073":
      return buildFailedResult(
        {
          ...identity,
          requestCorrelationId: "ffffffff-ffff-4fff-8fff-ffffffffffff",
        },
        "implementation_report_invalid",
      );
    case "t074":
      return buildFailedResult(
        {
          ...identity,
          // Valid grammar, wrong scope (all zeros base32-ish length via derive of foreign ids).
          executionScopeKey: deriveExecutionScopeKey({
            namespace: "foreign-namespace",
            workflowId: "lewo:v1:foreign:t074",
            requestCorrelationId: "00000000-0000-4000-8000-000000000000",
          }),
        },
        "implementation_report_invalid",
      );
    case "t080":
      // TA030 B1/B2: identity-valid FailedResult with NO resourceUsage.
      return buildFailedResult(identity, "implementation_report_invalid");
    default:
      return buildFailedResult(identity, "orchestration_invariant_failed");
  }
}
