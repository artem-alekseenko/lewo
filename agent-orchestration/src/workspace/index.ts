export { requireTrustedActivityScope, verifyClaimedExecutionScopeKey } from "./activity-context.js";
export {
  createWorkspaceActivities,
  type WorkspaceActivities,
} from "./activities.js";
export {
  loadWorkspaceRuntimeConfig,
  type WorkspaceRuntimeConfig,
} from "./config.js";
export {
  archiveTreeRevisionBytes,
  assertExactTreeObject,
  assertOwnedDetachedWorktree,
  assertTreeRevisionAvailable,
  assertWorktreeOwnedByConfiguredRepository,
  createDetachedWorktree,
  measureAndArchiveWorktreeTree,
  measureTrustedTreeRevision,
  readRealIndexHash,
  removeWorktree,
  verifyCommitExists,
  worktreeHeadCommit,
} from "./git-workspace.js";
export {
  DETERMINISTIC_WORKTREE_SEGMENTS,
  lexicalDeterministicWorkspacePath,
  lookupOwnedWorkspacePath,
  resolveOwnedWorkspacePath,
} from "./owned-workspace-path.js";
export { ConfigRepositoryRegistry } from "./repository-registry.js";
export { WorkspaceService, observeWorktreeHead } from "./service.js";
export {
  MapTaskContextProvider,
  UnavailableTaskContextProvider,
} from "./task-context-provider.js";
export { GitBoundTaskContextProvider } from "./git-bound-task-context-provider.js";
export {
  deriveTrustedTaskNamedCommands,
  collectPlanDeclaredCheckFailures,
  TASK_NAMED_COMMANDS_AUTHORITY_SCHEMA_VERSION,
  TASK_NAMED_COMMANDS_AUTHORITY_SOURCE,
} from "./task-named-commands-authority.js";
export type { PlanDeclaredCheckFailure } from "./task-named-commands-authority.js";
export {
  admitBoundPlanDeclaredChecks,
  assertPlanDeclaredChecksAdmit,
  formatPlanDeclaredCheckAdmission,
  PlanDeclaredCheckAdmissionError,
} from "./plan-declared-check-admission.js";
export { FilesystemWorkspaceRegistry } from "./workspace-registry.js";
