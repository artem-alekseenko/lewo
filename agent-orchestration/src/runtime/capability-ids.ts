/**
 * Independently mountable filesystem capability identities (TA013.1).
 *
 * Production Workers receive only the capabilities required by their role.
 * Ansible/systemd (TA013.2) bind-mounts these roots; Workers must not treat a
 * shared parent directory as filesystem authority.
 */

/** Artifact producer identities with distinct writable roots. */
export const ARTIFACT_PRODUCERS = [
  "workspace",
  "executor",
  "validation",
  "reviewer",
] as const;
export type ArtifactProducer = (typeof ARTIFACT_PRODUCERS)[number];

/** Roles that own LocalIdempotencyStore write authority. */
export const IDEMPOTENCY_ROLES = [
  "workspace",
  "executor",
  "validation",
  "reviewer",
  "commit",
  "publisher",
] as const;
export type IdempotencyRole = (typeof IDEMPOTENCY_ROLES)[number];

/**
 * Full set of storage capability ids that may appear in production mounts.
 * TLS credential files are transport secrets, not storage capabilities.
 */
export const STORAGE_CAPABILITY_IDS = [
  "artifacts.workspace",
  "artifacts.executor",
  "artifacts.validation",
  "artifacts.reviewer",
  "idempotency.workspace",
  "idempotency.executor",
  "idempotency.validation",
  "idempotency.reviewer",
  "idempotency.commit",
  "idempotency.publisher",
  "workspaces",
  "workspace-registry",
  "workspace-cleanup",
  "snapshot-authorizations",
  "snapshot-objects",
  "executor-attempts",
  "reviewer-attempts",
  "reviewer-protocol-diagnostics",
  "reviewer-views",
  "reviewer-provider-state",
] as const;

export type StorageCapabilityId = (typeof STORAGE_CAPABILITY_IDS)[number];

/** Production env var for each capability root (absolute path). */
export const CAPABILITY_ENV_KEYS: Record<StorageCapabilityId, string> = {
  "artifacts.workspace": "LEWO_CAP_ARTIFACTS_WORKSPACE",
  "artifacts.executor": "LEWO_CAP_ARTIFACTS_EXECUTOR",
  "artifacts.validation": "LEWO_CAP_ARTIFACTS_VALIDATION",
  "artifacts.reviewer": "LEWO_CAP_ARTIFACTS_REVIEWER",
  "idempotency.workspace": "LEWO_CAP_IDEMPOTENCY_WORKSPACE",
  "idempotency.executor": "LEWO_CAP_IDEMPOTENCY_EXECUTOR",
  "idempotency.validation": "LEWO_CAP_IDEMPOTENCY_VALIDATION",
  "idempotency.reviewer": "LEWO_CAP_IDEMPOTENCY_REVIEWER",
  "idempotency.commit": "LEWO_CAP_IDEMPOTENCY_COMMIT",
  "idempotency.publisher": "LEWO_CAP_IDEMPOTENCY_PUBLISHER",
  workspaces: "LEWO_CAP_WORKSPACES",
  "workspace-registry": "LEWO_CAP_WORKSPACE_REGISTRY",
  "workspace-cleanup": "LEWO_CAP_WORKSPACE_CLEANUP",
  "snapshot-authorizations": "LEWO_CAP_SNAPSHOT_AUTHORIZATIONS",
  "snapshot-objects": "LEWO_CAP_SNAPSHOT_OBJECTS",
  "executor-attempts": "LEWO_CAP_EXECUTOR_ATTEMPTS",
  "reviewer-attempts": "LEWO_CAP_REVIEWER_ATTEMPTS",
  "reviewer-protocol-diagnostics": "LEWO_CAP_REVIEWER_PROTOCOL_DIAGNOSTICS",
  "reviewer-views": "LEWO_CAP_REVIEWER_VIEWS",
  "reviewer-provider-state": "LEWO_CAP_REVIEWER_PROVIDER_STATE",
};

/** Development relative segments under LEWO_STORAGE_ROOT/cap/. */
export const DEV_CAPABILITY_SEGMENTS: Record<
  StorageCapabilityId,
  readonly string[]
> = {
  "artifacts.workspace": ["cap", "artifacts", "workspace"],
  "artifacts.executor": ["cap", "artifacts", "executor"],
  "artifacts.validation": ["cap", "artifacts", "validation"],
  "artifacts.reviewer": ["cap", "artifacts", "reviewer"],
  "idempotency.workspace": ["cap", "idempotency", "workspace"],
  "idempotency.executor": ["cap", "idempotency", "executor"],
  "idempotency.validation": ["cap", "idempotency", "validation"],
  "idempotency.reviewer": ["cap", "idempotency", "reviewer"],
  "idempotency.commit": ["cap", "idempotency", "commit"],
  "idempotency.publisher": ["cap", "idempotency", "publisher"],
  workspaces: ["cap", "workspaces"],
  "workspace-registry": ["cap", "workspace-registry"],
  "workspace-cleanup": ["cap", "workspace-cleanup"],
  "snapshot-authorizations": ["cap", "snapshot-authorizations"],
  "snapshot-objects": ["cap", "snapshot-objects"],
  "executor-attempts": ["cap", "executor-attempts"],
  "reviewer-attempts": ["cap", "reviewer-attempts"],
  "reviewer-protocol-diagnostics": ["cap", "reviewer-protocol-diagnostics"],
  "reviewer-views": ["cap", "reviewer-views"],
  "reviewer-provider-state": ["cap", "reviewer-provider-state"],
};
