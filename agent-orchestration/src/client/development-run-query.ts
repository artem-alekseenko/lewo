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

export async function queryDevelopmentRunStatus(
  client: Client,
  workflowId: string,
): Promise<DevelopmentRunStatus> {
  const handle = client.workflow.getHandle(workflowId);
  const raw = await handle.query(GET_DEVELOPMENT_RUN_STATUS_QUERY);
  return decodeDevelopmentRunStatus(raw);
}

export async function getDevelopmentRunResult(
  client: Client,
  workflowId: string,
): Promise<DevelopmentRunResult> {
  const handle = client.workflow.getHandle(workflowId);
  const raw = await handle.result();
  return decodeDevelopmentRunResult(raw);
}
