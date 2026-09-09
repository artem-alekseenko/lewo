/**
 * Provider-neutral ID-token access port (T186).
 *
 * FR-AUTH-001: protected requests attach exactly one externally issued JWT bearer.
 * FR-AUTH-011: this surface stays provider-neutral; Firebase types stay in adapters.
 * Scope controls: no registration, sign-in, consent, age, or account-administration UI.
 *
 * This module defines the port and bounded error types only. It does not persist
 * tokens, call Web Storage or IndexedDB, or implement a concrete identity provider.
 */

/** Closed client-side token-acquisition failures (FM-AUTH-001..003, ADR-0004). */
export const AUTH_TOKEN_PROVIDER_ERROR_CODES = [
  "authentication_required",
  "token_expired",
  "invalid_token",
  "authentication_unavailable",
] as const;

export type AuthTokenProviderErrorCode =
  (typeof AUTH_TOKEN_PROVIDER_ERROR_CODES)[number];

const AUTH_TOKEN_PROVIDER_ERROR_MESSAGE_IDS: {
  readonly [Code in AuthTokenProviderErrorCode]: `error.${Code}`;
} = {
  authentication_required: "error.authentication_required",
  token_expired: "error.token_expired",
  invalid_token: "error.invalid_token",
  authentication_unavailable: "error.authentication_unavailable",
};

export function isAuthTokenProviderErrorCode(
  value: unknown,
): value is AuthTokenProviderErrorCode {
  return (
    typeof value === "string" &&
    (AUTH_TOKEN_PROVIDER_ERROR_CODES as readonly string[]).includes(value)
  );
}

/**
 * Bounded token-provider failure. Message is a stable messageId only.
 * Instances MUST NOT carry issuer, subject, token plaintext, or provider payloads.
 */
export class AuthTokenProviderError extends Error {
  readonly code: AuthTokenProviderErrorCode;

  constructor(code: AuthTokenProviderErrorCode) {
    const resolved: AuthTokenProviderErrorCode = isAuthTokenProviderErrorCode(code)
      ? code
      : "authentication_unavailable";
    super(AUTH_TOKEN_PROVIDER_ERROR_MESSAGE_IDS[resolved]);
    this.name = "AuthTokenProviderError";
    this.code = resolved;
  }

  toJSON(): {
    name: string;
    code: AuthTokenProviderErrorCode;
    message: string;
  } {
    return {
      name: this.name,
      code: this.code,
      message: this.message,
    };
  }
}

export function isAuthTokenProviderError(
  error: unknown,
): error is AuthTokenProviderError {
  return error instanceof AuthTokenProviderError;
}

/**
 * Source of a currently valid ID token for protected HTTP calls.
 *
 * `getValidIdToken` returns a currently valid ID token from the existing session.
 * `refresh` forces issuance of a new ID token from the existing session.
 *
 * Both MUST fail closed with {@link AuthTokenProviderError}. They MUST NOT invent a
 * token when the session is missing, expired, invalid, or the provider is unavailable.
 */
export interface AuthTokenProvider {
  getValidIdToken(): Promise<string>;
  refresh(): Promise<string>;
}
