/**
 * Firebase app and Auth initialization (T192).
 *
 * Uses T191 validated public configuration and the accepted `firebase` 12.16.0 SDK
 * (T023). Callers pass `config.firebase` straight to `initializeApp`.
 *
 * FR-AUTH-011: Firebase types stay in this adapter. Provider-neutral token contracts
 * stay in `auth_token_provider.ts`. T193 composes the returned `Auth` into the
 * production token provider.
 *
 * Scope controls: no registration, sign-in, consent, age, or account-administration
 * UI. This module does not import Vue, call sign-in/sign-up APIs, call
 * `setPersistence`, or persist tokens. Feature 004 selects memory-only persistence
 * from first initialization; the historical default-persistence gate is superseded.
 */

import {
  getApps,
  initializeApp,
  type FirebaseApp,
} from "firebase/app";
import { initializeAuth, inMemoryPersistence, browserPopupRedirectResolver, type Auth } from "firebase/auth";
import { readPublicEnv, type PublicAppConfig } from "./env";

const DEFAULT_APP_NAME = "[DEFAULT]";

export type FirebaseRuntime = {
  readonly app: FirebaseApp;
  readonly auth: Auth;
};

function existingDefaultApp(): FirebaseApp | undefined {
  return getApps().find((app) => app.name === DEFAULT_APP_NAME);
}

/**
 * Initialize the default Firebase app and Auth instance, or reuse them if the
 * default app already exists (Vite HMR / repeated boot).
 *
 * Missing public configuration fail-closes through {@link readPublicEnv}.
 * There is no sign-in, credential exchange, or token persistence here.
 */
export function initializeFirebase(
  config: PublicAppConfig = readPublicEnv(),
): FirebaseRuntime {
  const app = existingDefaultApp() ?? initializeApp(config.firebase);
  const auth = initializeAuth(app, {
    persistence: inMemoryPersistence,
    ...(typeof browserPopupRedirectResolver === "function"
      ? { popupRedirectResolver: browserPopupRedirectResolver } : {}),
  });
  return { app, auth };
}
