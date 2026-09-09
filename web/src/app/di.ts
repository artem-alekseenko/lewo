/**
 * Application dependency injection (T193).
 *
 * Selects the production Firebase token provider or the deterministic test adapter.
 * Callers receive the provider-neutral T186 port (FR-AUTH-011). Firebase SDK types
 * stay in `firebase_init.ts` and `firebase_auth_token_provider.ts`.
 *
 * Default composition is production (RV-SEC-010). The T188 fake is selected only
 * when the caller explicitly requests `kind: "test"` so unit, contract, and e2e
 * suites can isolate from live Firebase credential exchange (quickstart §3–§4).
 * Selection is never inferred from Vite mode, public env, query parameters, or
 * storage.
 *
 * Scope controls: no registration, sign-in, consent, age, or account-administration
 * UI. This module does not import Vue, persist tokens, or call `setPersistence`.
 */

import type { AuthTokenProvider } from "./auth/auth_token_provider";
import {
  FakeAuthTokenProvider,
  type FakeAuthTokenSession,
} from "./auth/fake_auth_token_provider";
import { FirebaseAuthTokenProvider } from "./auth/firebase_auth_token_provider";
import type { PublicAppConfig } from "./env";
import { initializeFirebase } from "./firebase_init";

export const AUTH_COMPOSITION_KINDS = ["production", "test"] as const;

export type AuthCompositionKind = (typeof AUTH_COMPOSITION_KINDS)[number];

export type ProductionAuthComposition = {
  readonly kind: "production";
  readonly config?: PublicAppConfig;
};

export type TestAuthComposition = {
  readonly kind: "test";
  readonly session?: FakeAuthTokenSession;
};

export type AuthComposition = ProductionAuthComposition | TestAuthComposition;

export type AppDependencies = {
  readonly authTokenProvider: AuthTokenProvider;
};

export function isAuthCompositionKind(
  value: unknown,
): value is AuthCompositionKind {
  return (
    typeof value === "string" &&
    (AUTH_COMPOSITION_KINDS as readonly string[]).includes(value)
  );
}

/**
 * Unsupported composition request. Unknown kinds fail closed and MUST NOT select
 * the test adapter.
 */
export class AuthCompositionError extends Error {
  constructor() {
    super("Unsupported auth token provider composition");
    this.name = "AuthCompositionError";
  }
}

export function isAuthCompositionError(
  error: unknown,
): error is AuthCompositionError {
  return error instanceof AuthCompositionError;
}

function selectAuthTokenProvider(
  composition: AuthComposition,
): AuthTokenProvider {
  if (!isAuthCompositionKind(composition.kind)) {
    throw new AuthCompositionError();
  }

  if (composition.kind === "test") {
    return new FakeAuthTokenProvider(composition.session);
  }

  const { auth } = initializeFirebase(composition.config);
  return new FirebaseAuthTokenProvider(auth);
}

/**
 * Compose application dependencies. Omitted composition selects production.
 */
export function createAppDependencies(
  composition: AuthComposition = { kind: "production" },
): AppDependencies {
  return {
    authTokenProvider: selectAuthTokenProvider(composition),
  };
}
