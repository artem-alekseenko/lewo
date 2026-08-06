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
export { FilesystemWorkspaceRegistry } from "./workspace-registry.js";
