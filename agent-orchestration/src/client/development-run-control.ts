/**
 * DevelopmentRun pause / resume client helpers (TA019).
 *
 * Operator supplies only workflowId. Resume never accepts taskKey / plan /
 * completions / executionBaseRevision / correlation ids / child Workflow IDs.
 */

import type { Client } from "@temporalio/client";

export const REQUEST_DEVELOPMENT_RUN_PAUSE_SIGNAL =
  "requestDevelopmentRunPause";
export const REQUEST_DEVELOPMENT_RUN_RESUME_SIGNAL =
  "requestDevelopmentRunResume";

export async function pauseDevelopmentRun(
  client: Client,
  workflowId: string,
): Promise<{ workflowId: string; signal: typeof REQUEST_DEVELOPMENT_RUN_PAUSE_SIGNAL }> {
  if (typeof workflowId !== "string" || workflowId.length === 0) {
    throw new Error("pauseDevelopmentRun requires workflowId");
  }
  const handle = client.workflow.getHandle(workflowId);
  await handle.signal(REQUEST_DEVELOPMENT_RUN_PAUSE_SIGNAL);
  return { workflowId, signal: REQUEST_DEVELOPMENT_RUN_PAUSE_SIGNAL };
}

export async function resumeDevelopmentRun(
  client: Client,
  workflowId: string,
): Promise<{ workflowId: string; signal: typeof REQUEST_DEVELOPMENT_RUN_RESUME_SIGNAL }> {
  if (typeof workflowId !== "string" || workflowId.length === 0) {
    throw new Error("resumeDevelopmentRun requires workflowId");
  }
  const handle = client.workflow.getHandle(workflowId);
  await handle.signal(REQUEST_DEVELOPMENT_RUN_RESUME_SIGNAL);
  return { workflowId, signal: REQUEST_DEVELOPMENT_RUN_RESUME_SIGNAL };
}
