/**
 * Workflow-side current orchestration-policy fail-closed helper.
 */

import { ApplicationFailure } from "@temporalio/workflow";
import {
  SUPPORTED_ORCHESTRATION_POLICY_VERSION,
  isCurrentOrchestrationPolicyVersion,
} from "../contracts/enums.js";

/** Workflow inputs must carry the current orchestration policy version. */
export function assertCurrentOrchestrationPolicy(version: string): void {
  if (isCurrentOrchestrationPolicyVersion(version)) {
    return;
  }
  throw ApplicationFailure.nonRetryable(
    `current orchestration policy required supported=${SUPPORTED_ORCHESTRATION_POLICY_VERSION} got=${version}`,
    "orchestration_invariant_failed",
  );
}
