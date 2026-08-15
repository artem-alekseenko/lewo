import fs from "node:fs";
import path from "node:path";
import {
  ARTIFACT_ROLE_MATRIX,
  buildArtifactStoreAuthority,
} from "../../src/runtime/artifact-authority.js";
import {
  materializeDevelopmentCapabilityLayout,
} from "../../src/runtime/capability-roots.js";
import type {
  CommitFilesystemCapabilities,
  ExecutorFilesystemCapabilities,
  PublisherFilesystemCapabilities,
  ReportValidatorFilesystemCapabilities,
  ReviewerFilesystemCapabilities,
  ValidationFilesystemCapabilities,
  WorkspaceFilesystemCapabilities,
} from "../../src/runtime/role-capabilities.js";
import { makeTempStorageRoot } from "../../src/storage/atomic-file.js";
import type { StorageCapabilityId } from "../../src/runtime/capability-ids.js";

const ALL_CAPS = Object.keys(
  // re-derived from materialize default
  {
    "artifacts.workspace": 1,
    "artifacts.executor": 1,
    "artifacts.validation": 1,
    "artifacts.reviewer": 1,
    "idempotency.workspace": 1,
    "idempotency.executor": 1,
    "idempotency.validation": 1,
    "idempotency.reviewer": 1,
    "idempotency.commit": 1,
    "idempotency.publisher": 1,
    workspaces: 1,
    "workspace-registry": 1,
    "workspace-cleanup": 1,
    "snapshot-authorizations": 1,
    "snapshot-objects": 1,
    "executor-attempts": 1,
    "reviewer-attempts": 1,
    "reviewer-protocol-diagnostics": 1,
    "reviewer-views": 1,
    "reviewer-provider-state": 1,
  },
) as StorageCapabilityId[];

export interface DevCapabilityLayout {
  /** Development-only LEWO_STORAGE_ROOT parent. */
  baseRoot: string;
  roots: ReturnType<typeof materializeDevelopmentCapabilityLayout>;
}

/**
 * Materialize a full TA013 development capability layout under a temp root.
 * All roles in a test process share this layout (independent dirs under base).
 */
export function makeDevCapabilityLayout(
  prefix = "lewo-ta013-cap-",
): DevCapabilityLayout {
  const baseRoot = makeTempStorageRoot(prefix);
  const roots = materializeDevelopmentCapabilityLayout(baseRoot, ALL_CAPS);
  return { baseRoot, roots };
}

/** Env map for config loaders in development mode. */
export function devLayoutEnv(
  layout: DevCapabilityLayout,
  extra: NodeJS.ProcessEnv = {},
): NodeJS.ProcessEnv {
  return {
    LEWO_RUNTIME_MODE: "development",
    LEWO_STORAGE_ROOT: layout.baseRoot,
    ...extra,
  };
}

export function workspaceCapabilitiesFromLayout(
  layout: DevCapabilityLayout,
  repository: { repositoryKey: string; repositoryRoot: string },
): WorkspaceFilesystemCapabilities {
  const r = layout.roots;
  return {
    artifacts: buildArtifactStoreAuthority({
      roots: { workspace: r["artifacts.workspace"] },
      writeProducer: ARTIFACT_ROLE_MATRIX.workspace.writeProducer,
      readProducers: ARTIFACT_ROLE_MATRIX.workspace.readProducers,
    }),
    idempotencyRoot: r["idempotency.workspace"],
    workspacesRoot: r.workspaces,
    workspaceRegistryRoot: r["workspace-registry"],
    workspaceCleanupRoot: r["workspace-cleanup"],
    snapshotAuthorizationsRoot: r["snapshot-authorizations"],
    snapshotObjectsRoot: r["snapshot-objects"],
    repository: {
      repositoryKey: repository.repositoryKey,
      repositoryRoot: fs.realpathSync(repository.repositoryRoot),
    },
  };
}

export function executorCapabilitiesFromLayout(
  layout: DevCapabilityLayout,
  repository: { repositoryKey: string; repositoryRoot: string },
): ExecutorFilesystemCapabilities {
  const r = layout.roots;
  return {
    artifacts: buildArtifactStoreAuthority({
      roots: {
        executor: r["artifacts.executor"],
        validation: r["artifacts.validation"],
        reviewer: r["artifacts.reviewer"],
      },
      writeProducer: ARTIFACT_ROLE_MATRIX.executor.writeProducer,
      readProducers: ARTIFACT_ROLE_MATRIX.executor.readProducers,
    }),
    idempotencyRoot: r["idempotency.executor"],
    workspacesRoot: r.workspaces,
    workspaceRegistryRoot: r["workspace-registry"],
    executorAttemptsRoot: r["executor-attempts"],
    repository: {
      repositoryKey: repository.repositoryKey,
      repositoryRoot: fs.realpathSync(repository.repositoryRoot),
    },
  };
}

export function validationCapabilitiesFromLayout(
  layout: DevCapabilityLayout,
  repository: { repositoryKey: string; repositoryRoot: string },
): ValidationFilesystemCapabilities {
  const r = layout.roots;
  return {
    artifacts: buildArtifactStoreAuthority({
      roots: {
        validation: r["artifacts.validation"],
        executor: r["artifacts.executor"],
        workspace: r["artifacts.workspace"],
      },
      writeProducer: ARTIFACT_ROLE_MATRIX.validation.writeProducer,
      readProducers: ARTIFACT_ROLE_MATRIX.validation.readProducers,
    }),
    idempotencyRoot: r["idempotency.validation"],
    workspacesRoot: r.workspaces,
    workspaceRegistryRoot: r["workspace-registry"],
    repository: {
      repositoryKey: repository.repositoryKey,
      repositoryRoot: fs.realpathSync(repository.repositoryRoot),
    },
  };
}

export function reviewerCapabilitiesFromLayout(
  layout: DevCapabilityLayout,
): ReviewerFilesystemCapabilities {
  const r = layout.roots;
  return {
    artifacts: buildArtifactStoreAuthority({
      roots: {
        reviewer: r["artifacts.reviewer"],
        validation: r["artifacts.validation"],
        executor: r["artifacts.executor"],
        workspace: r["artifacts.workspace"],
      },
      writeProducer: ARTIFACT_ROLE_MATRIX.reviewer.writeProducer,
      readProducers: ARTIFACT_ROLE_MATRIX.reviewer.readProducers,
    }),
    idempotencyRoot: r["idempotency.reviewer"],
    snapshotAuthorizationsRoot: r["snapshot-authorizations"],
    snapshotObjectsRoot: r["snapshot-objects"],
    reviewerAttemptsRoot: r["reviewer-attempts"],
    reviewerViewsRoot: r["reviewer-views"],
    reviewerProviderStateRoot: r["reviewer-provider-state"],
  };
}

export function reportValidatorCapabilitiesFromLayout(
  layout: DevCapabilityLayout,
): ReportValidatorFilesystemCapabilities {
  const r = layout.roots;
  return {
    artifacts: buildArtifactStoreAuthority({
      roots: {
        workspace: r["artifacts.workspace"],
        executor: r["artifacts.executor"],
        validation: r["artifacts.validation"],
        reviewer: r["artifacts.reviewer"],
      },
      readProducers: ARTIFACT_ROLE_MATRIX["report-validator"].readProducers,
    }),
    reviewerProtocolDiagnosticsRoot: r["reviewer-protocol-diagnostics"],
  };
}

export function commitCapabilitiesFromLayout(
  layout: DevCapabilityLayout,
  repository: { repositoryKey: string; repositoryRoot: string },
): CommitFilesystemCapabilities {
  const r = layout.roots;
  return {
    artifacts: buildArtifactStoreAuthority({
      roots: {
        workspace: r["artifacts.workspace"],
        executor: r["artifacts.executor"],
        validation: r["artifacts.validation"],
        reviewer: r["artifacts.reviewer"],
      },
      readProducers: ARTIFACT_ROLE_MATRIX.commit.readProducers,
    }),
    idempotencyRoot: r["idempotency.commit"],
    workspaceCleanupRoot: r["workspace-cleanup"],
    snapshotAuthorizationsRoot: r["snapshot-authorizations"],
    snapshotObjectsRoot: r["snapshot-objects"],
    repository: {
      repositoryKey: repository.repositoryKey,
      repositoryRoot: fs.realpathSync(repository.repositoryRoot),
    },
  };
}

export function publisherCapabilitiesFromLayout(
  layout: DevCapabilityLayout,
  repository: { repositoryKey: string; repositoryRoot: string },
): PublisherFilesystemCapabilities {
  const r = layout.roots;
  return {
    idempotencyRoot: r["idempotency.publisher"],
    repository: {
      repositoryKey: repository.repositoryKey,
      repositoryRoot: fs.realpathSync(repository.repositoryRoot),
    },
  };
}

/** Join a capability root with run-relative segments (test path helpers). */
export function capPath(
  root: string,
  ...segments: string[]
): string {
  return path.join(root, ...segments);
}
