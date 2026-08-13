/**
 * Compact trusted task-execution authority (TA016).
 *
 * Carries Git binding + digests only — never human-readable task body,
 * canonicalUtf8, prompts, secrets, or absolute paths.
 */

import type {
  TaskDefinitionDigest,
  TaskPlanDigest,
} from "../contracts/digests.js";
import type { TreeRevision } from "../contracts/identifiers.js";
import type { ResolvedTrustedTaskDefinition } from "./types.js";
import type { TrustedPlanSnapshot } from "./types.js";

export const TASK_EXECUTION_AUTHORITY_SCHEMA_VERSION =
  "task-execution-authority/1" as const;

/**
 * Compact campaign → RunTask → executor authority bridge.
 * Full definition is resolved only inside trusted Activities.
 */
export interface TrustedTaskExecutionAuthority {
  readonly schemaVersion: typeof TASK_EXECUTION_AUTHORITY_SCHEMA_VERSION;
  readonly planDigest: TaskPlanDigest;
  readonly sourceRepositoryKey: string;
  readonly planSourceRevision: TreeRevision;
  readonly sourcePlanLocator: string;
  readonly taskKey: string;
  readonly definitionDigest: TaskDefinitionDigest;
}

/**
 * Build compact authority from a proven plan + resolved definition.
 * Drops canonicalUtf8 / instruction body.
 */
export function buildTrustedTaskExecutionAuthority(input: {
  plan: TrustedPlanSnapshot;
  resolved: ResolvedTrustedTaskDefinition;
}): TrustedTaskExecutionAuthority {
  return {
    schemaVersion: TASK_EXECUTION_AUTHORITY_SCHEMA_VERSION,
    planDigest: input.plan.planDigest,
    sourceRepositoryKey: input.plan.sourceRepositoryKey,
    planSourceRevision: input.plan.planSourceRevision,
    sourcePlanLocator: input.plan.sourcePlanLocator,
    taskKey: input.resolved.taskKey,
    definitionDigest: input.resolved.definitionDigest,
  };
}
