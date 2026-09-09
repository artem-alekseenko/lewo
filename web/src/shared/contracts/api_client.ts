/**
 * Authenticated HTTP client (T189).
 *
 * FR-AUTH-001: every protected request attaches exactly one externally issued JWT
 * bearer from the T186 auth port. FR-SEC-002 caps that JWT at 16 KiB.
 * FR-OFF-006: token-acquisition failure (including expiry) fails closed before
 * fetch so synchronization stays paused until a valid token is available.
 * ADR-0005: this client does not persist tokens (or any credential) in IndexedDB,
 * Web Storage, the Cache API, or a service worker.
 * Plan / ADR-0006: the web shell and API are same-origin. This client refuses any
 * destination that is not the configured or current application origin before it
 * acquires a token or calls fetch.
 *
 * Endpoint-specific request/response parsing belongs to later feature clients
 * (profile, screen resolve, events). This module is the shared transport.
 */

import {
  AuthTokenProviderError,
  isAuthTokenProviderError,
  type AuthTokenProvider,
} from "@/app/auth/auth_token_provider";

/** Maximum JWT bearer bytes (FR-SEC-002). Matches the server 16 KiB ceiling. */
export const MAX_BEARER_TOKEN_BYTES = 16 * 1024;

const encoder = new TextEncoder();

const HTTP_PROTOCOLS = new Set(["http:", "https:"]);

/** Closed destination failures. Distinct from token-acquisition errors. */
export const AUTHENTICATED_API_CLIENT_ERROR_CODES = [
  "cross_origin_request",
  "invalid_request_origin",
] as const;

export type AuthenticatedApiClientErrorCode =
  (typeof AUTHENTICATED_API_CLIENT_ERROR_CODES)[number];

const AUTHENTICATED_API_CLIENT_ERROR_MESSAGE_IDS: {
  readonly [Code in AuthenticatedApiClientErrorCode]: `error.${Code}`;
} = {
  cross_origin_request: "error.cross_origin_request",
  invalid_request_origin: "error.invalid_request_origin",
};

function isAuthenticatedApiClientErrorCode(
  value: unknown,
): value is AuthenticatedApiClientErrorCode {
  return (
    typeof value === "string" &&
    (AUTHENTICATED_API_CLIENT_ERROR_CODES as readonly string[]).includes(value)
  );
}

/**
 * Bounded same-origin transport failure. Message is a stable messageId only.
 * Instances MUST NOT carry destinations, tokens, or caller URLs.
 */
export class AuthenticatedApiClientError extends Error {
  readonly code: AuthenticatedApiClientErrorCode;

  constructor(code: AuthenticatedApiClientErrorCode) {
    const resolved: AuthenticatedApiClientErrorCode =
      isAuthenticatedApiClientErrorCode(code) ? code : "invalid_request_origin";
    super(AUTHENTICATED_API_CLIENT_ERROR_MESSAGE_IDS[resolved]);
    this.name = "AuthenticatedApiClientError";
    this.code = resolved;
  }

  toJSON(): {
    name: string;
    code: AuthenticatedApiClientErrorCode;
    message: string;
  } {
    return {
      name: this.name,
      code: this.code,
      message: this.message,
    };
  }
}

/**
 * Request init for protected calls. `cache` and `redirect` are owned by this
 * client so authenticated responses are never HTTP-cached and the bearer is
 * never forwarded across a redirect.
 */
export type AuthenticatedRequestInit = Omit<
  RequestInit,
  "cache" | "redirect" | "headers"
> & {
  headers?: HeadersInit;
};

export type AuthenticatedApiClientOptions = {
  auth: AuthTokenProvider;
  fetch?: typeof globalThis.fetch;
  /**
   * Canonical application origin (`https://host[:port]`). Defaults to the
   * current browsing-context origin. Tokens are attached only to this origin.
   */
  origin?: string;
};

function acquireFailedClosed(error: unknown): AuthTokenProviderError {
  if (isAuthTokenProviderError(error)) {
    return error;
  }
  return new AuthTokenProviderError("authentication_unavailable");
}

function isAttachableBearerToken(token: string): boolean {
  if (token.length === 0) {
    return false;
  }
  const bytes = encoder.encode(token);
  if (bytes.byteLength > MAX_BEARER_TOKEN_BYTES) {
    return false;
  }
  for (const byte of bytes) {
    // ASCII control, DEL, whitespace, or comma (comma would be a second credential).
    if (byte <= 0x20 || byte === 0x7f || byte === 0x2c) {
      return false;
    }
  }
  return true;
}

function headersWithSingleBearer(
  headersInit: HeadersInit | undefined,
  token: string,
): Headers {
  const headers = new Headers(headersInit);
  headers.delete("Authorization");
  headers.set("Authorization", `Bearer ${token}`);
  return headers;
}

function containsAsciiControlOrWhitespace(value: string): boolean {
  for (let index = 0; index < value.length; index += 1) {
    const code = value.charCodeAt(index);
    if (code <= 0x20 || code === 0x7f) {
      return true;
    }
  }
  return false;
}

function invalidRequestOrigin(): AuthenticatedApiClientError {
  return new AuthenticatedApiClientError("invalid_request_origin");
}

function readCurrentApplicationOrigin(): string {
  const origin = globalThis.location?.origin;
  if (typeof origin !== "string" || origin.length === 0 || origin === "null") {
    throw invalidRequestOrigin();
  }
  return origin;
}

function canonicalizeApplicationOrigin(value: string): string {
  if (value.length === 0 || containsAsciiControlOrWhitespace(value)) {
    throw invalidRequestOrigin();
  }

  let url: URL;
  try {
    url = new URL(value);
  } catch {
    throw invalidRequestOrigin();
  }

  if (!HTTP_PROTOCOLS.has(url.protocol) || url.origin === "null") {
    throw invalidRequestOrigin();
  }
  if (
    url.username !== "" ||
    url.password !== "" ||
    url.search !== "" ||
    url.hash !== "" ||
    (url.pathname !== "" && url.pathname !== "/")
  ) {
    throw invalidRequestOrigin();
  }
  return url.origin;
}

function resolveSameOriginUrl(input: string | URL, applicationOrigin: string): URL {
  if (typeof input === "string") {
    if (input.length === 0 || containsAsciiControlOrWhitespace(input)) {
      throw invalidRequestOrigin();
    }
  }

  let resolved: URL;
  try {
    resolved =
      typeof input === "string"
        ? new URL(input, applicationOrigin)
        : new URL(input.href);
  } catch {
    throw invalidRequestOrigin();
  }

  if (!HTTP_PROTOCOLS.has(resolved.protocol) || resolved.origin === "null") {
    throw invalidRequestOrigin();
  }
  if (resolved.username !== "" || resolved.password !== "") {
    throw invalidRequestOrigin();
  }
  if (resolved.origin !== applicationOrigin) {
    throw new AuthenticatedApiClientError("cross_origin_request");
  }
  return resolved;
}

/**
 * Same-origin authenticated fetch that attaches one bearer from {@link AuthTokenProvider}.
 *
 * Tokens are held only for the in-flight request. The client does not cache,
 * log, or persist them. Destination origin is validated before token acquisition.
 */
export class AuthenticatedApiClient {
  private readonly auth: AuthTokenProvider;
  private readonly fetchImpl: typeof globalThis.fetch;
  private readonly origin: string;

  constructor(options: AuthenticatedApiClientOptions) {
    this.auth = options.auth;
    this.fetchImpl = options.fetch ?? globalThis.fetch.bind(globalThis);
    this.origin = canonicalizeApplicationOrigin(
      options.origin ?? readCurrentApplicationOrigin(),
    );
  }

  async request(
    input: string | URL,
    init: AuthenticatedRequestInit = {},
  ): Promise<Response> {
    const url = resolveSameOriginUrl(input, this.origin);
    const token = await this.readAttachableBearerToken();
    const { headers: callerHeaders, ...rest } = init;
    return this.fetchImpl(url, {
      ...rest,
      headers: headersWithSingleBearer(callerHeaders, token),
      cache: "no-store",
      redirect: "error",
    });
  }

  private async readAttachableBearerToken(): Promise<string> {
    let token: string;
    try {
      token = await this.auth.getValidIdToken();
    } catch (error) {
      throw acquireFailedClosed(error);
    }

    if (typeof token !== "string" || !isAttachableBearerToken(token)) {
      throw new AuthTokenProviderError("invalid_token");
    }
    return token;
  }
}
