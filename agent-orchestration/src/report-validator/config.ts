import {
  ARTIFACT_ROLE_MATRIX,
  buildArtifactStoreAuthority,
} from "../runtime/artifact-authority.js";
import { resolveRequiredCapabilityRoots } from "../runtime/capability-roots.js";
import { loadRuntimeMode } from "../runtime/mode.js";
import type { ReportValidatorFilesystemCapabilities } from "../runtime/role-capabilities.js";

export interface ReportValidatorRuntimeConfig {
  capabilities: ReportValidatorFilesystemCapabilities;
}

/**
 * Fail-closed report-validator runtime configuration (TA013.1 + TA023).
 *
 * Artifact-read authority plus bounded write of reviewer render-protocol
 * diagnostics under the dedicated `reviewer-protocol-diagnostics` capability.
 * No reviewer-attempts access (spawn-claim journal remains reviewer-owned).
 * No workspace/repo/snapshot mounts, no model providers, no Git credentials,
 * no general idempotency write authority.
 *
 * Production capability roots must already exist (Worker does not create them).
 */
export function loadReportValidatorRuntimeConfig(
  env: NodeJS.ProcessEnv = process.env,
): ReportValidatorRuntimeConfig {
  const mode = loadRuntimeMode(env);
  const roots = resolveRequiredCapabilityRoots(
    [
      "artifacts.workspace",
      "artifacts.executor",
      "artifacts.validation",
      "artifacts.reviewer",
      "reviewer-protocol-diagnostics",
    ] as const,
    env,
    mode,
  );

  const artifacts = buildArtifactStoreAuthority({
    roots: {
      workspace: roots["artifacts.workspace"],
      executor: roots["artifacts.executor"],
      validation: roots["artifacts.validation"],
      reviewer: roots["artifacts.reviewer"],
    },
    readProducers: ARTIFACT_ROLE_MATRIX["report-validator"].readProducers,
  });

  return {
    capabilities: {
      artifacts,
      reviewerProtocolDiagnosticsRoot: roots["reviewer-protocol-diagnostics"],
    },
  };
}
