/**
 * Firebase web SDK ID-token acquisition probe (T022).
 *
 * Proves:
 * - the selected Firebase API supports current-user token acquisition and refresh;
 * - the proposed provider-neutral boundary does not call setPersistence;
 * - the boundary does not directly invoke Web Storage or IndexedDB APIs.
 *
 * Firebase SDK default authentication persistence is outside this gate.
 */

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { deleteApp, initializeApp, type FirebaseApp } from "firebase/app";
import type { Auth, User } from "firebase/auth";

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

type TokenProviderErrorCode =
  | "auth/network-request-failed"
  | "auth/user-token-expired"
  | "auth/no-current-user"
  | "auth/unknown";

function mapProviderError(error: unknown): TokenProviderErrorCode {
  const code =
    typeof error === "object" &&
    error !== null &&
    "code" in error &&
    typeof (error as { code: unknown }).code === "string"
      ? (error as { code: string }).code
      : undefined;

  if (code === "auth/network-request-failed") return "auth/network-request-failed";
  if (code === "auth/user-token-expired") return "auth/user-token-expired";
  if (code === "auth/no-current-user") return "auth/no-current-user";
  return "auth/unknown";
}

/** Minimal provider-neutral surface the future adapter will use. */
async function acquireIdToken(
  auth: Pick<Auth, "currentUser">,
  options: { forceRefresh?: boolean } = {},
): Promise<string> {
  const user = auth.currentUser;
  if (!user) {
    throw { code: "auth/no-current-user", message: "No authenticated session" };
  }
  return user.getIdToken(options.forceRefresh === true);
}

function fakeUser(overrides: {
  getIdToken?: User["getIdToken"];
} = {}): User {
  return {
    uid: "probe-uid",
    getIdToken: overrides.getIdToken ?? vi.fn(async () => PROBE_TOKEN),
  } as unknown as User;
}

function authWithUser(user: User | null): Pick<Auth, "currentUser"> {
  return { currentUser: user };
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
    await expect(acquireIdToken(auth)).rejects.toMatchObject({
      code: "auth/no-current-user",
    });
  });

  it("acquires an ID token from the current authenticated user", async () => {
    const user = fakeUser();
    await expect(acquireIdToken(authWithUser(user))).resolves.toBe(PROBE_TOKEN);
    expect(user.getIdToken).toHaveBeenCalledWith(false);
  });

  it("forces token refresh through getIdToken(true)", async () => {
    const user = fakeUser({
      getIdToken: vi.fn(async (forceRefresh?: boolean) =>
        forceRefresh ? PROBE_TOKEN_REFRESHED : PROBE_TOKEN,
      ),
    });

    await expect(
      acquireIdToken(authWithUser(user), { forceRefresh: true }),
    ).resolves.toBe(PROBE_TOKEN_REFRESHED);
    expect(user.getIdToken).toHaveBeenCalledWith(true);
  });

  it("maps token-acquisition failures to provider-neutral error codes", async () => {
    const user = fakeUser({
      getIdToken: vi.fn(async () => {
        throw { code: "auth/network-request-failed", message: "offline" };
      }),
    });

    try {
      await acquireIdToken(authWithUser(user));
      expect.fail("expected token acquisition to fail");
    } catch (error) {
      expect(mapProviderError(error)).toBe("auth/network-request-failed");
    }

    expect(mapProviderError({ code: "auth/user-token-expired" })).toBe(
      "auth/user-token-expired",
    );
    expect(mapProviderError(new Error("boom"))).toBe("auth/unknown");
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
    const auth = authWithUser(user);

    await expect(acquireIdToken(auth)).resolves.toBe(PROBE_TOKEN);
    await expect(acquireIdToken(auth, { forceRefresh: true })).resolves.toBe(
      PROBE_TOKEN_REFRESHED,
    );

    expect(setPersistenceMock).not.toHaveBeenCalled();
    expect(localStorageSetItem).not.toHaveBeenCalled();
    expect(sessionStorageSetItem).not.toHaveBeenCalled();
    expect(indexedDbOpen).not.toHaveBeenCalled();
    expect(indexedDbDeleteDatabase).not.toHaveBeenCalled();
  });
});
