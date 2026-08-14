import type {
  PublicationDisposition,
  PublicationFailedResult,
  PublicationFailureCode,
  PublicationMode,
  PublishedPullRequest,
  PublishedResult,
  PublishRemoteRevisionInput,
  RemotePublicationInput,
  RemotePublicationResult,
} from "../contracts/publication.js";
import { PUBLICATION_FAILURE_CODES, PUBLICATION_MODES } from "../contracts/publication.js";
import {
  decodeDevelopmentRunCampaignCompletedResultOnly,
} from "./development-run-publication.js";
import { assertExactKeys, assertObject, failDecode } from "./errors.js";
import { decodeTaskPlanDigest } from "./digests.js";
import { decodeTreeRevision } from "./stages.js";

const PUBLICATION_FAILURE_CODE_SET = new Set<string>(PUBLICATION_FAILURE_CODES);
const PUBLICATION_MODE_SET = new Set<string>(PUBLICATION_MODES);

function decodeNonEmptyString(value: unknown, label: string): string {
  if (typeof value !== "string" || value.length === 0) {
    failDecode(`${label}: must be non-empty string`);
  }
  return value;
}

function decodePublicationMode(
  value: unknown,
  label: string,
): PublicationMode {
  if (typeof value !== "string" || !PUBLICATION_MODE_SET.has(value)) {
    failDecode(`${label}: unknown PublicationMode`);
  }
  return value as PublicationMode;
}

function decodePublicationFailureCode(
  value: unknown,
  label: string,
): PublicationFailureCode {
  if (typeof value !== "string" || !PUBLICATION_FAILURE_CODE_SET.has(value)) {
    failDecode(`${label}: unknown PublicationFailureCode`);
  }
  return value as PublicationFailureCode;
}

function decodeDisposition(
  value: unknown,
  label: string,
): PublicationDisposition {
  if (value !== "created" && value !== "recovered") {
    failDecode(`${label}: must be created|recovered`);
  }
  return value;
}

const FORBIDDEN_PUBLICATION_INPUT_KEYS = [
  "revision",
  "sha",
  "commit",
  "publicationRevision",
  "localRef",
  "remoteRef",
  "remoteUrl",
  "remote",
  "githubOwner",
  "githubRepository",
  "githubRepo",
  "githubBase",
  "githubBaseRef",
  "githubHead",
  "prTitle",
  "prBody",
  "token",
  "sshKey",
  "knownHosts",
  "sshPrivateKeyPath",
  "githubTokenPath",
  "credentials",
  "repositoryRoot",
] as const;

/**
 * Strict decoder for Client → RemotePublicationWorkflow input.
 * Rejects caller-controlled destination / credential / revision overrides.
 */
export function decodeRemotePublicationInput(
  value: unknown,
  label = "RemotePublicationInput",
): RemotePublicationInput {
  assertObject(value, label);
  for (const banned of FORBIDDEN_PUBLICATION_INPUT_KEYS) {
    if (banned in value) {
      failDecode(`${label}: forbidden field ${banned}`);
    }
  }
  assertExactKeys(
    value,
    [
      "sourceDevelopmentRunWorkflowId",
      "developmentRunResult",
      "publicationMode",
    ],
    label,
  );
  const sourceDevelopmentRunWorkflowId = decodeNonEmptyString(
    value.sourceDevelopmentRunWorkflowId,
    `${label}.sourceDevelopmentRunWorkflowId`,
  );
  const developmentRunResult = decodeDevelopmentRunCampaignCompletedResultOnly(
    value.developmentRunResult,
    `${label}.developmentRunResult`,
  );
  const publicationMode = decodePublicationMode(
    value.publicationMode,
    `${label}.publicationMode`,
  );
  return {
    sourceDevelopmentRunWorkflowId,
    developmentRunResult,
    publicationMode,
  };
}

/**
 * Strict decoder for Workflow → publishRemoteRevision Activity input.
 */
export function decodePublishRemoteRevisionInput(
  value: unknown,
  label = "PublishRemoteRevisionInput",
): PublishRemoteRevisionInput {
  return decodeRemotePublicationInput(value, label);
}

function decodePublishedPullRequest(
  value: unknown,
  label: string,
): PublishedPullRequest {
  assertObject(value, label);
  assertExactKeys(
    value,
    ["provider", "number", "url", "headRef", "baseRef", "disposition"],
    label,
  );
  if (value.provider !== "github") {
    failDecode(`${label}.provider: must be github`);
  }
  if (
    typeof value.number !== "number" ||
    !Number.isSafeInteger(value.number) ||
    value.number < 1
  ) {
    failDecode(`${label}.number: must be a positive integer`);
  }
  return {
    provider: "github",
    number: value.number,
    url: decodeNonEmptyString(value.url, `${label}.url`),
    headRef: decodeNonEmptyString(value.headRef, `${label}.headRef`),
    baseRef: decodeNonEmptyString(value.baseRef, `${label}.baseRef`),
    disposition: decodeDisposition(value.disposition, `${label}.disposition`),
  };
}

export function decodePublishedResult(
  value: unknown,
  label = "PublishedResult",
): PublishedResult {
  assertObject(value, label);
  const keys = Object.keys(value).sort();
  const withoutPr = [
    "outcome",
    "planDigest",
    "publicationMode",
    "publicationRevision",
    "pushDisposition",
    "remoteRef",
    "schemaVersion",
    "sourceDevelopmentRunWorkflowId",
    "sourceRepositoryKey",
  ];
  const withPr = [...withoutPr, "pullRequest"].sort();
  const expected = "pullRequest" in value ? withPr : withoutPr;
  if (JSON.stringify(keys) !== JSON.stringify(expected)) {
    failDecode(`${label}: exact-key mismatch`);
  }
  if (value.schemaVersion !== "remote-publication-result/1") {
    failDecode(`${label}.schemaVersion: unsupported`);
  }
  if (value.outcome !== "published") {
    failDecode(`${label}.outcome: must be published`);
  }
  const result: PublishedResult = {
    schemaVersion: "remote-publication-result/1",
    outcome: "published",
    sourceDevelopmentRunWorkflowId: decodeNonEmptyString(
      value.sourceDevelopmentRunWorkflowId,
      `${label}.sourceDevelopmentRunWorkflowId`,
    ),
    planDigest: decodeTaskPlanDigest(value.planDigest, `${label}.planDigest`),
    sourceRepositoryKey: decodeNonEmptyString(
      value.sourceRepositoryKey,
      `${label}.sourceRepositoryKey`,
    ),
    publicationRevision: decodeTreeRevision(
      value.publicationRevision,
      `${label}.publicationRevision`,
    ),
    publicationMode: decodePublicationMode(
      value.publicationMode,
      `${label}.publicationMode`,
    ),
    remoteRef: decodeNonEmptyString(value.remoteRef, `${label}.remoteRef`),
    pushDisposition: decodeDisposition(
      value.pushDisposition,
      `${label}.pushDisposition`,
    ),
  };
  if ("pullRequest" in value) {
    result.pullRequest = decodePublishedPullRequest(
      value.pullRequest,
      `${label}.pullRequest`,
    );
  }
  return result;
}

export function decodePublicationFailedResult(
  value: unknown,
  label = "PublicationFailedResult",
): PublicationFailedResult {
  assertObject(value, label);
  const allowed = new Set([
    "schemaVersion",
    "outcome",
    "publicationFailureCode",
    "sourceDevelopmentRunWorkflowId",
    "planDigest",
    "sourceRepositoryKey",
    "publicationRevision",
    "publicationMode",
  ]);
  for (const key of Object.keys(value)) {
    if (!allowed.has(key)) {
      failDecode(`${label}: unknown field ${key}`);
    }
  }
  for (const required of [
    "schemaVersion",
    "outcome",
    "publicationFailureCode",
    "sourceDevelopmentRunWorkflowId",
  ] as const) {
    if (!(required in value)) {
      failDecode(`${label}: missing ${required}`);
    }
  }
  if (value.schemaVersion !== "remote-publication-result/1") {
    failDecode(`${label}.schemaVersion: unsupported`);
  }
  if (value.outcome !== "failed") {
    failDecode(`${label}.outcome: must be failed`);
  }
  const result: PublicationFailedResult = {
    schemaVersion: "remote-publication-result/1",
    outcome: "failed",
    publicationFailureCode: decodePublicationFailureCode(
      value.publicationFailureCode,
      `${label}.publicationFailureCode`,
    ),
    sourceDevelopmentRunWorkflowId: decodeNonEmptyString(
      value.sourceDevelopmentRunWorkflowId,
      `${label}.sourceDevelopmentRunWorkflowId`,
    ),
  };
  if ("planDigest" in value) {
    result.planDigest = decodeTaskPlanDigest(
      value.planDigest,
      `${label}.planDigest`,
    );
  }
  if ("sourceRepositoryKey" in value) {
    result.sourceRepositoryKey = decodeNonEmptyString(
      value.sourceRepositoryKey,
      `${label}.sourceRepositoryKey`,
    );
  }
  if ("publicationRevision" in value) {
    result.publicationRevision = decodeTreeRevision(
      value.publicationRevision,
      `${label}.publicationRevision`,
    );
  }
  if ("publicationMode" in value) {
    result.publicationMode = decodePublicationMode(
      value.publicationMode,
      `${label}.publicationMode`,
    );
  }
  return result;
}

export function decodeRemotePublicationResult(
  value: unknown,
  label = "RemotePublicationResult",
): RemotePublicationResult {
  assertObject(value, label);
  if (!("outcome" in value) || typeof value.outcome !== "string") {
    failDecode(`${label}: outcome required`);
  }
  if (value.outcome === "published") {
    return decodePublishedResult(value, label);
  }
  if (value.outcome === "failed") {
    return decodePublicationFailedResult(value, label);
  }
  failDecode(`${label}: unknown outcome`);
}
