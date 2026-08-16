/**
 * Shared TA026 test doubles for DevelopmentRun start/adopt freshness.
 *
 * Integration harnesses inject this so they do not require a live
 * development:runtime supervisor while still exercising the start gate and
 * Activity-side identity assert.
 */

import type { DevelopmentRuntimeFreshnessProof } from "../../src/runtime/development-runtime-freshness.js";
import {
  brandDevelopmentRuntimeIdentityDigest,
  type DevelopmentRuntimeIdentityDigest,
} from "../../src/contracts/development-runtime-identity.js";
import { LEWO_RUNTIME_IDENTITY_ENV } from "../../src/runtime/development-runtime-identity.js";
import { DEVELOPMENT_CAMPAIGN_RUNTIME_ROLES } from "../../src/runtime/development-runtime-roles.js";

export const TEST_DEVELOPMENT_RUNTIME_IDENTITY =
  brandDevelopmentRuntimeIdentityDigest(
    "development-runtime-identity/1:sha256:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc",
  );

export const TEST_DEVELOPMENT_RUNTIME_INSTANCE_ID =
  "test-runtime-instance-ta026";

export function fakeDevelopmentRuntimeFreshnessProof(
  overrides?: Partial<DevelopmentRuntimeFreshnessProof>,
): DevelopmentRuntimeFreshnessProof {
  const roles = DEVELOPMENT_CAMPAIGN_RUNTIME_ROLES.map((role) => role.role);
  return {
    ok: true,
    runtimeIdentity: TEST_DEVELOPMENT_RUNTIME_IDENTITY,
    runtimeInstanceId: TEST_DEVELOPMENT_RUNTIME_INSTANCE_ID,
    expectedRuntimeIdentity: TEST_DEVELOPMENT_RUNTIME_IDENTITY,
    repositoryKey: "lewo",
    repositoryRoot: "/tmp/lewo-test-repo",
    packageRoot: "/tmp/lewo-test-package",
    nodeVersion: "26.5.0",
    requiredRoles: roles,
    readyRoles: roles,
    supervisorPid: 4242,
    workerLiveness: "live_current",
    ...overrides,
  };
}

/** Install Worker-visible identity for Activity assert (same Node process). */
export function installTestRuntimeIdentityEnv(
  env: NodeJS.ProcessEnv = process.env,
  identity: DevelopmentRuntimeIdentityDigest = TEST_DEVELOPMENT_RUNTIME_IDENTITY,
): void {
  env[LEWO_RUNTIME_IDENTITY_ENV] = identity;
}

/** Capture current LEWO_RUNTIME_IDENTITY for later exact restore. */
export function captureTestRuntimeIdentityEnv(
  env: NodeJS.ProcessEnv = process.env,
): string | undefined {
  return env[LEWO_RUNTIME_IDENTITY_ENV];
}

/**
 * Restore LEWO_RUNTIME_IDENTITY to a previously captured value.
 * `undefined` deletes the key (exact prior absence).
 */
export function restoreTestRuntimeIdentityEnv(
  previous: string | undefined,
  env: NodeJS.ProcessEnv = process.env,
): void {
  if (previous === undefined) {
    delete env[LEWO_RUNTIME_IDENTITY_ENV];
  } else {
    env[LEWO_RUNTIME_IDENTITY_ENV] = previous;
  }
}

export function proveTestRuntimeFreshness(): DevelopmentRuntimeFreshnessProof {
  return fakeDevelopmentRuntimeFreshnessProof();
}
