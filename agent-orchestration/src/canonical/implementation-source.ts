import type { ArtifactBinding } from "../contracts/artifacts.js";
import type { SourceBindingDigest } from "../contracts/digests.js";
import type {
  ImplementationSourceProvenance,
  WorkspaceRevisionMeasurement,
} from "../contracts/sources.js";
import type { WorkspaceRef } from "../contracts/identifiers.js";
import { decodeExactArtifactBinding, decodeNormativeWorkspaceRef } from "../decode/artifacts.js";
import { decodeNonEmptyExternalBlockCodes } from "../decode/block-codes.js";
import { brandSourceBindingDigest } from "../decode/digests.js";
import { assertNever } from "../decode/errors.js";
import { decodeImplementationSourceProvenance } from "../decode/sources.js";
import { decodeTreeRevision } from "../decode/stages.js";
import { decodeStrictWorkspaceRevisionMeasurement } from "../decode/workspace-activity.js";
import { sha256HexDigest } from "../validate/hash.js";

/**
 * Versioned deterministic canonical serialization of ImplementationSourceProvenance.
 * schemaVersion marker: implementation-source/1
 *
 * Decode the unknown/union BEFORE canonicalization. Exhaustive discrimination
 * runs only on the decoded union — invalid discriminators cannot canonicalize.
 */
export function canonicalizeImplementationSourceProvenance(
  source: ImplementationSourceProvenance,
): string {
  const decoded = decodeImplementationSourceProvenance(source);
  switch (decoded.kind) {
    case "validation": {
      switch (decoded.validationKind) {
        case "passed":
          return JSON.stringify({
            schemaVersion: "implementation-source/1",
            kind: "validation",
            validationKind: "passed",
            validationResult: canonicalizeArtifactBinding(
              decoded.validationResult,
            ),
            treeRevision: decodeTreeRevision(decoded.treeRevision),
          });
        case "blocked_external":
          return JSON.stringify({
            schemaVersion: "implementation-source/1",
            kind: "validation",
            validationKind: "blocked_external",
            validationResult: canonicalizeArtifactBinding(
              decoded.validationResult,
            ),
            treeRevision: decodeTreeRevision(decoded.treeRevision),
            externalBlockCodes: [
              ...decodeNonEmptyExternalBlockCodes(decoded.externalBlockCodes),
            ],
          });
        default:
          return assertNever(decoded, "ImplementationSourceProvenance.validationKind");
      }
    }
    case "executor_blocked":
      return JSON.stringify({
        schemaVersion: "implementation-source/1",
        kind: "executor_blocked",
        blockerEvidence: canonicalizeArtifactBinding(decoded.blockerEvidence),
        externalBlockCodes: [
          ...decodeNonEmptyExternalBlockCodes(decoded.externalBlockCodes),
        ],
        workspaceMeasurement: canonicalizeWorkspaceRevisionMeasurement(
          decodeStrictWorkspaceRevisionMeasurement(decoded.workspaceMeasurement),
        ),
      });
    default:
      return assertNever(decoded, "ImplementationSourceProvenance.kind");
  }
}

function canonicalizeArtifactBinding(binding: ArtifactBinding): {
  ref: string;
  digest: string;
} {
  const decoded = decodeExactArtifactBinding(binding);
  return { ref: decoded.ref, digest: decoded.digest };
}

function canonicalizeWorkspaceRef(ref: WorkspaceRef): { id: string } {
  return { id: decodeNormativeWorkspaceRef(ref).id };
}

function canonicalizeWorkspaceRevisionMeasurement(
  measurement: WorkspaceRevisionMeasurement,
): {
  measurement: { ref: string; digest: string };
  workspaceRef: { id: string };
  treeRevision: string;
  executionScopeKey: string;
  taskKey: string;
  requestCorrelationId: string;
  logicalImplementationAttempt: number;
} {
  return {
    measurement: canonicalizeArtifactBinding(measurement.measurement),
    workspaceRef: canonicalizeWorkspaceRef(measurement.workspaceRef),
    treeRevision: measurement.treeRevision,
    executionScopeKey: measurement.executionScopeKey,
    taskKey: measurement.taskKey,
    requestCorrelationId: measurement.requestCorrelationId,
    logicalImplementationAttempt: measurement.logicalImplementationAttempt,
  };
}

export function sha256SourceBindingDigest(
  source: ImplementationSourceProvenance,
): SourceBindingDigest {
  const canonical = canonicalizeImplementationSourceProvenance(source);
  return brandSourceBindingDigest(
    sha256HexDigest(new TextEncoder().encode(canonical)),
  );
}
