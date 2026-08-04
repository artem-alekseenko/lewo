/**
 * Public export surface for @lewo/agent-orchestration (TA004–TA008).
 *
 * Workflow entrypoints are consumed via the Worker workflowsPath bundle.
 * This module exports contracts, pure helpers, decoders, validation core,
 * TA007 storage/canonical/workspace trust-boundary APIs, and TA008 executor.
 */

export * from "./contracts/index.js";
export * from "./decode/index.js";
export * from "./pure/index.js";
export * from "./validate/index.js";
export * from "./canonical/index.js";
export * from "./runtime/task-queues.js";
export {
  DEFAULT_TEMPORAL_ADDRESS,
  DEFAULT_TEMPORAL_NAMESPACE,
  loadTemporalRuntimeConfig,
} from "./runtime/config.js";

export {
  OrchestrationBoundaryError,
  failBoundary,
  isOrchestrationBoundaryError,
  FilesystemArtifactStore,
  FilesystemLocalIdempotencyStore,
  FilesystemSnapshotObjectStore,
  FilesystemSnapshotAuthorizationStore,
  makeTempStorageRoot,
} from "./storage/index.js";
export type { ArtifactStore } from "./storage/index.js";

export {
  WorkspaceService,
  ConfigRepositoryRegistry,
  loadWorkspaceRuntimeConfig,
  createWorkspaceActivities,
  requireTrustedActivityScope,
} from "./workspace/index.js";
export type {
  WorkspaceRuntimeConfig,
  WorkspaceActivities,
} from "./workspace/index.js";

export {
  ExecutorService,
  loadExecutorRuntimeConfig,
  createExecutorActivities,
  createAgentExecutor,
  CodexAgentExecutor,
  CursorAgentExecutor,
  buildExecutorInstruction,
} from "./executor/index.js";
export type {
  ExecutorRuntimeConfig,
  ExecutorActivities,
  AgentExecutor,
  ProviderInvocation,
} from "./executor/index.js";
