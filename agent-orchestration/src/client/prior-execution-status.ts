import type { WorkflowExecutionStatusName } from "@temporalio/client";
import {
  AuthorizeRerunRejectionError,
} from "../contracts/authorize-rerun-rejection.js";

/**
 * Known-terminal Workflow Execution statuses (SDK 1.21.1
 * {@link WorkflowExecutionStatusName}) that may authorize rerun.
 *
 * Positive allowlist — not "anything that is not open".
 */
export const AUTHORIZED_RERUN_TERMINAL_STATUSES = [
  "COMPLETED",
  "FAILED",
  "CANCELLED",
  "TERMINATED",
  "CONTINUED_AS_NEW",
  "TIMED_OUT",
] as const satisfies readonly WorkflowExecutionStatusName[];

export type AuthorizedRerunTerminalStatus =
  (typeof AUTHORIZED_RERUN_TERMINAL_STATUSES)[number];

/**
 * Known-open Workflow Execution statuses that must reject authorizeRerun
 * without terminate/replace/Signal.
 */
export const AUTHORIZED_RERUN_OPEN_STATUSES = [
  "RUNNING",
  "PAUSED",
] as const satisfies readonly WorkflowExecutionStatusName[];

export type AuthorizedRerunOpenStatus =
  (typeof AUTHORIZED_RERUN_OPEN_STATUSES)[number];

const TERMINAL_SET = new Set<string>(AUTHORIZED_RERUN_TERMINAL_STATUSES);
const OPEN_SET = new Set<string>(AUTHORIZED_RERUN_OPEN_STATUSES);

export type PriorExecutionStatusClassification =
  | { kind: "terminal"; status: AuthorizedRerunTerminalStatus }
  | { kind: "open"; status: AuthorizedRerunOpenStatus }
  | { kind: "unclassifiable"; status: string };

/**
 * Classify a Temporal describe status name for authorizeRerun.
 *
 * known-terminal → closed (eligible)
 * known-open → expected execution_open rejection
 * anything else (UNKNOWN, UNSPECIFIED, future) → unclassifiable
 */
export function classifyPriorExecutionStatus(
  status: string | undefined,
): PriorExecutionStatusClassification {
  if (status === undefined || status.length === 0) {
    return { kind: "unclassifiable", status: String(status) };
  }
  if (TERMINAL_SET.has(status)) {
    return {
      kind: "terminal",
      status: status as AuthorizedRerunTerminalStatus,
    };
  }
  if (OPEN_SET.has(status)) {
    return {
      kind: "open",
      status: status as AuthorizedRerunOpenStatus,
    };
  }
  return { kind: "unclassifiable", status };
}

/** Shared typed open-execution rejection for describe-open and start-race. */
export function rejectAuthorizeRerunExecutionOpen(
  workflowId: string,
  detail: string,
): never {
  throw new AuthorizeRerunRejectionError(
    "execution_open",
    `authorizeRerun rejected for workflowId=${workflowId}: ${detail}`,
  );
}
