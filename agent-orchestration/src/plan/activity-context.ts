/**
 * Activity context guard for TA016 plan definition-proof Activities.
 * Requires the scheduling Workflow to be the canonical DevelopmentRunWorkflow.
 */

import { activityInfo } from "@temporalio/activity";
import type { TaskPlanDigest } from "../contracts/digests.js";
import { buildDevelopmentRunWorkflowId } from "../pure/development-run-workflow-id.js";
import { failBoundary } from "../storage/errors.js";

/**
 * Fail closed unless this Activity was scheduled by
 * `lewo:development:v1:<repositoryKey>:<planDigestHex>`.
 */
export function requireDevelopmentRunActivityContext(input: {
  repositoryKey: string;
  planDigest: TaskPlanDigest | string;
}): { namespace: string; workflowId: string } {
  let info: ReturnType<typeof activityInfo>;
  try {
    info = activityInfo();
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      "Activity requires Temporal Activity context",
    );
  }

  const workflowId = info.workflowExecution?.workflowId;
  if (
    workflowId === undefined ||
    workflowId.length === 0 ||
    info.namespace.length === 0
  ) {
    failBoundary(
      "orchestration_invariant_failed",
      "Activity requires scheduling Workflow identity",
    );
  }

  let expected: string;
  try {
    expected = buildDevelopmentRunWorkflowId(
      input.repositoryKey,
      input.planDigest,
    );
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      "invalid DevelopmentRun Activity identity binding",
    );
  }

  if (workflowId !== expected) {
    failBoundary(
      "orchestration_invariant_failed",
      "Activity context is not the expected DevelopmentRunWorkflow",
    );
  }

  return { namespace: info.namespace, workflowId };
}
