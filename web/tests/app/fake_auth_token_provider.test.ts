import { describe, expect, it, vi } from "vitest";
import { AuthTokenProviderError } from "@/app/auth/auth_token_provider";
import {
  FAKE_AUTH_REFRESHED_TOKEN,
  FAKE_AUTH_TOKEN,
  FakeAuthTokenProvider,
  type FakeAuthTokenSession,
} from "@/app/auth/fake_auth_token_provider";

describe("FakeAuthTokenProvider", () => {
  it("fail-closes with authentication_required when no session is configured", async () => {
    const provider = new FakeAuthTokenProvider();

    await expect(provider.getValidIdToken()).rejects.toMatchObject({
      name: "AuthTokenProviderError",
      code: "authentication_required",
      message: "error.authentication_required",
    });
    await expect(provider.refresh()).rejects.toBeInstanceOf(
      AuthTokenProviderError,
    );
  });

  it("returns deterministic tokens for getValidIdToken and refresh", async () => {
    const session: FakeAuthTokenSession = {
      kind: "valid",
      token: FAKE_AUTH_TOKEN,
      refreshedToken: FAKE_AUTH_REFRESHED_TOKEN,
    };
    const first = new FakeAuthTokenProvider(session);
    const second = new FakeAuthTokenProvider(session);

    await expect(first.getValidIdToken()).resolves.toBe(FAKE_AUTH_TOKEN);
    await expect(first.getValidIdToken()).resolves.toBe(FAKE_AUTH_TOKEN);
    await expect(first.refresh()).resolves.toBe(FAKE_AUTH_REFRESHED_TOKEN);
    await expect(first.refresh()).resolves.toBe(FAKE_AUTH_REFRESHED_TOKEN);

    await expect(second.getValidIdToken()).resolves.toBe(
      await first.getValidIdToken(),
    );
    await expect(second.refresh()).resolves.toBe(await first.refresh());
  });

  it("uses the current token for refresh when no refreshedToken is configured", async () => {
    const provider = new FakeAuthTokenProvider({
      kind: "valid",
      token: FAKE_AUTH_TOKEN,
    });

    await expect(provider.refresh()).resolves.toBe(FAKE_AUTH_TOKEN);
  });

  it("distinguishes expired, invalid, and unavailable token-acquisition failures", async () => {
    await expect(
      new FakeAuthTokenProvider({ kind: "expired" }).getValidIdToken(),
    ).rejects.toMatchObject({
      code: "token_expired",
      message: "error.token_expired",
    });
    await expect(
      new FakeAuthTokenProvider({ kind: "invalid" }).refresh(),
    ).rejects.toMatchObject({
      code: "invalid_token",
      message: "error.invalid_token",
    });
    await expect(
      new FakeAuthTokenProvider({ kind: "unavailable" }).getValidIdToken(),
    ).rejects.toMatchObject({
      code: "authentication_unavailable",
      message: "error.authentication_unavailable",
    });
  });

  it("fail-closes unknown session kinds instead of resolving undefined", async () => {
    const provider = new FakeAuthTokenProvider();
    provider.setSession({
      kind: "not-a-recognized-session",
    } as unknown as FakeAuthTokenSession);

    await expect(provider.getValidIdToken()).rejects.toMatchObject({
      name: "AuthTokenProviderError",
      code: "authentication_unavailable",
      message: "error.authentication_unavailable",
    });
    await expect(provider.refresh()).rejects.toBeInstanceOf(
      AuthTokenProviderError,
    );
  });

  it("fail-closes empty tokens instead of inventing a substitute", async () => {
    const emptyCurrent = new FakeAuthTokenProvider({
      kind: "valid",
      token: "",
    });
    await expect(emptyCurrent.getValidIdToken()).rejects.toMatchObject({
      code: "invalid_token",
    });

    const emptyRefresh = new FakeAuthTokenProvider({
      kind: "valid",
      token: FAKE_AUTH_TOKEN,
      refreshedToken: "",
    });
    await expect(emptyRefresh.refresh()).rejects.toMatchObject({
      code: "invalid_token",
    });
    await expect(emptyRefresh.getValidIdToken()).resolves.toBe(FAKE_AUTH_TOKEN);
  });

  it("replaces the in-memory session without persisting tokens", async () => {
    const provider = new FakeAuthTokenProvider({ kind: "absent" });
    await expect(provider.getValidIdToken()).rejects.toMatchObject({
      code: "authentication_required",
    });

    provider.setSession({
      kind: "valid",
      token: FAKE_AUTH_TOKEN,
      refreshedToken: FAKE_AUTH_REFRESHED_TOKEN,
    });
    await expect(provider.getValidIdToken()).resolves.toBe(FAKE_AUTH_TOKEN);
    await expect(provider.refresh()).resolves.toBe(FAKE_AUTH_REFRESHED_TOKEN);

    provider.setSession({ kind: "expired" });
    await expect(provider.getValidIdToken()).rejects.toMatchObject({
      code: "token_expired",
    });
  });

  it("does not expose issuer, subject, or token plaintext on error objects", async () => {
    const provider = new FakeAuthTokenProvider({
      kind: "valid",
      token: "secret-fixture-token",
    });
    provider.setSession({ kind: "invalid" });

    const error = await provider.getValidIdToken().catch((caught: unknown) => caught);
    expect(error).toBeInstanceOf(AuthTokenProviderError);
    const serialized = JSON.stringify(error);

    expect(JSON.parse(serialized)).toEqual({
      name: "AuthTokenProviderError",
      code: "invalid_token",
      message: "error.invalid_token",
    });
    expect(serialized).not.toMatch(/secret-fixture-token/);
    expect(serialized).not.toMatch(/issuer/i);
    expect(serialized).not.toMatch(/subject/i);
  });

  it("does not call persistence or storage APIs", async () => {
    const localStorageSetItem = vi.spyOn(localStorage, "setItem");
    const sessionStorageSetItem = vi.spyOn(sessionStorage, "setItem");
    const indexedDbOpen = vi.fn(() => {
      throw new Error("indexedDB.open must not be called by the fake adapter");
    });
    const indexedDbDeleteDatabase = vi.fn(() => {
      throw new Error(
        "indexedDB.deleteDatabase must not be called by the fake adapter",
      );
    });

    Object.defineProperty(globalThis, "indexedDB", {
      configurable: true,
      value: {
        open: indexedDbOpen,
        deleteDatabase: indexedDbDeleteDatabase,
      },
    });

    const provider = new FakeAuthTokenProvider({
      kind: "valid",
      token: FAKE_AUTH_TOKEN,
      refreshedToken: FAKE_AUTH_REFRESHED_TOKEN,
    });
    await expect(provider.getValidIdToken()).resolves.toBe(FAKE_AUTH_TOKEN);
    await expect(provider.refresh()).resolves.toBe(FAKE_AUTH_REFRESHED_TOKEN);
    provider.setSession({ kind: "absent" });
    await expect(provider.getValidIdToken()).rejects.toBeInstanceOf(
      AuthTokenProviderError,
    );

    expect(localStorageSetItem).not.toHaveBeenCalled();
    expect(sessionStorageSetItem).not.toHaveBeenCalled();
    expect(indexedDbOpen).not.toHaveBeenCalled();
    expect(indexedDbDeleteDatabase).not.toHaveBeenCalled();
  });
});
