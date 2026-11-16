/**
 * Versioned Speckit task-definition canonicalization + digests (TA015).
 *
 * Canonicalization version: `task-definition/speckit-v1`
 * Plan snapshot versions: `task-plan/v1` (legacy, no phaseKey) and
 * `task-plan/v2` (TA028-native, every task carries frozen phaseKey).
 *
 * Checkbox state (`[ ]` / `[x]` / `[X]`) is excluded from the canonical
 * definition and therefore from definitionDigest.
 */

import type {
  TaskDefinitionDigest,
  TaskPlanDigest,
} from "../contracts/digests.js";
import {
  brandTaskDefinitionDigest,
  brandTaskPlanDigest,
} from "../decode/digests.js";
import { sha256HexDigest } from "../validate/hash.js";
import { PLAN_MAX_COMPACT_MANIFEST_BYTES } from "./bounds.js";
import { failPlan, isPlanAuthorityError } from "./errors.js";
import {
  decodeTrustedPhaseKey,
  TASK_PLAN_SCHEMA_VERSION_V2,
  trustedPlanHasPhaseAuthority,
} from "./phase.js";
import {
  isOrdinaryChecksVerificationAuthority,
  TASK_PLAN_SCHEMA_VERSION_V3,
} from "./verification-authority.js";
import type {
  CanonicalTaskDefinitionV1,
  TrustedPlanSnapshot,
  TrustedPlanTask,
} from "./types.js";

export const TASK_DEFINITION_SCHEMA_VERSION =
  "task-definition/speckit-v1" as const;
/** Pre-TA028 compact plan body (no phaseKey). */
export const TASK_PLAN_SCHEMA_VERSION = "task-plan/v1" as const;
/** TA028-native compact plan body (every task carries frozen phaseKey). */
export { TASK_PLAN_SCHEMA_VERSION_V2 } from "./phase.js";

/**
 * Deterministic UTF-8 canonical serialization of a Speckit task definition.
 * Field order is fixed; story null is encoded as JSON null.
 */
export function canonicalizeTaskDefinitionV1(
  definition: CanonicalTaskDefinitionV1,
): string {
  if (definition.schemaVersion !== TASK_DEFINITION_SCHEMA_VERSION) {
    failPlan("plan_parse_failed", "unsupported task-definition schemaVersion");
  }
  return JSON.stringify({
    schemaVersion: definition.schemaVersion,
    taskKey: definition.taskKey,
    sourceTaskId: definition.sourceTaskId,
    parallelizable: definition.parallelizable,
    story: definition.story,
    instruction: definition.instruction,
    dependsOn: [...definition.dependsOn],
  });
}

export function digestTaskDefinitionV1(
  definition: CanonicalTaskDefinitionV1,
): TaskDefinitionDigest {
  const canonical = canonicalizeTaskDefinitionV1(definition);
  return brandTaskDefinitionDigest(
    sha256HexDigest(new TextEncoder().encode(canonical)),
  );
}

/**
 * Compact plan-manifest preimage for planDigest.
 * Excludes planDigest itself. Task order is ordinal/document order.
 *
 * `task-plan/v1` — legacy/pre-TA028 rows (no phaseKey).
 * `task-plan/v2` — TA028-native rows (phaseKey required on every task).
 * `task-plan/v3` — same task rows plus a frozen ordinary-checks authority.
 * Mixed phase presence fails closed. Omitting verificationAuthority keeps
 * the v1/v2 preimage byte-identical.
 */
export function canonicalizeTrustedPlanSnapshotBody(input: {
  sourceRepositoryKey: string;
  planSourceRevision: string;
  sourcePlanLocator: string;
  tasks: readonly TrustedPlanTask[];
  verificationAuthority?: string;
}): string {
  const phaseAware = trustedPlanHasPhaseAuthority(input.tasks);
  const legacySchemaVersion = phaseAware
    ? TASK_PLAN_SCHEMA_VERSION_V2
    : TASK_PLAN_SCHEMA_VERSION;
  const schemaVersion =
    input.verificationAuthority === undefined
      ? legacySchemaVersion
      : TASK_PLAN_SCHEMA_VERSION_V3;
  if (
    input.verificationAuthority !== undefined &&
    !isOrdinaryChecksVerificationAuthority(input.verificationAuthority)
  ) {
    failPlan("invalid_bind_request", "unsupported verification authority");
  }
  const tasks = input.tasks.map((task) => {
      const row: {
        taskKey: string;
        definitionDigest: string;
        dependsOn: string[];
        ordinal: number;
        phaseKey?: string;
      } = {
        taskKey: task.taskKey,
        definitionDigest: task.definitionDigest,
        dependsOn: [...task.dependsOn],
        ordinal: task.ordinal,
      };
      if (phaseAware) {
        row.phaseKey = decodeTrustedPhaseKey(task.phaseKey, "phaseKey");
      }
      return row;
    });
  const body: {
    schemaVersion: string;
    verificationAuthority?: string;
    sourceRepositoryKey: string;
    planSourceRevision: string;
    sourcePlanLocator: string;
    tasks: typeof tasks;
  } = {
    schemaVersion,
    sourceRepositoryKey: input.sourceRepositoryKey,
    planSourceRevision: input.planSourceRevision,
    sourcePlanLocator: input.sourcePlanLocator,
    tasks,
  };
  if (input.verificationAuthority !== undefined) {
    body.verificationAuthority = input.verificationAuthority;
  }
  return JSON.stringify(body);
}

export function digestTrustedPlanSnapshotBody(input: {
  sourceRepositoryKey: string;
  planSourceRevision: string;
  sourcePlanLocator: string;
  tasks: readonly TrustedPlanTask[];
  verificationAuthority?: string;
}): { planDigest: TaskPlanDigest; canonicalUtf8: string } {
  const canonicalUtf8 = canonicalizeTrustedPlanSnapshotBody(input);
  // Workflow-safe UTF-8 byte length (no Node Buffer) — digest bytes unchanged.
  const bytes = new TextEncoder().encode(canonicalUtf8).byteLength;
  if (bytes > PLAN_MAX_COMPACT_MANIFEST_BYTES) {
    failPlan(
      "plan_bounds_exceeded",
      "compact TrustedPlanSnapshot exceeds maximum serialized bytes",
    );
  }
  return {
    planDigest: brandTaskPlanDigest(
      sha256HexDigest(new TextEncoder().encode(canonicalUtf8)),
    ),
    canonicalUtf8,
  };
}

/** Recompute planDigest from an existing snapshot (excluding its digest field). */
export function computePlanDigest(
  snapshot: Omit<TrustedPlanSnapshot, "planDigest">,
): TaskPlanDigest {
  return digestTrustedPlanSnapshotBody({
    sourceRepositoryKey: snapshot.sourceRepositoryKey,
    planSourceRevision: snapshot.planSourceRevision,
    sourcePlanLocator: snapshot.sourcePlanLocator,
    tasks: snapshot.tasks,
    ...(snapshot.verificationAuthority !== undefined
      ? { verificationAuthority: snapshot.verificationAuthority }
      : {}),
  }).planDigest;
}

/**
 * Integrity gate for materially supplied {@link TrustedPlanSnapshot} authority.
 * Recomputes `task-plan/v1` or `task-plan/v2` planDigest from the compact body
 * and requires exact equality with `plan.planDigest`. Fail closed on mismatch.
 *
 * Does not re-read Git; callers that need exact-definition proof must also use
 * {@link resolveTrustedTaskDefinition}.
 */
export function assertTrustedPlanSnapshotIntegrity(
  plan: TrustedPlanSnapshot,
): void {
  if (plan === null || typeof plan !== "object") {
    failPlan("plan_digest_mismatch", "TrustedPlanSnapshot must be an object");
  }
  if (typeof plan.planDigest !== "string" || plan.planDigest.length === 0) {
    failPlan("plan_digest_mismatch", "TrustedPlanSnapshot.planDigest missing");
  }
  if (!Array.isArray(plan.tasks)) {
    failPlan("plan_digest_mismatch", "TrustedPlanSnapshot.tasks must be an array");
  }

  let recomputed: TaskPlanDigest;
  try {
    recomputed = computePlanDigest({
      sourceRepositoryKey: plan.sourceRepositoryKey,
      planSourceRevision: plan.planSourceRevision,
      sourcePlanLocator: plan.sourcePlanLocator,
      tasks: plan.tasks,
      ...(plan.verificationAuthority !== undefined
        ? { verificationAuthority: plan.verificationAuthority }
        : {}),
    });
  } catch (error) {
    // Bounds/shape failures while recomputing still mean the snapshot cannot
    // be trusted as plan authority.
    if (isPlanAuthorityError(error) && error.code === "plan_bounds_exceeded") {
      failPlan(
        "plan_digest_mismatch",
        "TrustedPlanSnapshot compact body exceeds bounds during integrity check",
      );
    }
    throw error;
  }

  if (recomputed !== plan.planDigest) {
    failPlan(
      "plan_digest_mismatch",
      "recomputed planDigest does not match TrustedPlanSnapshot",
    );
  }
}
