/**
 * Decode TrustedDevelopmentCompletionBaselineV1 (TA019).
 */

import {
  TRUSTED_DEVELOPMENT_COMPLETION_BASELINE_SCHEMA_VERSION,
  type BaselineTaskCompletion,
  type TrustedDevelopmentCompletionBaselineV1,
} from "../contracts/development-completion-baseline.js";
import type { TrustedPlanSnapshot } from "../plan/types.js";
import {
  assertTrustedDevelopmentCompletionBaseline,
  DevelopmentCompletionBaselineError,
} from "../pure/development-completion-baseline.js";
import { mapSpeckitTaskIdToTaskKey } from "../plan/task-key-map.js";
import { assertValidRepositoryKey, assertValidTaskKey } from "../pure/keys.js";
import { assertValidSpeckitTaskId } from "../plan/task-key-map.js";
import {
  decodeTaskDefinitionDigest,
  decodeTaskPlanDigest,
} from "./digests.js";
import { assertExactKeys, assertObject, failDecode } from "./errors.js";
import { decodeTreeRevision } from "./stages.js";

function decodeBaselineTaskCompletion(
  value: unknown,
  label: string,
): BaselineTaskCompletion {
  assertObject(value, label);
  assertExactKeys(
    value,
    ["taskKey", "definitionDigest", "sourceTaskId"],
    label,
  );
  if (typeof value.taskKey !== "string") {
    failDecode(`${label}.taskKey: must be string`);
  }
  assertValidTaskKey(value.taskKey);
  if (typeof value.sourceTaskId !== "string") {
    failDecode(`${label}.sourceTaskId: must be string`);
  }
  try {
    assertValidSpeckitTaskId(value.sourceTaskId);
  } catch {
    failDecode(`${label}.sourceTaskId: malformed Speckit id`);
  }
  if (mapSpeckitTaskIdToTaskKey(value.sourceTaskId) !== value.taskKey) {
    failDecode(`${label}: sourceTaskId/taskKey mapping mismatch`);
  }
  return {
    taskKey: value.taskKey,
    definitionDigest: decodeTaskDefinitionDigest(
      value.definitionDigest,
      `${label}.definitionDigest`,
    ),
    sourceTaskId: value.sourceTaskId,
  };
}

/**
 * Decode compact trusted baseline. When `plan` is provided, integrity is proven.
 */
export function decodeTrustedDevelopmentCompletionBaseline(
  value: unknown,
  label = "TrustedDevelopmentCompletionBaseline",
  plan?: TrustedPlanSnapshot,
): TrustedDevelopmentCompletionBaselineV1 {
  assertObject(value, label);
  assertExactKeys(
    value,
    [
      "schemaVersion",
      "sourceRepositoryKey",
      "planSourceRevision",
      "sourcePlanLocator",
      "planDigest",
      "baselineSourceLocator",
      "baselineDigest",
      "tasks",
    ],
    label,
  );
  if (value.schemaVersion !== TRUSTED_DEVELOPMENT_COMPLETION_BASELINE_SCHEMA_VERSION) {
    failDecode(`${label}.schemaVersion: unsupported`);
  }
  if (typeof value.sourceRepositoryKey !== "string") {
    failDecode(`${label}.sourceRepositoryKey: must be string`);
  }
  assertValidRepositoryKey(value.sourceRepositoryKey);
  if (typeof value.sourcePlanLocator !== "string") {
    failDecode(`${label}.sourcePlanLocator: must be string`);
  }
  if (value.sourcePlanLocator.length === 0) {
    failDecode(`${label}.sourcePlanLocator: must be non-empty`);
  }
  if (typeof value.baselineSourceLocator !== "string") {
    failDecode(`${label}.baselineSourceLocator: must be string`);
  }
  if (value.baselineSourceLocator.length === 0) {
    failDecode(`${label}.baselineSourceLocator: must be non-empty`);
  }
  if (!Array.isArray(value.tasks) || value.tasks.length === 0) {
    failDecode(`${label}.tasks: must be non-empty array`);
  }
  const tasks = value.tasks.map((entry, i) =>
    decodeBaselineTaskCompletion(entry, `${label}.tasks[${i}]`),
  );
  const baseline: TrustedDevelopmentCompletionBaselineV1 = {
    schemaVersion: TRUSTED_DEVELOPMENT_COMPLETION_BASELINE_SCHEMA_VERSION,
    sourceRepositoryKey: value.sourceRepositoryKey,
    planSourceRevision: decodeTreeRevision(
      value.planSourceRevision,
      `${label}.planSourceRevision`,
    ),
    sourcePlanLocator: value.sourcePlanLocator,
    planDigest: decodeTaskPlanDigest(value.planDigest, `${label}.planDigest`),
    baselineSourceLocator: value.baselineSourceLocator,
    baselineDigest: decodeTaskPlanDigest(
      value.baselineDigest,
      `${label}.baselineDigest`,
    ),
    tasks,
  };
  if (plan !== undefined) {
    try {
      assertTrustedDevelopmentCompletionBaseline(baseline, plan);
    } catch (error) {
      failDecode(
        `${label}: ${
          error instanceof DevelopmentCompletionBaselineError ||
          error instanceof Error
            ? error.message
            : "baseline integrity failed"
        }`,
      );
    }
  }
  return baseline;
}

/**
 * Decode optional baseline field: null | trusted object.
 */
export function decodeOptionalCompletionBaseline(
  value: unknown,
  label: string,
  plan?: TrustedPlanSnapshot,
): TrustedDevelopmentCompletionBaselineV1 | null {
  if (value === null) {
    return null;
  }
  return decodeTrustedDevelopmentCompletionBaseline(value, label, plan);
}
