import type { TaskContinuationScope } from "../contracts/identifiers.js";
import { decodeArtifactBinding, decodeExecutionScopeKey } from "./artifacts.js";
import { decodeTaskDefinitionDigest } from "./digests.js";
import { assertObject, failDecode } from "./errors.js";
import { decodeSnapshotObjectRef } from "./review.js";
import { decodeTreeRevision } from "./stages.js";
import { assertValidTaskKey } from "../pure/keys.js";

export function decodeTaskContinuationScope(
  value: unknown,
  label = "TaskContinuationScope",
): TaskContinuationScope {
  assertObject(value, label);
  const keys = new Set([
    "schemaVersion", "sourceExecutionScopeKey", "sourceBaseRevision", "taskKey",
    "sourceTreeRevision", "sourceDefinitionDigest", "agentPolicyVersion",
    "snapshot", "draftSnapshot", "executionDraft", "workspaceChange",
    "validatedSnapshot", "validationResult",
  ]);
  for (const key of Object.keys(value)) {
    if (!keys.has(key)) failDecode(`${label}: unknown field ${key}`);
  }
  if (value.schemaVersion !== "task-continuation-scope/1") {
    failDecode(`${label}.schemaVersion: unsupported`);
  }
  if (typeof value.taskKey !== "string" || typeof value.agentPolicyVersion !== "string" || value.agentPolicyVersion.length === 0) {
    failDecode(`${label}: task or policy identity invalid`);
  }
  assertValidTaskKey(value.taskKey);
  if ((value.executionDraft === undefined) !== (value.workspaceChange === undefined)) {
    failDecode(`${label}: executor bindings must occur together`);
  }
  if ((value.executionDraft === undefined) !== (value.draftSnapshot === undefined)) {
    failDecode(`${label}: draft snapshot must accompany executor bindings`);
  }
  if ((value.validatedSnapshot === undefined) !== (value.validationResult === undefined) ||
      (value.validationResult !== undefined && value.executionDraft === undefined)) {
    failDecode(`${label}: validation evidence must accompany executor bindings`);
  }
  const snapshot = decodeSnapshotObjectRef(value.snapshot, `${label}.snapshot`);
  const sourceTreeRevision = decodeTreeRevision(value.sourceTreeRevision, `${label}.sourceTreeRevision`);
  if (sourceTreeRevision !== snapshot.treeRevision) {
    failDecode(`${label}: snapshot tree revision mismatch`);
  }
  const validatedSnapshot = value.validatedSnapshot === undefined ? undefined
    : decodeSnapshotObjectRef(value.validatedSnapshot, `${label}.validatedSnapshot`);
  if (validatedSnapshot !== undefined && validatedSnapshot.treeRevision !== sourceTreeRevision) {
    failDecode(`${label}: validated snapshot must match terminal tree`);
  }
  return {
    schemaVersion: "task-continuation-scope/1",
    sourceExecutionScopeKey: decodeExecutionScopeKey(value.sourceExecutionScopeKey, `${label}.sourceExecutionScopeKey`),
    sourceBaseRevision: decodeTreeRevision(value.sourceBaseRevision, `${label}.sourceBaseRevision`),
    taskKey: value.taskKey,
    sourceTreeRevision,
    sourceDefinitionDigest: decodeTaskDefinitionDigest(value.sourceDefinitionDigest, `${label}.sourceDefinitionDigest`),
    agentPolicyVersion: value.agentPolicyVersion,
    snapshot,
    ...(value.executionDraft === undefined ? {} : {
      draftSnapshot: decodeSnapshotObjectRef(value.draftSnapshot, `${label}.draftSnapshot`),
      executionDraft: decodeArtifactBinding(value.executionDraft, `${label}.executionDraft`),
      workspaceChange: decodeArtifactBinding(value.workspaceChange, `${label}.workspaceChange`),
    }),
    ...(validatedSnapshot === undefined ? {} : {
      validatedSnapshot,
      validationResult: decodeArtifactBinding(value.validationResult, `${label}.validationResult`),
    }),
  };
}
