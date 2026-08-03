import type { Client } from "@temporalio/client";
import type { RunTaskResult } from "../contracts/results.js";
import { decodeCancelledResult } from "../decode/results.js";

export const REQUEST_CANCELLATION_SIGNAL = "requestCancellation";

export async function requestRunTaskCancellation(
  client: Client,
  workflowId: string,
): Promise<RunTaskResult> {
  const handle = client.workflow.getHandle(workflowId);
  await handle.signal(REQUEST_CANCELLATION_SIGNAL);
  const result = await handle.result();
  return decodeCancelledResult(result);
}
