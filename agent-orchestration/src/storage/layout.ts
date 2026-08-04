import type { ExecutionScopeKey } from "../contracts/identifiers.js";
import { assertSafePathSegment, ensureDirContained } from "./safe-path.js";

/**
 * Conceptual storage layout:
 *
 * <storage-root>/
 *   runs/<ExecutionScopeKey>/artifacts|idempotency|workspaces|workspace-registry|workspace-cleanup|snapshot-authorizations/
 *   snapshots/objects/
 *
 * Run directory names are ONLY the validated ExecutionScopeKey (hashed identity),
 * never raw repositoryKey/taskKey/requestCorrelationId/workflowId.
 */
export function runRootSegments(scope: ExecutionScopeKey): readonly string[] {
  assertSafePathSegment(scope, "ExecutionScopeKey");
  return ["runs", scope] as const;
}

export function ensureRunNamespace(
  storageRoot: string,
  scope: ExecutionScopeKey,
): string {
  return ensureDirContained(storageRoot, runRootSegments(scope));
}

export function ensureGlobalSnapshotRoot(storageRoot: string): string {
  return ensureDirContained(storageRoot, ["snapshots", "objects"]);
}
