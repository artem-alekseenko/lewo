import type { Client } from "@temporalio/client";

export type QueryName =
  | "getRunStatus"
  | "getCurrentStage"
  | "getArtifactRefs"
  | "getAttemptSummary";

const QUERY_NAMES = new Set<QueryName>([
  "getRunStatus",
  "getCurrentStage",
  "getArtifactRefs",
  "getAttemptSummary",
]);

export function parseQueryName(value: string): QueryName {
  if (!QUERY_NAMES.has(value as QueryName)) {
    throw new Error(
      `unknown query: ${value} (expected one of ${[...QUERY_NAMES].join(", ")})`,
    );
  }
  return value as QueryName;
}

export async function queryRunTaskWorkflow(
  client: Client,
  workflowId: string,
  queryName: QueryName,
): Promise<unknown> {
  const handle = client.workflow.getHandle(workflowId);
  return handle.query(queryName);
}
