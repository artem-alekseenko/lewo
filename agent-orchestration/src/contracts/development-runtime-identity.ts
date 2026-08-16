/**
 * Workflow-safe development runtime identity digest contract (TA026).
 *
 * Pure wire grammar — no node:fs, no node:crypto. Safe inside Temporal
 * Workflow bundles and shared by Node runtime / decode / capacity modules.
 *
 * Canonical form:
 *   development-runtime-identity/1:sha256:<64 lowercase hex>
 */

export const DEVELOPMENT_RUNTIME_IDENTITY_SCHEMA =
  "development-runtime-identity/1" as const;

/** Exact wire length of a canonical digest (`schema:sha256:` + 64 hex). */
export const DEVELOPMENT_RUNTIME_IDENTITY_DIGEST_CHARS =
  `${DEVELOPMENT_RUNTIME_IDENTITY_SCHEMA}:sha256:`.length + 64;

/**
 * Canonical lowercase hex digest pattern (schema version pinned in the prefix).
 * Length is exactly {@link DEVELOPMENT_RUNTIME_IDENTITY_DIGEST_CHARS}.
 */
export const DEVELOPMENT_RUNTIME_IDENTITY_DIGEST_PATTERN =
  /^development-runtime-identity\/1:sha256:[0-9a-f]{64}$/;

/**
 * Branded runtime identity digest. Construction only via validators / Node
 * identity computation — never cast arbitrary strings at trusted boundaries.
 */
export type DevelopmentRuntimeIdentityDigest =
  `${typeof DEVELOPMENT_RUNTIME_IDENTITY_SCHEMA}:sha256:${string}` & {
    readonly __developmentRuntimeIdentityDigest: unique symbol;
  };

export function isDevelopmentRuntimeIdentityDigest(
  value: unknown,
): value is DevelopmentRuntimeIdentityDigest {
  return (
    typeof value === "string" &&
    value.length === DEVELOPMENT_RUNTIME_IDENTITY_DIGEST_CHARS &&
    DEVELOPMENT_RUNTIME_IDENTITY_DIGEST_PATTERN.test(value)
  );
}

/**
 * Brand a proven digest string. Caller must already validate (or have just
 * computed) a canonical value — used by the Node identity hasher.
 */
export function brandDevelopmentRuntimeIdentityDigest(
  value: string,
): DevelopmentRuntimeIdentityDigest {
  if (!isDevelopmentRuntimeIdentityDigest(value)) {
    throw new Error(
      "development runtime identity digest is not canonical wire form",
    );
  }
  return value;
}
