/**
 * Public export surface for @lewo/agent-orchestration (TA004–TA018).
 *
 * Workflow entrypoints are consumed via the Worker workflowsPath bundle.
 * This module exports contracts, pure helpers, decoders, report validation,
 * TA007–TA010 Activity trust boundaries, TA011 correction/rework
 * orchestration (RunTaskWorkflow full pipeline), TA012 CommitTaskWorkflow,
 * TA014 authorizeRerun, TA015 trusted Task Plan Authority primitives, TA016
 * DevelopmentRunWorkflow campaign plane, TA017 autonomous commit +
 * TrustedTaskCompletion + Continue-As-New, and TA018 optional remote
 * publication (capability 003).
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
  GitBoundTaskContextProvider,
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
  buildCanonicalAcceptedReviewResultExample,
  buildCanonicalBlockedReviewResultExample,
  buildCanonicalChangesRequiredReviewResultExample,
  buildReviewerResultProtocolDescription,
  inspectReviewResultBytes,
  inspectReviewResultProtocol,
  REVIEW_PROTOCOL_DECODER_CATEGORIES,
  REVIEW_PROTOCOL_FAILURE_CLASSES,
  persistReviewerRenderProtocolDiagnostic,
  readReviewerRenderProtocolDiagnostic,
  buildReviewerRenderProtocolDiagnostic,
} from "./reviewer/index.js";
export type {
  ReviewerRuntimeConfig,
  ReviewerActivities,
  ReviewerProvider,
  ReviewerModel,
  ReviewProtocolDecoderCategory,
  ReviewProtocolFailureClass,
  ReviewResultProtocolInspection,
  ReviewerRenderProtocolDiagnostic,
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

export {
  PublicationService,
  loadPublisherRuntimeConfig,
  createPublicationActivities,
  requireTrustedPublicationActivityScope,
  verifyTrustedPublicationActivityScope,
  PublicationBoundaryError,
  failPublication,
  isPublicationBoundaryError,
  validatePublicationRef,
  validatePublicationRemoteUrl,
} from "./publication/index.js";
export type {
  PublisherRuntimeConfig,
  PublicationActivities,
  PublicationServiceDeps,
} from "./publication/index.js";

export {
  PLAN_BOUNDS,
  PLAN_MAX_COMPACT_MANIFEST_BYTES,
  PLAN_MAX_DEPENDS_PER_TASK,
  PLAN_MAX_INSTRUCTION_BYTES,
  PLAN_MAX_LOCATOR_BYTES,
  PLAN_MAX_LOCATOR_SEGMENT_CHARS,
  PLAN_MAX_PHASE_KEY_LENGTH,
  PLAN_MAX_PHASE_NUMBER,
  PLAN_MAX_SOURCE_FILE_BYTES,
  PLAN_MAX_TASK_COUNT,
  PLAN_MAX_TASK_KEY_LENGTH,
  TASK_DEFINITION_SCHEMA_VERSION,
  TASK_PLAN_SCHEMA_VERSION,
  TASK_PLAN_SCHEMA_VERSION_V2,
  PlanAuthorityError,
  assertTrustedPlanSnapshotIntegrity,
  assertValidSourcePlanLocator,
  assertValidSpeckitTaskId,
  bindTrustedPlan,
  bindTrustedPlanWithRegistry,
  canonicalizeTaskDefinitionV1,
  canonicalizeTrustedPlanSnapshotBody,
  computePlanDigest,
  digestTaskDefinitionV1,
  digestTrustedPlanSnapshotBody,
  failPlan,
  isPlanAuthorityError,
  mapSpeckitTaskIdToTaskKey,
  parseSpeckitTasksMarkdown,
  parseSpeckitPhaseHeadingLine,
  classifyAtxHeadingLine,
  TRUSTED_PLAN_GIT_ENV,
  readPlanBlobAtRevision,
  resolveExactPlanSourceRevision,
  resolveTrustedTaskDefinition,
  resolveExactTaskDefinitionFromAuthority,
  selectEligibleTask,
  createPlanActivities,
  buildTrustedTaskExecutionAuthority,
  TASK_EXECUTION_AUTHORITY_SCHEMA_VERSION,
  decodeTrustedPhaseKey,
  inspectTrustedPhaseKey,
  phaseKeyFromSourceNumber,
  trustedPlanHasPhaseAuthority,
} from "./plan/index.js";
export type {
  BindTrustedPlanDeps,
  BindTrustedPlanRequest,
  CanonicalTaskDefinitionV1,
  EligibleTaskSelection,
  AtxHeadingLevel,
  ParseSpeckitTasksResult,
  ParsedSpeckitTask,
  PlanAuthorityFailureCode,
  PlanEligibilityCompletion,
  PlanActivities,
  ResolveTrustedTaskDefinitionDeps,
  ResolveFromAuthorityDeps,
  ResolvedTrustedTaskDefinition,
  TrustedPlanSnapshot,
  TrustedPlanTask,
  TrustedTaskExecutionAuthority,
} from "./plan/index.js";
