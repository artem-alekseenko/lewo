/**
 * Nominal SHA-256 digest kinds.
 *
 * Runtime encoding for every kind: ^sha256:[0-9a-f]{64}$
 * Construction/decoding is isolated in decode/digests.ts.
 */

export type Sha256Text = `sha256:${string}`;

export type Sha256Digest<Kind extends string> = Sha256Text & {
  readonly __sha256DigestKind: Kind;
};

export type ArtifactDigest = Sha256Digest<"artifact">;
export type SnapshotContentDigest = Sha256Digest<"snapshot-content">;
export type AuthorizationDigest = Sha256Digest<"review-snapshot-authorization">;
export type SourceBindingDigest = Sha256Digest<"implementation-source">;
export type EvidenceSetDigest = Sha256Digest<"reviewer-evidence-set">;
export type ActivityInputDigest = Sha256Digest<"activity-input">;
/** Canonical Speckit task-definition digest (TA015 / capability 003). */
export type TaskDefinitionDigest = Sha256Digest<"task-definition">;
/** Compact TrustedPlanSnapshot digest (TA015 / capability 003). */
export type TaskPlanDigest = Sha256Digest<"task-plan">;

export type DigestKind =
  | "artifact"
  | "snapshot-content"
  | "review-snapshot-authorization"
  | "implementation-source"
  | "reviewer-evidence-set"
  | "activity-input"
  | "task-definition"
  | "task-plan";

export const SHA256_DIGEST_PATTERN = /^sha256:[0-9a-f]{64}$/;
