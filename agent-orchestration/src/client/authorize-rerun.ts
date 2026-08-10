import { randomUUID } from "node:crypto";
import {
  WorkflowExecutionAlreadyStartedError,
  WorkflowNotFoundError,
} from "@temporalio/client";
import type { Client } from "@temporalio/client";
import type { RunTaskInput } from "../contracts/identifiers.js";
import { decodeAuthorizeRerunRequest } from "../decode/authorize-rerun.js";
import { decodeRunTaskInput } from "../decode/input.js";
import { deriveExecutionScopeKey } from "../pure/execution-scope.js";
import { assertValidUuidV4 } from "../pure/keys.js";
import { buildWorkflowId } from "../pure/workflow-id.js";
import type { TemporalRuntimeConfig } from "../runtime/config.js";
import { TASK_QUEUES } from "../runtime/task-queues.js";
import { failBoundary } from "../storage/errors.js";
import {
  classifyPriorExecutionStatus,
  rejectAuthorizeRerunExecutionOpen,
} from "./prior-execution-status.js";
import {
  resolveTrustedBaseRevision,
  type AuthorizedRerunBaseAuthority,
} from "./rerun-base-authority.js";
import { RUN_TASK_WORKFLOW_NAME } from "./start.js";

export {
  AUTHORIZED_RERUN_OPEN_STATUSES,
  AUTHORIZED_RERUN_TERMINAL_STATUSES,
  classifyPriorExecutionStatus,
} from "./prior-execution-status.js";
export type {
  AuthorizedRerunOpenStatus,
  AuthorizedRerunTerminalStatus,
  PriorExecutionStatusClassification,
} from "./prior-execution-status.js";
export {
  AuthorizeRerunRejectionError,
  isAuthorizeRerunRejectionError,
} from "../contracts/authorize-rerun-rejection.js";
export type { AuthorizeRerunRejectionCode } from "../contracts/authorize-rerun-rejection.js";

/**
 * Authorized rerun ID policies (SDK 1.21.1 spelling).
 *
 * - ALLOW_DUPLICATE: closed logical Workflow ID may be intentionally reused
 * - FAIL conflict: open execution must not be replaced/terminated
 *
 * Ordinary start remains REJECT_DUPLICATE — this constant is only for
 * authorizeRerun.
 */
export const AUTHORIZED_RERUN_WORKFLOW_START_ID_POLICIES = {
  workflowIdConflictPolicy: "FAIL",
  workflowIdReusePolicy: "ALLOW_DUPLICATE",
} as const;

export type AuthorizeRerunRawRequest = {
  repositoryKey: string;
  taskKey: string;
  orchestrationPolicyVersion: string;
  policyVersion: string;
};

/**
 * Auditable authorizeRerun linkage emitted as structured CLI/Client JSON.
 * Temporal Run IDs appear only as observational metadata — they are not domain
 * authorization authority. No separate durable audit database is introduced.
 */
export interface AuthorizeRerunAuditRecord {
  action: "authorizeRerun";
  workflowId: string;
  repositoryKey: string;
  taskKey: string;
  /** Observational: previous closed Temporal Run ID (not domain authority). */
  previousRunId: string;
  previousStatus: string;
  /** Observational: new Temporal firstExecutionRunId (not domain authority). */
  newRunId: string;
  requestCorrelationId: string;
  executionScopeKey: string;
  baseRevision: string;
  /** Configured trusted target ref that produced baseRevision (not caller input). */
  configuredTargetRef: string;
  namespace: string;
}

export interface AuthorizeRerunResponse {
  workflowId: string;
  runId: string;
  namespace: string;
  executionScopeKey: string;
  taskQueue: string;
  requestCorrelationId: string;
  baseRevision: string;
  audit: AuthorizeRerunAuditRecord;
}

export interface AuthorizeRerunDeps {
  /** Injected for tests; default = crypto.randomUUID. */
  generateRequestCorrelationId?: () => string;
  /** Injected for tests; production loads via loadAuthorizedRerunBaseAuthority. */
  baseAuthority: AuthorizedRerunBaseAuthority;
}

/**
 * Trusted Client path: authorizeRerun.
 *
 * Not ordinary workflow:start. Requires a closed prior execution for the logical
 * workflowId; generates a fresh UUIDv4 requestCorrelationId; resolves
 * baseRevision from the configured commit target-ref tip; starts a new Temporal
 * execution under ALLOW_DUPLICATE + FAIL.
 */
export async function authorizeRerun(
  client: Client,
  config: TemporalRuntimeConfig,
  rawRequest: AuthorizeRerunRawRequest,
  deps: AuthorizeRerunDeps,
): Promise<AuthorizeRerunResponse> {
  const request = decodeAuthorizeRerunRequest(rawRequest);
  const workflowId = buildWorkflowId(request.repositoryKey, request.taskKey);

  const prior = await describePriorClosedExecution(client, workflowId);

  const requestCorrelationId = (
    deps.generateRequestCorrelationId ?? randomUUID
  )();
  assertValidUuidV4(requestCorrelationId);

  const baseRevision = resolveTrustedBaseRevision({
    authority: deps.baseAuthority,
    repositoryKey: request.repositoryKey,
  });

  const input: RunTaskInput = decodeRunTaskInput({
    repositoryKey: request.repositoryKey,
    taskKey: request.taskKey,
    baseRevision,
    requestCorrelationId,
    orchestrationPolicyVersion: request.orchestrationPolicyVersion,
    policyVersion: request.policyVersion,
  });

  const executionScopeKey = deriveExecutionScopeKey({
    namespace: config.namespace,
    workflowId,
    requestCorrelationId: input.requestCorrelationId,
  });

  try {
    const handle = await client.workflow.start(RUN_TASK_WORKFLOW_NAME, {
      taskQueue: TASK_QUEUES.orchestration,
      workflowId,
      args: [input],
      ...AUTHORIZED_RERUN_WORKFLOW_START_ID_POLICIES,
    });

    const audit: AuthorizeRerunAuditRecord = {
      action: "authorizeRerun",
      workflowId: handle.workflowId,
      repositoryKey: request.repositoryKey,
      taskKey: request.taskKey,
      previousRunId: prior.runId,
      previousStatus: prior.status,
      newRunId: handle.firstExecutionRunId,
      requestCorrelationId: input.requestCorrelationId,
      executionScopeKey,
      baseRevision: input.baseRevision,
      configuredTargetRef: deps.baseAuthority.targetRef,
      namespace: config.namespace,
    };

    return {
      workflowId: handle.workflowId,
      runId: handle.firstExecutionRunId,
      namespace: config.namespace,
      executionScopeKey,
      taskQueue: TASK_QUEUES.orchestration,
      requestCorrelationId: input.requestCorrelationId,
      baseRevision: input.baseRevision,
      audit,
    };
  } catch (error) {
    if (error instanceof WorkflowExecutionAlreadyStartedError) {
      // Race: describe saw closed, another open execution won the start.
      // Same typed operator rejection as describe-open — no terminate/replace/Signal.
      rejectAuthorizeRerunExecutionOpen(
        workflowId,
        "running-Workflow conflict (open execution must not be replaced)",
      );
    }
    throw error;
  }
}

async function describePriorClosedExecution(
  client: Client,
  workflowId: string,
): Promise<{ runId: string; status: string }> {
  const handle = client.workflow.getHandle(workflowId);
  let description: Awaited<ReturnType<typeof handle.describe>>;
  try {
    description = await handle.describe();
  } catch (error) {
    if (error instanceof WorkflowNotFoundError) {
      failBoundary(
        "orchestration_invariant_failed",
        "authorizeRerun requires a prior closed execution; none found for workflowId",
      );
    }
    throw error;
  }

  const classification = classifyPriorExecutionStatus(
    description.status.name,
  );
  if (classification.kind === "open") {
    rejectAuthorizeRerunExecutionOpen(
      workflowId,
      `prior execution is open (status=${classification.status}); ` +
        `will not terminate, replace, or Signal`,
    );
  }
  if (classification.kind === "unclassifiable") {
    failBoundary(
      "orchestration_invariant_failed",
      "authorizeRerun cannot classify prior execution status",
    );
  }

  return { runId: description.runId, status: classification.status };
}
