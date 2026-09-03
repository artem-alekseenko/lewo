import {
  CAMPAIGN_TASK_BATCH_SCHEMA_VERSION,
  MAX_CAMPAIGN_TASKS_PER_RUN,
  type CampaignTaskBatchStateV1,
  type DevelopmentRunTaskBatchStatus,
} from "../contracts/campaign-task-batch.js";

export class CampaignTaskBatchError extends Error {
  readonly kind = "campaign_task_batch_invalid" as const;

  constructor(message: string) {
    super(message);
    this.name = "CampaignTaskBatchError";
  }
}

function fail(message: string): never {
  throw new CampaignTaskBatchError(message);
}

function assertPositiveBoundedInteger(value: unknown, label: string): number {
  if (
    typeof value !== "number" ||
    !Number.isSafeInteger(value) ||
    value < 1 ||
    value > MAX_CAMPAIGN_TASKS_PER_RUN
  ) {
    fail(`${label} must be an integer in 1..${MAX_CAMPAIGN_TASKS_PER_RUN}`);
  }
  return value;
}

export function createCampaignTaskBatch(
  maxTasksPerRun: unknown,
): CampaignTaskBatchStateV1 {
  return {
    schemaVersion: CAMPAIGN_TASK_BATCH_SCHEMA_VERSION,
    maxTasksPerRun: assertPositiveBoundedInteger(maxTasksPerRun, "maxTasksPerRun"),
    completedInRun: 0,
  };
}

export function assertCampaignTaskBatchState(
  value: unknown,
  label = "taskBatch",
): asserts value is CampaignTaskBatchStateV1 {
  if (value === null || typeof value !== "object") {
    fail(`${label} must be an object`);
  }
  const record = value as Record<string, unknown>;
  const keys = Object.keys(record).sort();
  const expected = ["completedInRun", "maxTasksPerRun", "schemaVersion"];
  if (keys.length !== expected.length || keys.some((key, i) => key !== expected[i])) {
    fail(`${label} has unexpected keys`);
  }
  if (record.schemaVersion !== CAMPAIGN_TASK_BATCH_SCHEMA_VERSION) {
    fail(`${label}.schemaVersion is unsupported`);
  }
  const maxTasksPerRun = assertPositiveBoundedInteger(
    record.maxTasksPerRun,
    `${label}.maxTasksPerRun`,
  );
  if (
    typeof record.completedInRun !== "number" ||
    !Number.isSafeInteger(record.completedInRun) ||
    record.completedInRun < 0 ||
    record.completedInRun > maxTasksPerRun
  ) {
    fail(`${label}.completedInRun must be an integer in 0..maxTasksPerRun`);
  }
}

export function incrementCampaignTaskBatch(
  batch: CampaignTaskBatchStateV1,
): CampaignTaskBatchStateV1 {
  assertCampaignTaskBatchState(batch);
  if (batch.completedInRun >= batch.maxTasksPerRun) {
    fail("taskBatch cannot settle another task after its limit");
  }
  return { ...batch, completedInRun: batch.completedInRun + 1 };
}

export function resetCampaignTaskBatch(
  batch: CampaignTaskBatchStateV1,
): CampaignTaskBatchStateV1 {
  assertCampaignTaskBatchState(batch);
  return { ...batch, completedInRun: 0 };
}

export function isCampaignTaskBatchExhausted(
  batch: CampaignTaskBatchStateV1 | null,
): boolean {
  if (batch === null) return false;
  assertCampaignTaskBatchState(batch);
  return batch.completedInRun >= batch.maxTasksPerRun;
}

export function toCampaignTaskBatchStatus(
  batch: CampaignTaskBatchStateV1 | null,
): DevelopmentRunTaskBatchStatus | null {
  if (batch === null) return null;
  assertCampaignTaskBatchState(batch);
  return {
    maxTasksPerRun: batch.maxTasksPerRun,
    completedInRun: batch.completedInRun,
    remainingInRun: batch.maxTasksPerRun - batch.completedInRun,
  };
}

/** Validate the compact query projection; unlike durable state it has no schemaVersion. */
export function assertDevelopmentRunTaskBatchStatus(
  value: unknown,
  label = "taskBatch",
): asserts value is DevelopmentRunTaskBatchStatus {
  if (value === null || typeof value !== "object") {
    fail(`${label} must be an object`);
  }
  const record = value as Record<string, unknown>;
  const keys = Object.keys(record).sort();
  const expected = ["completedInRun", "maxTasksPerRun", "remainingInRun"];
  if (keys.length !== expected.length || keys.some((key, i) => key !== expected[i])) {
    fail(`${label} has unexpected keys`);
  }
  const maxTasksPerRun = assertPositiveBoundedInteger(
    record.maxTasksPerRun,
    `${label}.maxTasksPerRun`,
  );
  if (
    typeof record.completedInRun !== "number" ||
    !Number.isSafeInteger(record.completedInRun) ||
    record.completedInRun < 0 ||
    record.completedInRun > maxTasksPerRun
  ) {
    fail(`${label}.completedInRun must be an integer in 0..maxTasksPerRun`);
  }
  if (
    typeof record.remainingInRun !== "number" ||
    !Number.isSafeInteger(record.remainingInRun) ||
    record.remainingInRun !== maxTasksPerRun - record.completedInRun
  ) {
    fail(`${label}.remainingInRun must equal maxTasksPerRun - completedInRun`);
  }
}
