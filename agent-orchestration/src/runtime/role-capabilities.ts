import type { ArtifactStoreAuthority } from "../storage/filesystem-artifact-store.js";
import type { CapabilityRoot } from "./capability-roots.js";

/**
 * Per-role filesystem capability contracts (TA013.1).
 *
 * Types intentionally omit capabilities the role must not consume so accidental
 * broad-root wiring is a type error rather than a silent grant.
 */

/** Shared Git repository authority (absolute root + configured key). */
export interface RepositoryCapability {
  repositoryKey: string;
  repositoryRoot: string;
}

/** Workspace lifecycle + Git worktree management (agent-workspace). */
export interface WorkspaceFilesystemCapabilities {
  artifacts: ArtifactStoreAuthority;
  idempotencyRoot: CapabilityRoot;
  workspacesRoot: CapabilityRoot;
  workspaceRegistryRoot: CapabilityRoot;
  workspaceCleanupRoot: CapabilityRoot;
  snapshotAuthorizationsRoot: CapabilityRoot;
  snapshotObjectsRoot: CapabilityRoot;
  repository: RepositoryCapability;
}

/** Mutable owned workspace + executor artifacts (agent-executor). */
export interface ExecutorFilesystemCapabilities {
  artifacts: ArtifactStoreAuthority;
  idempotencyRoot: CapabilityRoot;
  workspacesRoot: CapabilityRoot;
  workspaceRegistryRoot: CapabilityRoot;
  /** Registry cleanup is not written by executor; not included. */
  executorAttemptsRoot: CapabilityRoot;
  repository: RepositoryCapability;
}

/** Workspace execute + validation artifacts (agent-validation). */
export interface ValidationFilesystemCapabilities {
  artifacts: ArtifactStoreAuthority;
  idempotencyRoot: CapabilityRoot;
  workspacesRoot: CapabilityRoot;
  workspaceRegistryRoot: CapabilityRoot;
  repository: RepositoryCapability;
}

/** Artifact read + durable reviewer-protocol diagnostic write (agent-report-validator). */
export interface ReportValidatorFilesystemCapabilities {
  artifacts: ArtifactStoreAuthority;
  /**
   * Dedicated write authority for bounded reviewer-render-protocol diagnostics
   * (TA023). Distinct from reviewer-attempts (reviewer-owned spawn claims).
   */
  reviewerProtocolDiagnosticsRoot: CapabilityRoot;
}

/** Sealed review views + snapshot read + reviewer artifacts (agent-reviewer). */
export interface ReviewerFilesystemCapabilities {
  artifacts: ArtifactStoreAuthority;
  idempotencyRoot: CapabilityRoot;
  snapshotAuthorizationsRoot: CapabilityRoot;
  snapshotObjectsRoot: CapabilityRoot;
  reviewerAttemptsRoot: CapabilityRoot;
  reviewerViewsRoot: CapabilityRoot;
  reviewerProviderStateRoot: CapabilityRoot;
}

/**
 * Trusted commit CAS + accepted snapshot/artifact reads (agent-commit).
 * No model credentials; no generic mutable implementation workspace.
 */
export interface CommitFilesystemCapabilities {
  artifacts: ArtifactStoreAuthority;
  idempotencyRoot: CapabilityRoot;
  workspaceCleanupRoot: CapabilityRoot;
  snapshotAuthorizationsRoot: CapabilityRoot;
  snapshotObjectsRoot: CapabilityRoot;
  repository: RepositoryCapability;
}

/**
 * Optional remote publication (agent-publisher / TA018).
 * Read-only authoritative repository access + publisher idempotency only.
 * No model credentials; no ArtifactStore mutation; no commit ref-write;
 * no snapshot mutation; no unrelated idempotency roots.
 */
export interface PublisherFilesystemCapabilities {
  idempotencyRoot: CapabilityRoot;
  repository: RepositoryCapability;
}

/**
 * agent-orchestration: Temporal only. No ArtifactStore / workspace / snapshot /
 * repository filesystem capability. TLS credential files are transport secrets.
 */
export type OrchestrationFilesystemCapabilities = Record<string, never>;
