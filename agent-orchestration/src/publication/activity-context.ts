import { activityInfo } from "@temporalio/activity";
import type { PublishRemoteRevisionInput } from "../contracts/publication.js";
import { buildDevelopmentRunWorkflowId } from "../pure/development-run-workflow-id.js";
import { buildRemotePublicationWorkflowId } from "../pure/publication-workflow-id.js";
import { failPublication } from "./errors.js";

export interface TrustedPublicationActivityScope {
  namespace: string;
  publicationWorkflowId: string;
}

/**
 * Publication Activity context authority.
 *
 * Verifies the scheduling Workflow ID matches the canonical publication ID
 * derived from the completed DevelopmentRun identity + mode, and that the
 * source DevelopmentRun Workflow ID matches the canonical campaign ID.
 */
export function requireTrustedPublicationActivityScope(input: {
  publishInput: PublishRemoteRevisionInput;
  configuredRepositoryKey: string;
  configuredPublicationMode: string;
}): TrustedPublicationActivityScope {
  let info: ReturnType<typeof activityInfo>;
  try {
    info = activityInfo();
  } catch {
    failPublication(
      "orchestration_invariant_failed",
      "Publication Activity requires Temporal Activity context",
    );
  }

  const publicationWorkflowId = info.workflowExecution?.workflowId;
  if (
    publicationWorkflowId === undefined ||
    publicationWorkflowId.length === 0 ||
    info.namespace.length === 0
  ) {
    failPublication(
      "orchestration_invariant_failed",
      "Publication Activity requires scheduling Workflow identity",
    );
  }

  return verifyTrustedPublicationActivityScope({
    namespace: info.namespace,
    publicationWorkflowId,
    publishInput: input.publishInput,
    configuredRepositoryKey: input.configuredRepositoryKey,
    configuredPublicationMode: input.configuredPublicationMode,
  });
}

export function verifyTrustedPublicationActivityScope(input: {
  namespace: string;
  publicationWorkflowId: string;
  publishInput: PublishRemoteRevisionInput;
  configuredRepositoryKey: string;
  configuredPublicationMode: string;
}): TrustedPublicationActivityScope {
  const completed = input.publishInput.developmentRunResult;
  if (
    completed.sourceRepositoryKey !== input.configuredRepositoryKey ||
    input.publishInput.publicationMode !== input.configuredPublicationMode
  ) {
    failPublication(
      "orchestration_invariant_failed",
      "publication Activity config identity mismatch",
    );
  }

  let canonicalSourceId: string;
  try {
    canonicalSourceId = buildDevelopmentRunWorkflowId(
      completed.sourceRepositoryKey,
      completed.planDigest,
    );
  } catch {
    failPublication(
      "publication_source_not_completed",
      "cannot derive canonical DevelopmentRun Workflow ID",
    );
  }
  if (input.publishInput.sourceDevelopmentRunWorkflowId !== canonicalSourceId) {
    failPublication(
      "publication_source_not_completed",
      "sourceDevelopmentRunWorkflowId does not match canonical DevelopmentRun identity",
    );
  }

  let expected: string;
  try {
    expected = buildRemotePublicationWorkflowId({
      sourceRepositoryKey: completed.sourceRepositoryKey,
      planDigest: completed.planDigest,
      publicationRevision: completed.executionBaseRevision,
      publicationMode: input.publishInput.publicationMode,
    });
  } catch {
    failPublication(
      "orchestration_invariant_failed",
      "cannot derive canonical publication workflowId",
    );
  }
  if (input.publicationWorkflowId !== expected) {
    failPublication(
      "orchestration_invariant_failed",
      "publication workflowId mismatch versus completed DevelopmentRun identity",
    );
  }

  return {
    namespace: input.namespace,
    publicationWorkflowId: input.publicationWorkflowId,
  };
}
