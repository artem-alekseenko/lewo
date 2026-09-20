import type { TaskContinuationScope } from "../contracts/identifiers.js";

/**
 * Evidence can cross a retry only when all authority inputs are unchanged.
 * This is deliberately pure so both campaign and task workflows can enforce
 * the same rule before reusing any prior artifact.
 */
export function canReuseTaskContinuationScope(input: {
  scope: TaskContinuationScope;
  definitionDigest: string;
  treeRevision: string;
}): boolean {
  return (
    input.scope.schemaVersion === "task-continuation-scope/1" &&
    input.scope.sourceDefinitionDigest === input.definitionDigest &&
    input.scope.sourceTreeRevision === input.treeRevision &&
    input.scope.artifactRefs.length > 0
  );
}
