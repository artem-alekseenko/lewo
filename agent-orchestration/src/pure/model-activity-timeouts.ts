/**
 * One model invocation is bounded by both the worker-owned process deadline
 * and Temporal's Activity deadline.  The latter must remain larger: process
 * termination, descendant reaping, provenance persistence, and Activity
 * completion all happen after the process timeout fires.
 *
 * Keeping this envelope in a pure module makes the Workflow schedule and both
 * Worker runtime configs share one authority.
 */
/** Maximum wall-clock allowance for one executor or reviewer model process. */
export const MODEL_PROCESS_MAX_TIMEOUT_MS = 60 * 60 * 1000;
export const MODEL_ACTIVITY_SETTLEMENT_RESERVE_MS = 5 * 60 * 1000;
export const MODEL_ACTIVITY_START_TO_CLOSE_TIMEOUT = "65m";
