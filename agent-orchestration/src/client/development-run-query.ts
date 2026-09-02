/**
 * DevelopmentRunWorkflow query / result client helpers (TA016).
 */

import type { Client } from "@temporalio/client";
import type {
  DevelopmentRunResult,
  DevelopmentRunStatus,
} from "../contracts/development-run.js";
import {
  decodeDevelopmentRunResult,
  decodeDevelopmentRunStatus,
} from "../decode/development-run.js";

export const GET_DEVELOPMENT_RUN_STATUS_QUERY = "getDevelopmentRunStatus";

/**
 * Operator-facing state. Workflow queries describe in-memory open execution
 * state; Temporal retains that last state after a Workflow closes. Always
 * consult native execution status first so a terminal workflow cannot be
 * presented as an active task.
 */
export type DevelopmentRunExecutionView =
  | {
      readonly kind: "running";
      readonly temporalExecutionStatus: "RUNNING";
      readonly status: DevelopmentRunStatus;
    }
  | {
      readonly kind: "closed";
      readonly temporalExecutionStatus: Exclude<string, "RUNNING">;
      readonly result: DevelopmentRunResult;
    };

export async function queryDevelopmentRunStatus(
  client: Client,
  workflowId: string,
): Promise<DevelopmentRunStatus> {
  const handle = client.workflow.getHandle(workflowId);
  const raw = await handle.query(GET_DEVELOPMENT_RUN_STATUS_QUERY);
  return decodeDevelopmentRunStatus(raw);
}

export async function queryDevelopmentRunExecutionView(
  client: Client,
  workflowId: string,
): Promise<DevelopmentRunExecutionView> {
  const handle = client.workflow.getHandle(workflowId);
  const description = await handle.describe();
  if (description.status.name === "RUNNING") {
    const raw = await handle.query(GET_DEVELOPMENT_RUN_STATUS_QUERY);
    return {
      kind: "running",
      temporalExecutionStatus: "RUNNING",
      status: decodeDevelopmentRunStatus(raw),
    };
  }
  const raw = await handle.result();
  return {
    kind: "closed",
    temporalExecutionStatus: description.status.name,
    result: decodeDevelopmentRunResult(raw),
  };
}

export async function getDevelopmentRunResult(
  client: Client,
  workflowId: string,
): Promise<DevelopmentRunResult> {
  const handle = client.workflow.getHandle(workflowId);
  const raw = await handle.result();
  return decodeDevelopmentRunResult(raw);
}
