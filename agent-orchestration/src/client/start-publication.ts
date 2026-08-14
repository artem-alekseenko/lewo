import {
  WorkflowExecutionAlreadyStartedError,
  WorkflowNotFoundError,
} from "@temporalio/client";
import type { Client } from "@temporalio/client";
import type {
  PublicationMode,
  RemotePublicationInput,
  RemotePublicationResult,
} from "../contracts/publication.js";
import { decodeRemotePublicationInput } from "../decode/publication.js";
import { decodeDevelopmentRunResult } from "../decode/development-run.js";
import { buildDevelopmentRunWorkflowId } from "../pure/development-run-workflow-id.js";
import { buildRemotePublicationWorkflowId } from "../pure/publication-workflow-id.js";
import type { TemporalRuntimeConfig } from "../runtime/config.js";
import { TASK_QUEUES } from "../runtime/task-queues.js";
import { DEVELOPMENT_RUN_WORKFLOW_NAME } from "./start-development-run.js";
import { classifyPriorExecutionStatus } from "./prior-execution-status.js";
import { ORDINARY_WORKFLOW_START_ID_POLICIES } from "./start.js";

export const REMOTE_PUBLICATION_WORKFLOW_NAME = "RemotePublicationWorkflow";

export interface StartRemotePublicationRequest {
  sourceDevelopmentRunWorkflowId: string;
}

export interface StartRemotePublicationResponse {
  workflowId: string;
  runId: string;
  namespace: string;
  taskQueue: string;
  sourceDevelopmentRunWorkflowId: string;
  publicationMode: PublicationMode;
  publicationRevision: string;
}

/**
 * Resolve trusted publication mode from Client runtime configuration env.
 * Callers must not supply a mode override on the public Client API.
 */
export function resolveTrustedPublicationMode(
  env: NodeJS.ProcessEnv = process.env,
): PublicationMode {
  const raw = env.LEWO_PUBLICATION_MODE?.trim();
  if (raw !== "push" && raw !== "github_pr") {
    throw new Error(
      "publication_source_not_completed: LEWO_PUBLICATION_MODE must be push|github_pr in trusted Client environment",
    );
  }
  return raw;
}

function rejectSourceNotCompleted(detail: string): never {
  throw new Error(`publication_source_not_completed: ${detail}`);
}

/**
 * Prove the observed Temporal execution is a trusted DevelopmentRunWorkflow on
 * the canonical orchestration task queue.
 *
 * Uses authoritative `describe()` metadata only — never Workflow ID spelling
 * or decoded result shape. Temporal Run ID remains observational binding only.
 */
export function assertTrustedDevelopmentRunExecutionProvenance(description: {
  type?: unknown;
  taskQueue?: unknown;
}): void {
  const workflowType =
    typeof description.type === "string" ? description.type.trim() : "";
  if (workflowType.length === 0) {
    rejectSourceNotCompleted(
      "source Workflow Type missing or unclassifiable",
    );
  }
  if (workflowType !== DEVELOPMENT_RUN_WORKFLOW_NAME) {
    rejectSourceNotCompleted(
      `source Workflow Type is not ${DEVELOPMENT_RUN_WORKFLOW_NAME}`,
    );
  }

  const taskQueue =
    typeof description.taskQueue === "string"
      ? description.taskQueue.trim()
      : "";
  if (taskQueue.length === 0) {
    rejectSourceNotCompleted(
      "source task queue missing or unclassifiable",
    );
  }
  if (taskQueue !== TASK_QUEUES.orchestration) {
    rejectSourceNotCompleted(
      "source DevelopmentRun is not on the trusted orchestration task queue",
    );
  }
}

/**
 * Trusted Client boundary for RemotePublicationWorkflow.
 *
 * Loads the exact closed DevelopmentRunWorkflow result from Temporal only after
 * proving trusted execution provenance (Workflow Type + orchestration queue),
 * exact closed Run binding, completed outcome, and canonical Workflow ID.
 * Operator must not supply revision / remote / PR / credential / publicationMode
 * overrides.
 *
 * publicationMode comes only from trusted Client runtime configuration
 * (`LEWO_PUBLICATION_MODE`); there is no public caller override.
 */
export async function startRemotePublicationWorkflow(
  client: Client,
  config: TemporalRuntimeConfig,
  request: StartRemotePublicationRequest,
): Promise<StartRemotePublicationResponse> {
  const publicationMode = resolveTrustedPublicationMode();

  const sourceHandle = client.workflow.getHandle(
    request.sourceDevelopmentRunWorkflowId,
  );

  let description: Awaited<ReturnType<typeof sourceHandle.describe>>;
  try {
    description = await sourceHandle.describe();
  } catch (error) {
    if (error instanceof WorkflowNotFoundError) {
      rejectSourceNotCompleted("source DevelopmentRun Workflow not found");
    }
    rejectSourceNotCompleted("unable to describe source DevelopmentRun");
  }

  const classification = classifyPriorExecutionStatus(description.status.name);
  if (classification.kind === "open") {
    rejectSourceNotCompleted(
      `source DevelopmentRun is open (status=${classification.status})`,
    );
  }
  if (classification.kind === "unclassifiable") {
    rejectSourceNotCompleted(
      `source DevelopmentRun status unclassifiable (${classification.status})`,
    );
  }

  // Trusted execution provenance on the exact described execution — before
  // binding Run ID or loading result payload.
  assertTrustedDevelopmentRunExecutionProvenance(description);

  // Bind the exact closed execution observed above — do not later read an
  // unbound "current/latest" handle (avoids describe→result races).
  // Temporal Run ID is observational only; domain authority remains the
  // canonical DevelopmentRun Workflow ID + completed campaign result.
  const boundHandle = client.workflow.getHandle(
    request.sourceDevelopmentRunWorkflowId,
    description.runId,
  );

  let rawResult: unknown;
  try {
    rawResult = await boundHandle.result();
  } catch {
    rejectSourceNotCompleted("unable to load source DevelopmentRun result");
  }

  let decoded;
  try {
    decoded = decodeDevelopmentRunResult(rawResult);
  } catch {
    rejectSourceNotCompleted("source DevelopmentRun result malformed");
  }

  if (decoded.outcome !== "completed") {
    const kind =
      "kind" in decoded && typeof decoded.kind === "string"
        ? ` kind=${decoded.kind}`
        : "";
    rejectSourceNotCompleted(
      `source outcome is ${decoded.outcome}${kind}, expected completed`,
    );
  }

  let canonicalSourceId: string;
  try {
    canonicalSourceId = buildDevelopmentRunWorkflowId(
      decoded.sourceRepositoryKey,
      decoded.planDigest,
    );
  } catch {
    rejectSourceNotCompleted(
      "cannot derive canonical DevelopmentRun Workflow ID from completed result",
    );
  }
  if (request.sourceDevelopmentRunWorkflowId !== canonicalSourceId) {
    rejectSourceNotCompleted(
      "sourceDevelopmentRunWorkflowId does not match canonical DevelopmentRun identity from completed result",
    );
  }

  if (decoded.completed.length === 0) {
    rejectSourceNotCompleted("completed campaign has no trusted completions");
  }
  const last = decoded.completed[decoded.completed.length - 1]!;
  if (last.committedRevision !== decoded.executionBaseRevision) {
    rejectSourceNotCompleted(
      "executionBaseRevision does not equal last trusted committedRevision",
    );
  }

  const input: RemotePublicationInput = decodeRemotePublicationInput({
    sourceDevelopmentRunWorkflowId: canonicalSourceId,
    developmentRunResult: decoded,
    publicationMode,
  });

  const workflowId = buildRemotePublicationWorkflowId({
    sourceRepositoryKey: input.developmentRunResult.sourceRepositoryKey,
    planDigest: input.developmentRunResult.planDigest,
    publicationRevision: input.developmentRunResult.executionBaseRevision,
    publicationMode: input.publicationMode,
  });

  try {
    const handle = await client.workflow.start(REMOTE_PUBLICATION_WORKFLOW_NAME, {
      taskQueue: TASK_QUEUES.orchestration,
      workflowId,
      args: [input],
      ...ORDINARY_WORKFLOW_START_ID_POLICIES,
    });

    return {
      workflowId: handle.workflowId,
      runId: handle.firstExecutionRunId,
      namespace: config.namespace,
      taskQueue: TASK_QUEUES.orchestration,
      sourceDevelopmentRunWorkflowId: input.sourceDevelopmentRunWorkflowId,
      publicationMode: input.publicationMode,
      publicationRevision: input.developmentRunResult.executionBaseRevision,
    };
  } catch (error) {
    if (error instanceof WorkflowExecutionAlreadyStartedError) {
      throw new Error(
        `ordinary development:publish rejected for workflowId=${workflowId}: ` +
          `running-Workflow conflict or closed-Workflow reuse is not allowed on this path`,
      );
    }
    throw error;
  }
}

export type { RemotePublicationResult };
