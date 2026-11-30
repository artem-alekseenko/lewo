/**
 * Firebase app and tab-scoped Auth initialization (feature 010).
 *
 * `initializeAuth` selects `browserSessionPersistence` for Firebase-managed
 * session state. Popup operations pass a resolver at the call site.
 *
 * FR-AUTH-011: Firebase types stay in this adapter. The provider-neutral
 * token port stays in `auth_token_provider.ts`.
 */

import {
  getApps,
  initializeApp,
  type FirebaseApp,
} from "firebase/app";
import {
  browserSessionPersistence,
  initializeAuth,
  type Auth,
} from "firebase/auth";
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
 * Initialize or reuse the default Firebase app and tab-scoped Auth instance.
 * Missing public configuration fail-closes through {@link readPublicEnv}.
 */
export function initializeFirebase(
  config: PublicAppConfig = readPublicEnv(),
): FirebaseRuntime {
  const app = existingDefaultApp() ?? initializeApp(config.firebase);
  const auth = initializeAuth(app, {
    persistence: browserSessionPersistence,
  });
  return { app, auth };
}
