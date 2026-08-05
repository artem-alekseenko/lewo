import fs from "node:fs";
import path from "node:path";
import {
  failBoundary,
  isOrchestrationBoundaryError,
} from "../storage/errors.js";
import { assertSafeStorageDirectory } from "../storage/safe-path.js";

export interface ReportValidatorRuntimeConfig {
  storageRoot: string;
}

/**
 * Fail-closed report-validator runtime configuration.
 *
 * Artifact-read only: no workspace/repo/snapshot mounts, no model providers,
 * no Git credentials. Env: LEWO_STORAGE_ROOT.
 *
 * Does not create the storage root — the namespace must already exist.
 */
export function loadReportValidatorRuntimeConfig(
  env: NodeJS.ProcessEnv = process.env,
): ReportValidatorRuntimeConfig {
  const storageRootRaw = env.LEWO_STORAGE_ROOT?.trim();
  if (!storageRootRaw || !path.isAbsolute(storageRootRaw)) {
    failBoundary(
      "orchestration_invariant_failed",
      "LEWO_STORAGE_ROOT must be an absolute path",
    );
  }
  let storageRoot: string;
  try {
    const st = fs.lstatSync(storageRootRaw);
    if (st.isSymbolicLink() || !st.isDirectory()) {
      failBoundary(
        "orchestration_invariant_failed",
        "LEWO_STORAGE_ROOT must be an existing directory",
      );
    }
    storageRoot = fs.realpathSync(storageRootRaw);
  } catch (error) {
    if (isOrchestrationBoundaryError(error)) {
      throw error;
    }
    failBoundary(
      "orchestration_invariant_failed",
      "LEWO_STORAGE_ROOT must exist; report-validator does not create storage",
    );
  }
  assertSafeStorageDirectory(storageRoot);
  return { storageRoot };
}
