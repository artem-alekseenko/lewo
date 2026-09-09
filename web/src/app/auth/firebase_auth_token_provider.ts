/**
 * Firebase Authentication adapter for the T186 AuthTokenProvider port (T187).
 *
 * FR-AUTH-011: Firebase types stay in this adapter; callers use the provider-neutral port.
 * Scope controls: no registration, sign-in, consent, age, or account-administration UI.
 *
 * Reads `Auth.currentUser` and obtains an ID token via `User.getIdToken`.
 * `getValidIdToken` uses the ordinary cached/valid path (`getIdToken(false)`).
 * `refresh` forces issuance (`getIdToken(true)`).
 *
 * This adapter does not persist tokens, call `setPersistence`, or invoke Web Storage
 * or IndexedDB. Firebase Auth initialization belongs to a later composition task.
 */

import type { Auth } from "firebase/auth";
import {
  AuthTokenProviderError,
  type AuthTokenProvider,
} from "./auth_token_provider";

/**
 * Narrow Auth surface the adapter reads. Production passes Firebase `Auth`;
 * tests inject deterministic `{ currentUser }` fakes without credential exchange.
 */
export type FirebaseAuthSession = Pick<Auth, "currentUser">;

const FIREBASE_AUTHENTICATION_REQUIRED_CODES = new Set([
  "auth/no-current-user",
  "auth/user-not-found",
]);

const FIREBASE_TOKEN_EXPIRED_CODES = new Set([
  "auth/user-token-expired",
  "auth/id-token-expired",
]);

const FIREBASE_INVALID_TOKEN_CODES = new Set([
  "auth/invalid-user-token",
  "auth/invalid-id-token",
  "auth/user-disabled",
]);

function firebaseErrorCode(error: unknown): string | undefined {
  if (
    typeof error === "object" &&
    error !== null &&
    "code" in error &&
    typeof (error as { code: unknown }).code === "string"
  ) {
    return (error as { code: string }).code;
  }
  return undefined;
}

/**
 * Maps Firebase Auth failures onto the T186 closed error set.
 * Unknown or network/outage codes fail closed as `authentication_unavailable`.
 * Instances never carry issuer, subject, token plaintext, or provider payloads.
 */
export function mapFirebaseAuthError(error: unknown): AuthTokenProviderError {
  if (error instanceof AuthTokenProviderError) {
    return error;
  }

  const code = firebaseErrorCode(error);
  if (code !== undefined && FIREBASE_AUTHENTICATION_REQUIRED_CODES.has(code)) {
    return new AuthTokenProviderError("authentication_required");
  }
  if (code !== undefined && FIREBASE_TOKEN_EXPIRED_CODES.has(code)) {
    return new AuthTokenProviderError("token_expired");
  }
  if (code !== undefined && FIREBASE_INVALID_TOKEN_CODES.has(code)) {
    return new AuthTokenProviderError("invalid_token");
  }
  return new AuthTokenProviderError("authentication_unavailable");
}

export class FirebaseAuthTokenProvider implements AuthTokenProvider {
  constructor(private readonly auth: FirebaseAuthSession) {}

  getValidIdToken(): Promise<string> {
    return this.acquireIdToken(false);
  }

  refresh(): Promise<string> {
    return this.acquireIdToken(true);
  }

  private async acquireIdToken(forceRefresh: boolean): Promise<string> {
    const user = this.auth.currentUser;
    if (!user) {
      throw new AuthTokenProviderError("authentication_required");
    }

    let token: string;
    try {
      token = await user.getIdToken(forceRefresh);
    } catch (error) {
      throw mapFirebaseAuthError(error);
    }

    if (typeof token !== "string" || token.length === 0) {
      throw new AuthTokenProviderError("invalid_token");
    }

    return token;
  }
}
