/**
 * Speckit task id → orchestration taskKey mapping (TA015).
 *
 * Speckit ids use `.agent` report grammar `T[0-9]{3,}` (e.g. T097).
 * Orchestration `taskKey` requires lowercase KEY_PATTERN.
 *
 * Canonical mapping: lowercase the Speckit id → `t097`.
 * Never invent alternate spellings; fail closed on non-Speckit ids.
 */

import {
  AGENT_REPORT_TASK_ID_PATTERN,
  assertValidTaskKey,
} from "../pure/keys.js";
import { DecodeError } from "../decode/errors.js";
import { failPlan } from "./errors.js";

const SPECKIT_TASK_ID_PATTERN = /^T[0-9]{3,}$/;

export function assertValidSpeckitTaskId(value: string): void {
  if (!SPECKIT_TASK_ID_PATTERN.test(value)) {
    failPlan("malformed_task_key", "Speckit task id must match T[0-9]{3,}");
  }
  // Keep alignment with AgentReportTaskId grammar (POLICY-* not accepted here).
  if (!AGENT_REPORT_TASK_ID_PATTERN.test(value)) {
    failPlan("malformed_task_key", "Speckit task id failed AgentReportTaskId grammar");
  }
}

/**
 * Map Speckit `T123` → orchestration taskKey `t123`.
 */
export function mapSpeckitTaskIdToTaskKey(sourceTaskId: string): string {
  assertValidSpeckitTaskId(sourceTaskId);
  const taskKey = sourceTaskId.toLowerCase();
  try {
    assertValidTaskKey(taskKey);
  } catch (error) {
    if (error instanceof DecodeError) {
      failPlan("malformed_task_key", "mapped Speckit taskKey failed KEY_PATTERN");
    }
    throw error;
  }
  return taskKey;
}
