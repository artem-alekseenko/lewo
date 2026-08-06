/**
 * Public export surface for @lewo/agent-orchestration (TA004–TA012).
 *
 * Workflow entrypoints are consumed via the Worker workflowsPath bundle.
 * This module exports contracts, pure helpers, decoders, report validation,
 * TA007–TA010 Activity trust boundaries, TA011 correction/rework
 * orchestration (RunTaskWorkflow full pipeline), and TA012 CommitTaskWorkflow.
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
  loadTemporalConnectionConfig,
  buildNativeConnectionConnectOptions,
  buildClientConnectionConnectOptions,
} from "./runtime/config.js";
export type {
  TemporalRuntimeConfig,
  TemporalConnectionConfig,
} from "./runtime/config.js";
export { loadRuntimeMode } from "./runtime/mode.js";
export type { LewoRuntimeMode } from "./runtime/mode.js";
export {
  resolveRequiredCapabilityRoots,
  validateProductionCapabilityRoot,
  materializeDevelopmentCapabilityLayout,
} from "./runtime/capability-roots.js";
export type { StorageCapabilityId } from "./runtime/capability-ids.js";
export { ARTIFACT_ROLE_MATRIX, buildArtifactStoreAuthority } from "./runtime/artifact-authority.js";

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
  MapTaskContextProvider,
  UnavailableTaskContextProvider,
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
  buildCorrectionInstruction,
} from "./executor/index.js";
export type {
  ExecutorRuntimeConfig,
  ExecutorActivities,
  AgentExecutor,
  ProviderInvocation,
} from "./executor/index.js";

export {
  ValidationService,
  loadValidationRuntimeConfig,
  createValidationActivities,
  selectRequiredGates,
  parseChangedPathsFromGitStatusShort,
  classifyValidationOutcome,
  buildValidationChildEnvironment,
} from "./validation/index.js";
export type {
  ValidationRuntimeConfig,
  ValidationActivities,
  ValidationGate,
} from "./validation/index.js";

export {
  ReviewerService,
  loadReviewerRuntimeConfig,
  createReviewerActivities,
  createReviewerProvider,
  CodexReviewerProvider,
  CursorReviewerProvider,
  FakeReviewerModel,
  ProcessReviewerModel,
  buildReviewerInstruction,
} from "./reviewer/index.js";
export type {
  ReviewerRuntimeConfig,
  ReviewerActivities,
  ReviewerProvider,
  ReviewerModel,
} from "./reviewer/index.js";

export {
  loadReportValidatorRuntimeConfig,
  createReportValidatorActivities,
} from "./report-validator/index.js";
export type {
  ReportValidatorRuntimeConfig,
  ReportValidatorActivities,
} from "./report-validator/index.js";

export {
  CommitService,
  loadCommitRuntimeConfig,
  createCommitActivities,
  requireTrustedCommitActivityScope,
  verifyTrustedCommitActivityScope,
  CommitBoundaryError,
  failCommit,
  isCommitBoundaryError,
  validateCommitTargetRef,
} from "./commit/index.js";
export type {
  CommitRuntimeConfig,
  CommitActivities,
  CommitServiceDeps,
} from "./commit/index.js";
