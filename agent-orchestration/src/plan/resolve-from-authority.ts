/**
 * Exact definition resolve from compact TrustedTaskExecutionAuthority (TA016).
 *
 * Re-reads Git at planSourceRevision:sourcePlanLocator and proves
 * definitionDigest. Does not trust working-tree tasks.md.
 */

import {
  canonicalizeTaskDefinitionV1,
  digestTaskDefinitionV1,
} from "./canonicalize.js";
import { failPlan } from "./errors.js";
import type { TrustedTaskExecutionAuthority } from "./execution-authority.js";
import { TASK_EXECUTION_AUTHORITY_SCHEMA_VERSION } from "./execution-authority.js";
import { readPlanBlobAtRevision } from "./git-plan-source.js";
import { parseSpeckitTasksMarkdown } from "./parse-speckit.js";
import type { ResolvedTrustedTaskDefinition } from "./types.js";

export interface ResolveFromAuthorityDeps {
  readonly resolveRepositoryRoot: (repositoryKey: string) => string;
}

/**
 * Prove exact frozen task definition from compact campaign authority.
 */
export function resolveExactTaskDefinitionFromAuthority(
  authority: TrustedTaskExecutionAuthority,
  deps: ResolveFromAuthorityDeps,
): ResolvedTrustedTaskDefinition {
  if (
    authority === null ||
    typeof authority !== "object" ||
    authority.schemaVersion !== TASK_EXECUTION_AUTHORITY_SCHEMA_VERSION
  ) {
    failPlan("definition_digest_mismatch", "invalid task execution authority");
  }

  let repositoryRoot: string;
  try {
    repositoryRoot = deps.resolveRepositoryRoot(authority.sourceRepositoryKey);
  } catch {
    failPlan(
      "repository_key_mismatch",
      "authority sourceRepositoryKey is unknown or mismatched",
    );
  }

  const markdown = readPlanBlobAtRevision({
    repositoryRoot,
    planSourceRevision: authority.planSourceRevision,
    sourcePlanLocator: authority.sourcePlanLocator,
  });

  const parsed = parseSpeckitTasksMarkdown(markdown);
  const found = parsed.tasks.find((t) => t.taskKey === authority.taskKey);
  if (found === undefined) {
    failPlan("task_not_in_plan", "taskKey absent at bound plan source revision");
  }

  const definitionDigest = digestTaskDefinitionV1(found.canonical);
  if (definitionDigest !== authority.definitionDigest) {
    failPlan(
      "definition_digest_mismatch",
      "recomputed definitionDigest does not match authority",
    );
  }

  return {
    taskKey: found.taskKey,
    definitionDigest,
    canonical: found.canonical,
    canonicalUtf8: canonicalizeTaskDefinitionV1(found.canonical),
  };
}
