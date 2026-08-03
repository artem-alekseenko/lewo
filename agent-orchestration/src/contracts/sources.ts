import type { NonEmptyExternalBlockCodes } from "./enums.js";
import type { ArtifactBinding } from "./artifacts.js";
import type {
  ExecutionScopeKey,
  TreeRevision,
  WorkspaceRef,
} from "./identifiers.js";

export interface WorkspaceRevisionMeasurement {
  measurement: ArtifactBinding;
  workspaceRef: WorkspaceRef;
  treeRevision: TreeRevision;
  executionScopeKey: ExecutionScopeKey;
  taskKey: string;
  requestCorrelationId: string;
  logicalImplementationAttempt: number;
}

export interface PassedValidationImplementationSource {
  kind: "validation";
  validationKind: "passed";
  validationResult: ArtifactBinding;
  treeRevision: TreeRevision;
  externalBlockCodes?: never;
}

export interface BlockedExternalValidationImplementationSource {
  kind: "validation";
  validationKind: "blocked_external";
  validationResult: ArtifactBinding;
  treeRevision: TreeRevision;
  externalBlockCodes: NonEmptyExternalBlockCodes;
}

export type ValidationImplementationSource =
  | PassedValidationImplementationSource
  | BlockedExternalValidationImplementationSource;

export interface ExecutorBlockedImplementationSource {
  kind: "executor_blocked";
  blockerEvidence: ArtifactBinding;
  externalBlockCodes: NonEmptyExternalBlockCodes;
  workspaceMeasurement: WorkspaceRevisionMeasurement;
}

export type ImplementationSourceProvenance =
  | ValidationImplementationSource
  | ExecutorBlockedImplementationSource;
