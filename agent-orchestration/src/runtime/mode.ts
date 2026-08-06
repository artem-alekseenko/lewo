import { failBoundary } from "../storage/errors.js";

/**
 * Explicit Worker/operator runtime mode (TA013.1).
 *
 * Production is NEVER inferred from a non-loopback Temporal address.
 * `TEMPORAL_ALLOW_NON_LOOPBACK=1` is NOT production security authority.
 */
export type LewoRuntimeMode = "development" | "production";

export const DEFAULT_RUNTIME_MODE: LewoRuntimeMode = "development";

/**
 * Load `LEWO_RUNTIME_MODE`. Default: development (local TA003–TA012 flow).
 */
export function loadRuntimeMode(
  env: NodeJS.ProcessEnv = process.env,
): LewoRuntimeMode {
  const raw = env.LEWO_RUNTIME_MODE?.trim();
  if (raw === undefined || raw.length === 0) {
    return DEFAULT_RUNTIME_MODE;
  }
  if (raw === "development" || raw === "production") {
    return raw;
  }
  failBoundary(
    "orchestration_invariant_failed",
    "LEWO_RUNTIME_MODE must be development or production",
  );
}

export function isProductionMode(mode: LewoRuntimeMode): boolean {
  return mode === "production";
}
