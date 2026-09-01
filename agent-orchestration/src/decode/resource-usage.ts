import {
  CAMPAIGN_RESOURCE_USAGE_SCHEMA_VERSION,
  MODEL_INVOCATION_RESOURCE_USAGE_SCHEMA_VERSION,
  PHYSICAL_PROVIDER_INVOCATION_ATTEMPT,
  RUN_TASK_RESOURCE_USAGE_SCHEMA_VERSION,
  type CampaignResourceUsageV1,
  type ModelInvocationResourceUsageV1,
  type RunTaskResourceUsageV1,
  type TokenUsageV1,
  type TrustedTokenUsageV1,
} from "../contracts/resource-usage.js";
import { assertExactKeys, assertObject, failDecode } from "./errors.js";

const FORBIDDEN_USAGE_KEYS = [
  "prompt",
  "instruction",
  "hiddenReasoning",
  "chainOfThought",
  "rawResponse",
  "stdout",
  "stderr",
  "apiKey",
  "token",
  "credentials",
  "session",
] as const;

export function decodeSafeNonNegativeInteger(
  value: unknown,
  label: string,
): number {
  if (typeof value !== "number" || Array.isArray(value)) {
    failDecode(`${label}: must be a number`);
  }
  if (!Number.isInteger(value) || !Number.isSafeInteger(value) || value < 0) {
    failDecode(`${label}: must be a non-negative safe integer`);
  }
  return value;
}

function rejectForbiddenKeys(
  value: Record<string, unknown>,
  label: string,
): void {
  for (const key of FORBIDDEN_USAGE_KEYS) {
    if (key in value) {
      failDecode(`${label}: forbidden field ${key}`);
    }
  }
}

function decodeTrustedTokenUsage(
  value: Record<string, unknown>,
  label: string,
): TrustedTokenUsageV1 {
  const allowed = [
    "status",
    "totalTokens",
    "inputTokens",
    "outputTokens",
    "cachedInputTokens",
    "reasoningTokens",
  ];
  for (const key of Object.keys(value)) {
    if (!allowed.includes(key)) {
      failDecode(`${label}: unknown field ${key}`);
    }
  }
  if (!("status" in value) || !("totalTokens" in value)) {
    failDecode(`${label}: trusted token usage requires status and totalTokens`);
  }
  const totalTokens = decodeSafeNonNegativeInteger(
    value.totalTokens,
    `${label}.totalTokens`,
  );
  const optional = (field: string): number | undefined => {
    if (!(field in value) || value[field] === undefined) {
      return undefined;
    }
    return decodeSafeNonNegativeInteger(value[field], `${label}.${field}`);
  };
  const inputTokens = optional("inputTokens");
  const outputTokens = optional("outputTokens");
  const cachedInputTokens = optional("cachedInputTokens");
  const reasoningTokens = optional("reasoningTokens");
  return {
    status: "trusted",
    totalTokens,
    ...(inputTokens !== undefined ? { inputTokens } : {}),
    ...(outputTokens !== undefined ? { outputTokens } : {}),
    ...(cachedInputTokens !== undefined ? { cachedInputTokens } : {}),
    ...(reasoningTokens !== undefined ? { reasoningTokens } : {}),
  };
}

export function decodeTokenUsageV1(
  value: unknown,
  label = "tokenUsage",
): TokenUsageV1 {
  assertObject(value, label);
  rejectForbiddenKeys(value, label);
  if (value.status === "unavailable") {
    assertExactKeys(value, ["status"], label);
    return { status: "unavailable" };
  }
  if (value.status === "trusted") {
    return decodeTrustedTokenUsage(value, label);
  }
  failDecode(`${label}.status: must be trusted or unavailable`);
}

export function decodeModelInvocationResourceUsage(
  value: unknown,
  label = "ModelInvocationResourceUsageV1",
): ModelInvocationResourceUsageV1 {
  assertObject(value, label);
  rejectForbiddenKeys(value, label);
  assertExactKeys(
    value,
    ["schemaVersion", "providerInvocationAttempts", "tokenUsage"],
    label,
  );
  if (value.schemaVersion !== MODEL_INVOCATION_RESOURCE_USAGE_SCHEMA_VERSION) {
    failDecode(
      `${label}.schemaVersion: must be ${MODEL_INVOCATION_RESOURCE_USAGE_SCHEMA_VERSION}`,
    );
  }
  if (value.providerInvocationAttempts !== PHYSICAL_PROVIDER_INVOCATION_ATTEMPT) {
    failDecode(
      `${label}.providerInvocationAttempts: must be ${PHYSICAL_PROVIDER_INVOCATION_ATTEMPT}`,
    );
  }
  return {
    schemaVersion: MODEL_INVOCATION_RESOURCE_USAGE_SCHEMA_VERSION,
    providerInvocationAttempts: PHYSICAL_PROVIDER_INVOCATION_ATTEMPT,
    tokenUsage: decodeTokenUsageV1(value.tokenUsage, `${label}.tokenUsage`),
  };
}

function decodeAggregatedUsage(input: {
  readonly value: Record<string, unknown>;
  readonly label: string;
  readonly schemaVersion: string;
  readonly expectedSchema: string;
}): {
  readonly providerInvocationAttempts: number;
  readonly tokenAccounting: "trusted" | "unavailable";
  readonly totalTokens: number | null;
} {
  rejectForbiddenKeys(input.value, input.label);
  assertExactKeys(
    input.value,
    ["schemaVersion", "providerInvocationAttempts", "tokenAccounting", "totalTokens"],
    input.label,
  );
  if (input.schemaVersion !== input.expectedSchema) {
    failDecode(
      `${input.label}.schemaVersion: must be ${input.expectedSchema}`,
    );
  }
  const providerInvocationAttempts = decodeSafeNonNegativeInteger(
    input.value.providerInvocationAttempts,
    `${input.label}.providerInvocationAttempts`,
  );
  if (
    input.value.tokenAccounting !== "trusted" &&
    input.value.tokenAccounting !== "unavailable"
  ) {
    failDecode(
      `${input.label}.tokenAccounting: must be trusted or unavailable`,
    );
  }
  if (input.value.tokenAccounting === "trusted") {
    if (input.value.totalTokens === null) {
      failDecode(
        `${input.label}: trusted tokenAccounting requires non-null totalTokens`,
      );
    }
    const totalTokens = decodeSafeNonNegativeInteger(
      input.value.totalTokens,
      `${input.label}.totalTokens`,
    );
    return {
      providerInvocationAttempts,
      tokenAccounting: "trusted",
      totalTokens,
    };
  }
  if (input.value.totalTokens !== null) {
    failDecode(
      `${input.label}: unavailable tokenAccounting requires totalTokens=null`,
    );
  }
  return {
    providerInvocationAttempts,
    tokenAccounting: "unavailable",
    totalTokens: null,
  };
}

export function decodeRunTaskResourceUsage(
  value: unknown,
  label = "RunTaskResourceUsageV1",
): RunTaskResourceUsageV1 {
  assertObject(value, label);
  const decoded = decodeAggregatedUsage({
    value,
    label,
    schemaVersion: String(value.schemaVersion),
    expectedSchema: RUN_TASK_RESOURCE_USAGE_SCHEMA_VERSION,
  });
  return {
    schemaVersion: RUN_TASK_RESOURCE_USAGE_SCHEMA_VERSION,
    ...decoded,
  };
}

export function decodeCampaignResourceUsage(
  value: unknown,
  label = "CampaignResourceUsageV1",
): CampaignResourceUsageV1 {
  assertObject(value, label);
  const decoded = decodeAggregatedUsage({
    value,
    label,
    schemaVersion: String(value.schemaVersion),
    expectedSchema: CAMPAIGN_RESOURCE_USAGE_SCHEMA_VERSION,
  });
  return {
    schemaVersion: CAMPAIGN_RESOURCE_USAGE_SCHEMA_VERSION,
    ...decoded,
  };
}

export function decodeOptionalRunTaskResourceUsage(
  value: Record<string, unknown>,
  label: string,
): RunTaskResourceUsageV1 | undefined {
  if (!("resourceUsage" in value) || value.resourceUsage === undefined) {
    return undefined;
  }
  return decodeRunTaskResourceUsage(value.resourceUsage, `${label}.resourceUsage`);
}
