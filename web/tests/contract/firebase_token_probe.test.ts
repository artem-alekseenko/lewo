/**
 * Firebase web SDK ID-token acquisition probe (T022), retained and bound to the
 * T187 production adapter.
 *
 * Proves:
 * - the selected Firebase API supports current-user token acquisition and refresh;
 * - FirebaseAuthTokenProvider does not call setPersistence;
 * - the adapter does not directly invoke Web Storage or IndexedDB APIs.
 *
 * Firebase SDK default authentication persistence is outside this gate.
 * Live Firebase credential exchange is not required; deterministic fake User objects
 * cover token acquisition, refresh, and error mapping.
 */

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { deleteApp, initializeApp, type FirebaseApp } from "firebase/app";
import type { User } from "firebase/auth";
import { AuthTokenProviderError } from "@/app/auth/auth_token_provider";
import {
  FirebaseAuthTokenProvider,
  mapFirebaseAuthError,
} from "@/app/auth/firebase_auth_token_provider";

const CANDIDATE_FIREBASE = "12.16.0";
const PROBE_TOKEN = "probe-id-token";
const PROBE_TOKEN_REFRESHED = "probe-id-token-refreshed";

const { setPersistenceMock } = vi.hoisted(() => ({
  setPersistenceMock: vi.fn(),
}));

vi.mock("firebase/auth", async (importOriginal) => {
  const actual = await importOriginal<typeof import("firebase/auth")>();
  return {
    ...actual,
    setPersistence: (...args: Parameters<typeof actual.setPersistence>) =>
      setPersistenceMock(...args),
  };
});

import { getAuth, setPersistence } from "firebase/auth";

function fakeUser(overrides: {
  getIdToken?: User["getIdToken"];
} = {}): User {
  return {
    uid: "probe-uid",
    getIdToken: overrides.getIdToken ?? vi.fn(async () => PROBE_TOKEN),
  } as unknown as User;
}

function providerFor(user: User | null): FirebaseAuthTokenProvider {
  return new FirebaseAuthTokenProvider({ currentUser: user });
}

describe(`firebase_token_probe (firebase@${CANDIDATE_FIREBASE})`, () => {
  let app: FirebaseApp | undefined;

  beforeEach(() => {
    setPersistenceMock.mockClear();
    setPersistenceMock.mockImplementation(async () => undefined);
  });

  afterEach(async () => {
    if (app) {
      await deleteApp(app);
      app = undefined;
    }
    vi.restoreAllMocks();
  });

  it("initializes Firebase Auth SDK surface with an absent authenticated session", async () => {
    expect(typeof setPersistence).toBe("function");

    app = initializeApp(
      {
        apiKey: "probe-api-key",
        authDomain: "probe.firebaseapp.com",
        projectId: "lewo-probe",
        appId: "1:000000000000:web:probe",
      },
      `probe-sdk-${Date.now()}`,
    );
    const auth = getAuth(app);
    expect(auth.currentUser).toBeNull();

    const provider = new FirebaseAuthTokenProvider(auth);
    await expect(provider.getValidIdToken()).rejects.toMatchObject({
      name: "AuthTokenProviderError",
      code: "authentication_required",
      message: "error.authentication_required",
    });
    await expect(provider.refresh()).rejects.toBeInstanceOf(
      AuthTokenProviderError,
    );
  });

  it("acquires an ID token from the current authenticated user", async () => {
    const user = fakeUser();
    await expect(providerFor(user).getValidIdToken()).resolves.toBe(PROBE_TOKEN);
    expect(user.getIdToken).toHaveBeenCalledWith(false);
  });

  it("forces token refresh through getIdToken(true)", async () => {
    const user = fakeUser({
      getIdToken: vi.fn(async (forceRefresh?: boolean) =>
        forceRefresh ? PROBE_TOKEN_REFRESHED : PROBE_TOKEN,
      ),
    });

    await expect(providerFor(user).refresh()).resolves.toBe(
      PROBE_TOKEN_REFRESHED,
    );
    expect(user.getIdToken).toHaveBeenCalledWith(true);
  });

  it("maps token-acquisition failures to provider-neutral error codes", async () => {
    const networkUser = fakeUser({
      getIdToken: vi.fn(async () => {
        throw { code: "auth/network-request-failed", message: "offline" };
      }),
    });
    await expect(
      providerFor(networkUser).getValidIdToken(),
    ).rejects.toMatchObject({
      name: "AuthTokenProviderError",
      code: "authentication_unavailable",
      message: "error.authentication_unavailable",
    });

    const expiredUser = fakeUser({
      getIdToken: vi.fn(async () => {
        throw { code: "auth/user-token-expired" };
      }),
    });
    await expect(providerFor(expiredUser).refresh()).rejects.toMatchObject({
      code: "token_expired",
      message: "error.token_expired",
    });

    const invalidUser = fakeUser({
      getIdToken: vi.fn(async () => {
        throw { code: "auth/invalid-user-token" };
      }),
    });
    await expect(
      providerFor(invalidUser).getValidIdToken(),
    ).rejects.toMatchObject({
      code: "invalid_token",
      message: "error.invalid_token",
    });

    const emptyTokenUser = fakeUser({
      getIdToken: vi.fn(async () => ""),
    });
    await expect(
      providerFor(emptyTokenUser).getValidIdToken(),
    ).rejects.toMatchObject({
      code: "invalid_token",
    });

    expect(mapFirebaseAuthError(new Error("boom")).code).toBe(
      "authentication_unavailable",
    );
    expect(mapFirebaseAuthError({ code: "auth/no-current-user" }).code).toBe(
      "authentication_required",
    );
  });

  it("provider-neutral boundary does not call persistence or storage APIs", async () => {
    const localStorageSetItem = vi.spyOn(localStorage, "setItem");
    const sessionStorageSetItem = vi.spyOn(sessionStorage, "setItem");
    const indexedDbOpen = vi.fn(() => {
      throw new Error("indexedDB.open must not be called by the boundary");
    });
    const indexedDbDeleteDatabase = vi.fn(() => {
      throw new Error("indexedDB.deleteDatabase must not be called by the boundary");
    });

    Object.defineProperty(globalThis, "indexedDB", {
      configurable: true,
      value: {
        open: indexedDbOpen,
        deleteDatabase: indexedDbDeleteDatabase,
      },
    });

    const user = fakeUser({
      getIdToken: vi.fn(async (forceRefresh?: boolean) =>
        forceRefresh ? PROBE_TOKEN_REFRESHED : PROBE_TOKEN,
      ),
    });

    // Deterministic fake Auth only — no Firebase Auth initialization in this test.
    const provider = providerFor(user);

    await expect(provider.getValidIdToken()).resolves.toBe(PROBE_TOKEN);
    await expect(provider.refresh()).resolves.toBe(PROBE_TOKEN_REFRESHED);

    expect(setPersistenceMock).not.toHaveBeenCalled();
    expect(localStorageSetItem).not.toHaveBeenCalled();
    expect(sessionStorageSetItem).not.toHaveBeenCalled();
    expect(indexedDbOpen).not.toHaveBeenCalled();
    expect(indexedDbDeleteDatabase).not.toHaveBeenCalled();
  });
});
