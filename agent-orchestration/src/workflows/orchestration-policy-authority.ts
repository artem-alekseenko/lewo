/**
 * Workflow-side current orchestration-policy fail-closed helper.
 * Call only after a history-backed `patched(...)` discriminator.
 */

import { ApplicationFailure } from "@temporalio/workflow";
import {
  SUPPORTED_ORCHESTRATION_POLICY_VERSION,
  isCurrentOrchestrationPolicyVersion,
} from "../contracts/enums.js";

/**
 * Native/new TA030 Workflow histories must freeze current policy 1.1.0.
 * Replay of histories without the current-policy patch must skip this gate.
 */
export function assertNativeCurrentOrchestrationPolicy(
  currentPolicyAuthorityEnabled: boolean,
  version: string,
): void {
  if (!currentPolicyAuthorityEnabled) {
    return;
  }
  if (isCurrentOrchestrationPolicyVersion(version)) {
    return;
  }
  throw ApplicationFailure.nonRetryable(
    `current orchestration policy required supported=${SUPPORTED_ORCHESTRATION_POLICY_VERSION} got=${version}`,
    "orchestration_invariant_failed",
  );
}
