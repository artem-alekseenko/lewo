/**
 * TA015 Task Plan Authority — trusted Speckit plan bind / digest / resolve /
 * eligibility primitives for capability `003-agent-development-control-plane`.
 *
 * TA016 adds compact execution authority + proveTrustedTaskDefinition Activity.
 */

export {
  PLAN_BOUNDS,
  PLAN_MAX_COMPACT_MANIFEST_BYTES,
  PLAN_MAX_DEPENDS_PER_TASK,
  PLAN_MAX_INSTRUCTION_BYTES,
  PLAN_MAX_LOCATOR_BYTES,
  PLAN_MAX_PHASE_KEY_LENGTH,
  PLAN_MAX_PHASE_NUMBER,
  PLAN_MAX_SOURCE_FILE_BYTES,
  PLAN_MAX_TASK_COUNT,
  PLAN_MAX_TASK_KEY_LENGTH,
} from "./bounds.js";
export {
  TASK_DEFINITION_SCHEMA_VERSION,
  TASK_PLAN_SCHEMA_VERSION,
  TASK_PLAN_SCHEMA_VERSION_V2,
  assertTrustedPlanSnapshotIntegrity,
  canonicalizeTaskDefinitionV1,
  canonicalizeTrustedPlanSnapshotBody,
  computePlanDigest,
  digestTaskDefinitionV1,
  digestTrustedPlanSnapshotBody,
} from "./canonicalize.js";
export { bindTrustedPlan, bindTrustedPlanWithRegistry } from "./bind.js";
export type { BindTrustedPlanDeps } from "./bind.js";
export { selectEligibleTask } from "./eligibility.js";
export {
  PlanAuthorityError,
  failPlan,
  isPlanAuthorityError,
} from "./errors.js";
export type { PlanAuthorityFailureCode } from "./errors.js";
export {
  TRUSTED_PLAN_GIT_ENV,
  readPlanBlobAtRevision,
  resolveExactPlanSourceRevision,
} from "./git-plan-source.js";
export {
  PLAN_MAX_LOCATOR_SEGMENT_CHARS,
  assertValidSourcePlanLocator,
} from "./locator.js";
export { parseSpeckitTasksMarkdown } from "./parse-speckit.js";
export type {
  ParseSpeckitTasksResult,
  ParsedSpeckitTask,
} from "./parse-speckit.js";
export {
  classifyAtxHeadingLine,
  decodeTrustedPhaseKey,
  inspectTrustedPhaseKey,
  parseSpeckitPhaseHeadingLine,
  phaseKeyFromSourceNumber,
  trustedPlanHasPhaseAuthority,
} from "./phase.js";
export type { AtxHeadingLevel } from "./phase.js";
export { resolveTrustedTaskDefinition } from "./resolve.js";
export type { ResolveTrustedTaskDefinitionDeps } from "./resolve.js";
export { resolveExactTaskDefinitionFromAuthority } from "./resolve-from-authority.js";
export type { ResolveFromAuthorityDeps } from "./resolve-from-authority.js";
export {
  TASK_EXECUTION_AUTHORITY_SCHEMA_VERSION,
  buildTrustedTaskExecutionAuthority,
} from "./execution-authority.js";
export type { TrustedTaskExecutionAuthority } from "./execution-authority.js";
export { createPlanActivities } from "./activities.js";
export type { PlanActivities } from "./activities.js";
export {
  assertValidSpeckitTaskId,
  mapSpeckitTaskIdToTaskKey,
} from "./task-key-map.js";
export type {
  BindTrustedPlanRequest,
  CanonicalTaskDefinitionV1,
  EligibleTaskSelection,
  PlanEligibilityCompletion,
  ResolvedTrustedTaskDefinition,
  TrustedPlanSnapshot,
  TrustedPlanTask,
} from "./types.js";
