/**
 * Runtime public-environment validation (T191).
 *
 * Vite inlines `VITE_*` values into the client bundle (ADR-0006 hashed Vue assets).
 * This module fail-closes when required public configuration is missing or blank so
 * Firebase app initialization (T192) cannot start with an incomplete client config.
 *
 * FR-AUTH-011: this module does not import Firebase SDK types or the token-provider
 * port. Callers receive a plain typed object; provider-neutral auth contracts stay
 * in `auth_token_provider.ts`.
 *
 * Diagnostics name missing keys only. They MUST NOT include configuration values.
 */

/** Vite-exposed public keys required to initialize the selected Firebase web app. */
export const REQUIRED_PUBLIC_ENV_KEYS = [
  "VITE_FIREBASE_API_KEY",
  "VITE_FIREBASE_AUTH_DOMAIN",
  "VITE_FIREBASE_PROJECT_ID",
  "VITE_FIREBASE_APP_ID",
] as const;

export type RequiredPublicEnvKey = (typeof REQUIRED_PUBLIC_ENV_KEYS)[number];

export type PublicEnvSource = {
  readonly [key: string]: string | boolean | undefined;
};

/**
 * Validated public client configuration. Field names match Firebase web options
 * so T192 can pass `firebase` to `initializeApp` without this module importing
 * the SDK.
 */
export type PublicAppConfig = {
  readonly firebase: {
    readonly apiKey: string;
    readonly authDomain: string;
    readonly projectId: string;
    readonly appId: string;
  };
};

export class PublicEnvError extends Error {
  readonly missingKeys: readonly RequiredPublicEnvKey[];

  constructor(missingKeys: readonly RequiredPublicEnvKey[]) {
    super(
      `Missing required public configuration: ${missingKeys.join(", ")}`,
    );
    this.name = "PublicEnvError";
    this.missingKeys = missingKeys;
  }
}

export function isPublicEnvError(error: unknown): error is PublicEnvError {
  return error instanceof PublicEnvError;
}

function readRequiredString(
  source: PublicEnvSource,
  key: RequiredPublicEnvKey,
): string | undefined {
  const raw = source[key];
  if (typeof raw !== "string") {
    return undefined;
  }
  const value = raw.trim();
  return value.length > 0 ? value : undefined;
}

function vitePublicEnvSource(): PublicEnvSource {
  // Static `import.meta.env.VITE_*` access so Vite can inline values at build time.
  // Dynamic `import.meta.env[key]` is not replaced in production bundles.
  return {
    VITE_FIREBASE_API_KEY: import.meta.env.VITE_FIREBASE_API_KEY,
    VITE_FIREBASE_AUTH_DOMAIN: import.meta.env.VITE_FIREBASE_AUTH_DOMAIN,
    VITE_FIREBASE_PROJECT_ID: import.meta.env.VITE_FIREBASE_PROJECT_ID,
    VITE_FIREBASE_APP_ID: import.meta.env.VITE_FIREBASE_APP_ID,
  };
}

/**
 * Validate required public configuration and return a typed snapshot.
 * Missing, non-string, or whitespace-only values fail closed together.
 */
export function readPublicEnv(
  source: PublicEnvSource = vitePublicEnvSource(),
): PublicAppConfig {
  const missingKeys: RequiredPublicEnvKey[] = [];
  const present = {} as Record<RequiredPublicEnvKey, string>;

  for (const key of REQUIRED_PUBLIC_ENV_KEYS) {
    const value = readRequiredString(source, key);
    if (value === undefined) {
      missingKeys.push(key);
    } else {
      present[key] = value;
    }
  }

  if (missingKeys.length > 0) {
    throw new PublicEnvError(missingKeys);
  }

  return {
    firebase: {
      apiKey: present.VITE_FIREBASE_API_KEY,
      authDomain: present.VITE_FIREBASE_AUTH_DOMAIN,
      projectId: present.VITE_FIREBASE_PROJECT_ID,
      appId: present.VITE_FIREBASE_APP_ID,
    },
  };
}
