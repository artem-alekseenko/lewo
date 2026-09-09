import { describe, expect, it, vi } from "vitest";
import {
  AUTH_TOKEN_PROVIDER_ERROR_CODES,
  AuthTokenProviderError,
  isAuthTokenProviderError,
  isAuthTokenProviderErrorCode,
  type AuthTokenProvider,
} from "@/app/auth/auth_token_provider";

type StubSession =
  | { kind: "absent" }
  | { kind: "expired" }
  | { kind: "invalid" }
  | { kind: "unavailable" }
  | { kind: "valid"; token: string };

function stubProvider(session: StubSession): AuthTokenProvider {
  const resolve = async (): Promise<string> => {
    switch (session.kind) {
      case "absent":
        throw new AuthTokenProviderError("authentication_required");
      case "expired":
        throw new AuthTokenProviderError("token_expired");
      case "invalid":
        throw new AuthTokenProviderError("invalid_token");
      case "unavailable":
        throw new AuthTokenProviderError("authentication_unavailable");
      case "valid":
        return session.token;
    }
  };
  return {
    getValidIdToken: resolve,
    refresh: resolve,
  };
}

describe("auth_token_provider port", () => {
  it("exposes getValidIdToken and refresh as distinct port methods", async () => {
    const provider: AuthTokenProvider = stubProvider({
      kind: "valid",
      token: "stub-id-token",
    });

    expect(typeof provider.getValidIdToken).toBe("function");
    expect(typeof provider.refresh).toBe("function");
    await expect(provider.getValidIdToken()).resolves.toBe("stub-id-token");
    await expect(provider.refresh()).resolves.toBe("stub-id-token");
  });

  it("uses a closed provider-neutral error-code set without Firebase auth/ prefixes", () => {
    expect([...AUTH_TOKEN_PROVIDER_ERROR_CODES]).toEqual([
      "authentication_required",
      "token_expired",
      "invalid_token",
      "authentication_unavailable",
    ]);

    for (const code of AUTH_TOKEN_PROVIDER_ERROR_CODES) {
      expect(isAuthTokenProviderErrorCode(code)).toBe(true);
      expect(code.startsWith("auth/")).toBe(false);
    }

    expect(isAuthTokenProviderErrorCode("auth/no-current-user")).toBe(false);
    expect(isAuthTokenProviderErrorCode("auth/user-token-expired")).toBe(false);
    expect(isAuthTokenProviderErrorCode("auth/network-request-failed")).toBe(
      false,
    );
    expect(isAuthTokenProviderErrorCode("auth/unknown")).toBe(false);
  });

  it("fail-closes unknown error codes to authentication_unavailable", () => {
    const error = new AuthTokenProviderError(
      "auth/no-current-user" as unknown as "authentication_required",
    );
    expect(error.code).toBe("authentication_unavailable");
    expect(error.message).toBe("error.authentication_unavailable");
    expect(isAuthTokenProviderError(error)).toBe(true);
  });

  it("does not expose issuer, subject, or token plaintext on error objects", () => {
    const error = new AuthTokenProviderError("authentication_required");
    const serialized = JSON.stringify(error);
    const parsed = JSON.parse(serialized) as Record<string, unknown>;

    expect(parsed).toEqual({
      name: "AuthTokenProviderError",
      code: "authentication_required",
      message: "error.authentication_required",
    });
    expect(serialized).not.toMatch(/issuer/i);
    expect(serialized).not.toMatch(/subject/i);
    expect(serialized).not.toMatch(/uid/i);
    expect("issuer" in error).toBe(false);
    expect("subject" in error).toBe(false);
    expect("token" in error).toBe(false);
  });

  it("fail-closes when no session exists instead of inventing a token", async () => {
    const provider = stubProvider({ kind: "absent" });

    await expect(provider.getValidIdToken()).rejects.toMatchObject({
      name: "AuthTokenProviderError",
      code: "authentication_required",
      message: "error.authentication_required",
    });
    await expect(provider.refresh()).rejects.toBeInstanceOf(
      AuthTokenProviderError,
    );
  });

  it("distinguishes expired, invalid, and unavailable token-acquisition failures", async () => {
    await expect(
      stubProvider({ kind: "expired" }).getValidIdToken(),
    ).rejects.toMatchObject({ code: "token_expired" });
    await expect(
      stubProvider({ kind: "invalid" }).refresh(),
    ).rejects.toMatchObject({ code: "invalid_token" });
    await expect(
      stubProvider({ kind: "unavailable" }).getValidIdToken(),
    ).rejects.toMatchObject({ code: "authentication_unavailable" });
  });

  it("does not call persistence or storage APIs when the port module is used", async () => {
    const localStorageSetItem = vi.spyOn(localStorage, "setItem");
    const sessionStorageSetItem = vi.spyOn(sessionStorage, "setItem");
    const indexedDbOpen = vi.fn(() => {
      throw new Error("indexedDB.open must not be called by the port");
    });
    const indexedDbDeleteDatabase = vi.fn(() => {
      throw new Error("indexedDB.deleteDatabase must not be called by the port");
    });

    Object.defineProperty(globalThis, "indexedDB", {
      configurable: true,
      value: {
        open: indexedDbOpen,
        deleteDatabase: indexedDbDeleteDatabase,
      },
    });

    const provider = stubProvider({ kind: "valid", token: "stub-id-token" });
    await expect(provider.getValidIdToken()).resolves.toBe("stub-id-token");
    await expect(provider.refresh()).resolves.toBe("stub-id-token");

    expect(localStorageSetItem).not.toHaveBeenCalled();
    expect(sessionStorageSetItem).not.toHaveBeenCalled();
    expect(indexedDbOpen).not.toHaveBeenCalled();
    expect(indexedDbDeleteDatabase).not.toHaveBeenCalled();
  });
});
