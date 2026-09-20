import type { TaskContinuationScope } from "../contracts/identifiers.js";

/**
 * Evidence can cross a retry only when all authority inputs are unchanged.
 * This is deliberately pure so both campaign and task workflows can enforce
 * the same rule before reusing any prior artifact.
 */
export function canReuseTaskContinuationScope(input: {
  scope: TaskContinuationScope;
  previousExecutionScopeKey: string;
  baseRevision: string;
  taskKey: string;
  definitionDigest: string;
  agentPolicyVersion: string;
}): boolean {
  return (
    input.scope.schemaVersion === "task-continuation-scope/1" &&
    input.scope.sourceExecutionScopeKey === input.previousExecutionScopeKey &&
    input.scope.sourceBaseRevision === input.baseRevision &&
    input.scope.taskKey === input.taskKey &&
    input.scope.sourceDefinitionDigest === input.definitionDigest &&
    input.scope.agentPolicyVersion === input.agentPolicyVersion &&
    input.scope.sourceTreeRevision === input.scope.snapshot.treeRevision &&
    ((input.scope.executionDraft === undefined && input.scope.workspaceChange === undefined && input.scope.draftSnapshot === undefined) ||
      (input.scope.executionDraft !== undefined && input.scope.workspaceChange !== undefined && input.scope.draftSnapshot !== undefined)) &&
    ((input.scope.validatedSnapshot === undefined && input.scope.validationResult === undefined) ||
      (input.scope.validatedSnapshot !== undefined && input.scope.validationResult !== undefined &&
        input.scope.executionDraft !== undefined &&
        input.scope.validatedSnapshot.treeRevision === input.scope.sourceTreeRevision))
  );
}
