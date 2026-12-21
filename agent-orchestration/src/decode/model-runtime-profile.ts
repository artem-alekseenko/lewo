import {
  CLAUDE_REASONING_EFFORTS,
  CODEX_REASONING_EFFORTS,
  CURSOR_REASONING_EFFORTS,
  MODEL_INVOCATION_PROVENANCE_SCHEMA_VERSION,
  MODEL_INVOCATION_PROVENANCE_SCHEMA_VERSION_V2,
  MODEL_RUNTIME_BACKENDS,
  MODEL_RUNTIME_PROFILE_SCHEMA_VERSION,
  MODEL_RUNTIME_ROLES,
  brandModelRuntimeProfileDigest,
  isModelRuntimeProfileDigest,
  type ModelInvocationOutcome,
  type ModelInvocationProvenance,
  type ModelObservationStatus,
  type ModelRuntimeBackend,
  type ModelRuntimeProfile,
  type ModelRuntimeProfileDigest,
  type ModelRuntimeRoleSelection,
} from "../contracts/model-runtime-profile.js";
import { assertValidTaskKey } from "../pure/keys.js";
import { assertExactKeys, assertObject, failDecode } from "./errors.js";
import { decodeModelInvocationResourceUsage } from "./resource-usage.js";

const PROFILE_KEYS = ["schemaVersion", "roles"] as const;
const ROLES_KEYS = ["executor", "reviewer"] as const;
const ROLE_SELECTION_KEYS = ["backend", "model", "reasoningEffort"] as const;

const FORBIDDEN_ROLE_KEYS = [
  "provider",
  "xai",
  "apiKey",
  "api_key",
  "XAI_API_KEY",
  "CURSOR_API_KEY",
  "CODEX_API_KEY",
  "OPENAI_API_KEY",
  "executable",
  "path",
  "url",
  "endpoint",
  "shell",
  "command",
  "args",
  "env",
  "credentials",
  "token",
] as const;

const MODEL_ID_PATTERN = /^[A-Za-z0-9][A-Za-z0-9._:-]{0,127}$/;

function assertSafeModelToken(value: unknown, label: string): string {
  if (typeof value !== "string") {
    failDecode(`${label}: must be a string`);
  }
  if (value.length === 0) {
    failDecode(`${label}: must not be empty`);
  }
  if (
    value.includes("\0") ||
    value.includes("\n") ||
    value.includes("\r") ||
    value.includes(" ") ||
    value.includes(";") ||
    value.includes("|") ||
    value.includes("&") ||
    value.includes("`") ||
    value.includes("$") ||
    value.includes("/") ||
    value.includes("\\") ||
    value.includes("@")
  ) {
    failDecode(`${label}: contains illegal characters`);
  }
  if (value.startsWith("http:") || value.startsWith("https:")) {
    failDecode(`${label}: URLs are forbidden`);
  }
  if (!MODEL_ID_PATTERN.test(value)) {
    failDecode(`${label}: is not a backend-safe identifier`);
  }
  return value;
}

function decodeBackend(value: unknown, label: string): ModelRuntimeBackend {
  if (value !== "codex" && value !== "cursor" && value !== "claude") {
    failDecode(`${label}: must be codex, cursor or claude`);
  }
  return value;
}

function decodeReasoningEffort(
  backend: ModelRuntimeBackend,
  value: unknown,
  label: string,
): string {
  const effort = assertSafeModelToken(value, label);
  if (backend === "cursor") {
    if (!(CURSOR_REASONING_EFFORTS as readonly string[]).includes(effort)) {
      failDecode(
        `${label}: cursor reasoningEffort must be ${CURSOR_REASONING_EFFORTS.join("|")}`,
      );
    }
    return effort;
  }
  if (backend === "claude") {
    if (!(CLAUDE_REASONING_EFFORTS as readonly string[]).includes(effort)) {
      failDecode(
        `${label}: claude reasoningEffort must be ${CLAUDE_REASONING_EFFORTS.join("|")}`,
      );
    }
    return effort;
  }
  if (!(CODEX_REASONING_EFFORTS as readonly string[]).includes(effort)) {
    failDecode(
      `${label}: codex reasoningEffort must be ${CODEX_REASONING_EFFORTS.join("|")}`,
    );
  }
  return effort;
}

function decodeRoleSelection(
  value: unknown,
  label: string,
): ModelRuntimeRoleSelection {
  assertObject(value, label);
  for (const banned of FORBIDDEN_ROLE_KEYS) {
    if (banned in value) {
      failDecode(`${label}: forbidden field ${banned}`);
    }
  }
  assertExactKeys(value, ROLE_SELECTION_KEYS, label);
  const backend = decodeBackend(value.backend, `${label}.backend`);
  const model = assertSafeModelToken(value.model, `${label}.model`);
  const reasoningEffort = decodeReasoningEffort(
    backend,
    value.reasoningEffort,
    `${label}.reasoningEffort`,
  );
  return { backend, model, reasoningEffort };
}

/**
 * Exact decoder for model-runtime-profile/1. Unknown keys fail closed.
 */
export function decodeModelRuntimeProfile(
  value: unknown,
  label = "ModelRuntimeProfile",
): ModelRuntimeProfile {
  assertObject(value, label);
  assertExactKeys(value, PROFILE_KEYS, label);
  if (value.schemaVersion !== MODEL_RUNTIME_PROFILE_SCHEMA_VERSION) {
    failDecode(
      `${label}.schemaVersion: must be ${MODEL_RUNTIME_PROFILE_SCHEMA_VERSION}`,
    );
  }
  assertObject(value.roles, `${label}.roles`);
  assertExactKeys(value.roles, ROLES_KEYS, `${label}.roles`);
  for (const role of MODEL_RUNTIME_ROLES) {
    if (!(role in value.roles)) {
      failDecode(`${label}.roles: missing ${role}`);
    }
  }
  return {
    schemaVersion: MODEL_RUNTIME_PROFILE_SCHEMA_VERSION,
    roles: {
      executor: decodeRoleSelection(
        value.roles.executor,
        `${label}.roles.executor`,
      ),
      reviewer: decodeRoleSelection(
        value.roles.reviewer,
        `${label}.roles.reviewer`,
      ),
    },
  };
}

export function decodeModelRuntimeProfileDigest(
  value: unknown,
  label = "modelRuntimeProfileDigest",
): ModelRuntimeProfileDigest {
  if (typeof value !== "string") {
    failDecode(`${label}: must be a string`);
  }
  if (!isModelRuntimeProfileDigest(value)) {
    failDecode(`${label}: not canonical model-runtime-profile digest`);
  }
  return brandModelRuntimeProfileDigest(value);
}

const PROVENANCE_KEYS = [
  "schemaVersion",
  "taskKey",
  "role",
  "backend",
  "requestedModel",
  "requestedReasoningEffort",
  "invocationModel",
  "observedModel",
  "observedReasoningEffort",
  "observedModelStatus",
  "observedReasoningEffortStatus",
  "logicalAttempt",
  "renderAttempt",
  "runtimeProfileDigest",
  "outcome",
  "backendInvocationId",
  "usage",
] as const;

const PROVENANCE_V2_KEYS = [...PROVENANCE_KEYS, "resourceUsage"] as const;

const USAGE_KEYS = ["inputTokens", "outputTokens"] as const;

const OUTCOMES: readonly ModelInvocationOutcome[] = [
  "spawned",
  "completed",
  "failed",
  "timeout",
  "cancelled",
];

const OBSERVATION_STATUSES: readonly ModelObservationStatus[] = [
  "proven",
  "unproven",
];

function decodeNullableToken(
  value: unknown,
  label: string,
): string | null {
  if (value === null) {
    return null;
  }
  return assertSafeModelToken(value, label);
}

function decodeNullableCount(value: unknown, label: string): number | null {
  if (value === null) {
    return null;
  }
  if (
    typeof value !== "number" ||
    !Number.isInteger(value) ||
    !Number.isSafeInteger(value) ||
    value < 0
  ) {
    failDecode(`${label}: must be a non-negative safe integer or null`);
  }
  return value;
}

function decodeAttempt(value: unknown, label: string): number {
  if (
    typeof value !== "number" ||
    !Number.isInteger(value) ||
    !Number.isSafeInteger(value) ||
    value < 0
  ) {
    failDecode(`${label}: must be a non-negative safe integer`);
  }
  return value;
}

/**
 * Exact decoder for model-invocation-provenance/1 and /2.
 * Rejects prompt/credential-shaped keys. Does not invent usage for v1.
 */
export function decodeModelInvocationProvenance(
  value: unknown,
  label = "ModelInvocationProvenance",
): ModelInvocationProvenance {
  assertObject(value, label);
  for (const banned of [
    "prompt",
    "instruction",
    "hiddenReasoning",
    "chainOfThought",
    "rawResponse",
    "apiKey",
    "token",
    "XAI_API_KEY",
    "CURSOR_API_KEY",
    ...FORBIDDEN_ROLE_KEYS,
  ] as const) {
    if (banned in value) {
      failDecode(`${label}: forbidden field ${banned}`);
    }
  }
  const isV2 =
    value.schemaVersion === MODEL_INVOCATION_PROVENANCE_SCHEMA_VERSION_V2;
  if (
    value.schemaVersion !== MODEL_INVOCATION_PROVENANCE_SCHEMA_VERSION &&
    !isV2
  ) {
    failDecode(
      `${label}.schemaVersion: must be ${MODEL_INVOCATION_PROVENANCE_SCHEMA_VERSION} or ${MODEL_INVOCATION_PROVENANCE_SCHEMA_VERSION_V2}`,
    );
  }
  assertExactKeys(value, isV2 ? PROVENANCE_V2_KEYS : PROVENANCE_KEYS, label);
  if (typeof value.taskKey !== "string") {
    failDecode(`${label}.taskKey: must be string`);
  }
  assertValidTaskKey(value.taskKey);
  if (value.role !== "executor" && value.role !== "reviewer") {
    failDecode(`${label}.role: must be executor or reviewer`);
  }
  if (
    !(MODEL_RUNTIME_BACKENDS as readonly string[]).includes(
      value.backend as string,
    )
  ) {
    failDecode(`${label}.backend: must be codex, cursor or claude`);
  }
  if (!(OUTCOMES as readonly string[]).includes(value.outcome as string)) {
    failDecode(`${label}.outcome: unsupported`);
  }
  if (
    !(OBSERVATION_STATUSES as readonly string[]).includes(
      value.observedModelStatus as string,
    )
  ) {
    failDecode(`${label}.observedModelStatus: must be proven or unproven`);
  }
  if (
    !(OBSERVATION_STATUSES as readonly string[]).includes(
      value.observedReasoningEffortStatus as string,
    )
  ) {
    failDecode(
      `${label}.observedReasoningEffortStatus: must be proven or unproven`,
    );
  }
  if (
    value.observedModelStatus === "unproven" &&
    value.observedModel !== null
  ) {
    failDecode(`${label}: unproven observedModel must be null`);
  }
  if (
    value.observedReasoningEffortStatus === "unproven" &&
    value.observedReasoningEffort !== null
  ) {
    failDecode(`${label}: unproven observedReasoningEffort must be null`);
  }
  if (
    value.observedModelStatus === "proven" &&
    value.observedModel === null
  ) {
    failDecode(`${label}: proven observedModel must be a token`);
  }
  if (
    value.observedReasoningEffortStatus === "proven" &&
    value.observedReasoningEffort === null
  ) {
    failDecode(`${label}: proven observedReasoningEffort must be a token`);
  }
  assertObject(value.usage, `${label}.usage`);
  assertExactKeys(value.usage, USAGE_KEYS, `${label}.usage`);
  const backendInvocationId =
    value.backendInvocationId === null
      ? null
      : assertSafeModelToken(
          value.backendInvocationId,
          `${label}.backendInvocationId`,
        );
  return {
    schemaVersion: isV2
      ? MODEL_INVOCATION_PROVENANCE_SCHEMA_VERSION_V2
      : MODEL_INVOCATION_PROVENANCE_SCHEMA_VERSION,
    taskKey: value.taskKey,
    role: value.role,
    backend: value.backend as ModelRuntimeBackend,
    requestedModel: assertSafeModelToken(
      value.requestedModel,
      `${label}.requestedModel`,
    ),
    requestedReasoningEffort: assertSafeModelToken(
      value.requestedReasoningEffort,
      `${label}.requestedReasoningEffort`,
    ),
    invocationModel: assertSafeModelToken(
      value.invocationModel,
      `${label}.invocationModel`,
    ),
    observedModel: decodeNullableToken(
      value.observedModel,
      `${label}.observedModel`,
    ),
    observedReasoningEffort: decodeNullableToken(
      value.observedReasoningEffort,
      `${label}.observedReasoningEffort`,
    ),
    observedModelStatus: value.observedModelStatus as ModelObservationStatus,
    observedReasoningEffortStatus:
      value.observedReasoningEffortStatus as ModelObservationStatus,
    logicalAttempt: decodeAttempt(
      value.logicalAttempt,
      `${label}.logicalAttempt`,
    ),
    renderAttempt: decodeAttempt(value.renderAttempt, `${label}.renderAttempt`),
    runtimeProfileDigest: decodeModelRuntimeProfileDigest(
      value.runtimeProfileDigest,
      `${label}.runtimeProfileDigest`,
    ),
    outcome: value.outcome as ModelInvocationOutcome,
    backendInvocationId,
    usage: {
      inputTokens: decodeNullableCount(
        value.usage.inputTokens,
        `${label}.usage.inputTokens`,
      ),
      outputTokens: decodeNullableCount(
        value.usage.outputTokens,
        `${label}.usage.outputTokens`,
      ),
    },
    ...(isV2
      ? {
          resourceUsage: decodeModelInvocationResourceUsage(
            value.resourceUsage,
            `${label}.resourceUsage`,
          ),
        }
      : {}),
  } as ModelInvocationProvenance;
}
