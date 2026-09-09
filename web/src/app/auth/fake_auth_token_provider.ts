/**
 * Deterministic AuthTokenProvider test double (T188).
 *
 * Isolation seam for unit, contract, and e2e tests so they do not perform live
 * Firebase credential exchange (quickstart §3–§4). Tokens are caller-supplied
 * synthetic strings; this module does not sign JWTs, call Firebase, persist
 * tokens, or touch Web Storage / IndexedDB.
 *
 * Production composition MUST NOT select this adapter (RV-SEC-010). T193 wires
 * the production Firebase adapter versus this test double.
 */

import {
  AuthTokenProviderError,
  type AuthTokenProvider,
} from "./auth_token_provider";

/** In-memory session the fake resolves. Missing/unsafe kinds fail closed. */
export type FakeAuthTokenSession =
  | { readonly kind: "absent" }
  | { readonly kind: "expired" }
  | { readonly kind: "invalid" }
  | { readonly kind: "unavailable" }
  | {
      readonly kind: "valid";
      readonly token: string;
      readonly refreshedToken?: string;
    };

/** Default synthetic token for tests that do not inject a backend fixture JWT. */
export const FAKE_AUTH_TOKEN = "fake-id-token";

/** Default synthetic refresh result, distinct from {@link FAKE_AUTH_TOKEN}. */
export const FAKE_AUTH_REFRESHED_TOKEN = "fake-id-token-refreshed";

/**
 * Configurable, deterministic {@link AuthTokenProvider} for tests.
 *
 * Default construction is fail-closed (`absent` → `authentication_required`).
 * {@link setSession} replaces the in-memory session only; it does not persist.
 */
export class FakeAuthTokenProvider implements AuthTokenProvider {
  constructor(private session: FakeAuthTokenSession = { kind: "absent" }) {}

  setSession(session: FakeAuthTokenSession): void {
    this.session = session;
  }

  getValidIdToken(): Promise<string> {
    return this.acquire(false);
  }

  refresh(): Promise<string> {
    return this.acquire(true);
  }

  private async acquire(forceRefresh: boolean): Promise<string> {
    const session = this.session;
    switch (session.kind) {
      case "absent":
        throw new AuthTokenProviderError("authentication_required");
      case "expired":
        throw new AuthTokenProviderError("token_expired");
      case "invalid":
        throw new AuthTokenProviderError("invalid_token");
      case "unavailable":
        throw new AuthTokenProviderError("authentication_unavailable");
      case "valid": {
        const token = forceRefresh
          ? (session.refreshedToken ?? session.token)
          : session.token;
        if (typeof token !== "string" || token.length === 0) {
          throw new AuthTokenProviderError("invalid_token");
        }
        return token;
      }
      default: {
        const unexpected: never = session;
        void unexpected;
        throw new AuthTokenProviderError("authentication_unavailable");
      }
    }
  }
}
