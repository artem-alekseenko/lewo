/**
 * Trusted plan Activities on agent-workspace (TA016).
 *
 * proveTrustedTaskDefinition returns compact TrustedTaskExecutionAuthority only
 * — never ResolvedTrustedTaskDefinition / canonicalUtf8 / instruction body.
 */

import type { TrustedTaskExecutionAuthority } from "./execution-authority.js";
import {
  buildTrustedTaskExecutionAuthority,
} from "./execution-authority.js";
import { isPlanAuthorityError } from "./errors.js";
import { requireDevelopmentRunActivityContext } from "./activity-context.js";
import { resolveTrustedTaskDefinition } from "./resolve.js";
import type { ConfigRepositoryRegistry } from "../workspace/repository-registry.js";
import { DecodeError } from "../decode/errors.js";
import {
  decodeTrustedPlanSnapshot,
} from "../decode/development-run.js";
import { assertValidTaskKey } from "../pure/keys.js";
import { failBoundary } from "../storage/errors.js";
import { rethrowKnownBoundaryAsNonRetryable } from "../runtime/activity-failure.js";
import { assertObject, failDecode } from "../decode/errors.js";

export interface ProveTrustedTaskDefinitionInput {
  readonly plan: unknown;
  readonly taskKey: string;
}

function decodeProveInput(value: unknown): {
  plan: ReturnType<typeof decodeTrustedPlanSnapshot>;
  taskKey: string;
} {
  assertObject(value, "ProveTrustedTaskDefinitionInput");
  for (const key of Object.keys(value)) {
    if (key !== "plan" && key !== "taskKey") {
      failDecode(`ProveTrustedTaskDefinitionInput: unknown field ${key}`);
    }
  }
  if (!("plan" in value) || !("taskKey" in value)) {
    failDecode("ProveTrustedTaskDefinitionInput: missing required fields");
  }
  if (typeof value.taskKey !== "string") {
    failDecode("ProveTrustedTaskDefinitionInput.taskKey: must be string");
  }
  assertValidTaskKey(value.taskKey);
  return {
    plan: decodeTrustedPlanSnapshot(value.plan, "ProveTrustedTaskDefinitionInput.plan"),
    taskKey: value.taskKey,
  };
}

/**
 * Deterministic plan-authority / decode failures must become non-retryable
 * Temporal ApplicationFailures. `failBoundary` alone is insufficient: it throws
 * OrchestrationBoundaryError, which must still pass through
 * `rethrowKnownBoundaryAsNonRetryable`.
 */
function mapPlanFailureToBoundary(error: unknown): never {
  try {
    if (error instanceof DecodeError) {
      failBoundary(
        "orchestration_invariant_failed",
        "malformed plan Activity input",
      );
    }
    if (isPlanAuthorityError(error)) {
      failBoundary(
        "orchestration_invariant_failed",
        `plan authority failed: ${error.code}`,
      );
    }
  } catch (boundaryError) {
    rethrowKnownBoundaryAsNonRetryable(boundaryError);
  }
  rethrowKnownBoundaryAsNonRetryable(error);
}

/**
 * Create plan Activities bound to a trusted repository registry.
 */
export function createPlanActivities(registry: ConfigRepositoryRegistry): {
  proveTrustedTaskDefinition: (
    input: unknown,
  ) => Promise<TrustedTaskExecutionAuthority>;
} {
  return {
    async proveTrustedTaskDefinition(
      input: unknown,
    ): Promise<TrustedTaskExecutionAuthority> {
      let decoded: ReturnType<typeof decodeProveInput>;
      try {
        decoded = decodeProveInput(input);
      } catch (error) {
        mapPlanFailureToBoundary(error);
      }

      try {
        requireDevelopmentRunActivityContext({
          repositoryKey: decoded.plan.sourceRepositoryKey,
          planDigest: decoded.plan.planDigest,
        });
      } catch (error) {
        mapPlanFailureToBoundary(error);
      }

      try {
        const resolved = resolveTrustedTaskDefinition(
          decoded.plan,
          decoded.taskKey,
          {
            resolveRepositoryRoot: (key) => registry.resolve(key),
          },
        );
        // Drop full definition — compact authority only crosses Activity boundary.
        return buildTrustedTaskExecutionAuthority({
          plan: decoded.plan,
          resolved,
        });
      } catch (error) {
        mapPlanFailureToBoundary(error);
      }
    },
  };
}

export type PlanActivities = ReturnType<typeof createPlanActivities>;
