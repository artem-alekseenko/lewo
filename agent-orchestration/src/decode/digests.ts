import {
  SHA256_DIGEST_PATTERN,
  type ActivityInputDigest,
  type ArtifactDigest,
  type AuthorizationDigest,
  type EvidenceSetDigest,
  type Sha256Digest,
  type SnapshotContentDigest,
  type SourceBindingDigest,
  type TaskDefinitionDigest,
  type TaskPlanDigest,
} from "../contracts/digests.js";
import { failDecode } from "./errors.js";

function decodeSha256Digest<Kind extends string>(
  value: unknown,
  kind: Kind,
  label: string,
): Sha256Digest<Kind> {
  if (typeof value !== "string") {
    failDecode(`${label}: expected string digest for kind ${kind}`);
  }
  if (!SHA256_DIGEST_PATTERN.test(value)) {
    failDecode(
      `${label}: digest must match ^sha256:[0-9a-f]{64}$ (kind ${kind})`,
    );
  }
  return value as Sha256Digest<Kind>;
}

export function decodeArtifactDigest(
  value: unknown,
  label = "ArtifactDigest",
): ArtifactDigest {
  return decodeSha256Digest(value, "artifact", label);
}

export function decodeSnapshotContentDigest(
  value: unknown,
  label = "SnapshotContentDigest",
): SnapshotContentDigest {
  return decodeSha256Digest(value, "snapshot-content", label);
}

export function decodeAuthorizationDigest(
  value: unknown,
  label = "AuthorizationDigest",
): AuthorizationDigest {
  return decodeSha256Digest(value, "review-snapshot-authorization", label);
}

export function decodeSourceBindingDigest(
  value: unknown,
  label = "SourceBindingDigest",
): SourceBindingDigest {
  return decodeSha256Digest(value, "implementation-source", label);
}

export function decodeEvidenceSetDigest(
  value: unknown,
  label = "EvidenceSetDigest",
): EvidenceSetDigest {
  return decodeSha256Digest(value, "reviewer-evidence-set", label);
}

export function decodeActivityInputDigest(
  value: unknown,
  label = "ActivityInputDigest",
): ActivityInputDigest {
  return decodeSha256Digest(value, "activity-input", label);
}

/** Unsafe brand after runtime validation — keep isolated to constructors. */
export function brandArtifactDigest(valid: `sha256:${string}`): ArtifactDigest {
  return decodeArtifactDigest(valid);
}

export function brandActivityInputDigest(
  valid: `sha256:${string}`,
): ActivityInputDigest {
  return decodeActivityInputDigest(valid);
}

export function brandSnapshotContentDigest(
  valid: `sha256:${string}`,
): SnapshotContentDigest {
  return decodeSnapshotContentDigest(valid);
}

export function brandAuthorizationDigest(
  valid: `sha256:${string}`,
): AuthorizationDigest {
  return decodeAuthorizationDigest(valid);
}

export function brandSourceBindingDigest(
  valid: `sha256:${string}`,
): SourceBindingDigest {
  return decodeSourceBindingDigest(valid);
}

export function decodeTaskDefinitionDigest(
  value: unknown,
  label = "TaskDefinitionDigest",
): TaskDefinitionDigest {
  return decodeSha256Digest(value, "task-definition", label);
}

export function decodeTaskPlanDigest(
  value: unknown,
  label = "TaskPlanDigest",
): TaskPlanDigest {
  return decodeSha256Digest(value, "task-plan", label);
}

export function brandTaskDefinitionDigest(
  valid: `sha256:${string}`,
): TaskDefinitionDigest {
  return decodeTaskDefinitionDigest(valid);
}

export function brandTaskPlanDigest(
  valid: `sha256:${string}`,
): TaskPlanDigest {
  return decodeTaskPlanDigest(valid);
}
