/**
 * Firebase app and memory-only Auth initialization.
 *
 * FR-011 / research Web: `initializeAuth` selects `inMemoryPersistence` on
 * first initialization. This module does not install a popup/redirect
 * resolver, so startup does not restore a redirect credential from session
 * storage. Popup operations pass a resolver at the call site.
 *
 * FR-AUTH-011: Firebase types stay in this adapter. The provider-neutral
 * token port stays in `auth_token_provider.ts`.
 *
 * No registration UI, no `setPersistence`, and no IndexedDB or local
 * persistence. Missing public configuration fail-closes through
 * {@link readPublicEnv}. A later call reuses the default app. A different
 * persistence does not fall back to `getAuth` platform defaults.
 */

import {
  getApps,
  initializeApp,
  type FirebaseApp,
} from "firebase/app";
import { initializeAuth, inMemoryPersistence, type Auth } from "firebase/auth";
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
 * Initialize the default Firebase app and a memory-only Auth instance.
 * Missing public configuration fail-closes through {@link readPublicEnv}.
 * There is no sign-in, credential exchange, or token persistence here.
 */
export function initializeFirebase(
  config: PublicAppConfig = readPublicEnv(),
): FirebaseRuntime {
  const app = existingDefaultApp() ?? initializeApp(config.firebase);
  const auth = initializeAuth(app, {
    persistence: inMemoryPersistence,
  });
  return { app, auth };
}
