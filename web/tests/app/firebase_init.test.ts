import { readFileSync } from "node:fs";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { deleteApp, getApps, type FirebaseApp } from "firebase/app";
import {
  PublicEnvError,
  REQUIRED_PUBLIC_ENV_KEYS,
  isPublicEnvError,
  type PublicAppConfig,
} from "@/app/env";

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

import { initializeFirebase } from "@/app/firebase_init";
import { setPersistence } from "firebase/auth";

const COMPLETE_PUBLIC_CONFIG: PublicAppConfig = {
  firebase: {
    apiKey: "public-web-api-key",
    authDomain: "demo.firebaseapp.com",
    projectId: "demo-project",
    appId: "1:000000000000:web:demo",
  },
};

function firebaseInitSource(): string {
  return readFileSync("src/app/firebase_init.ts", "utf8");
}

async function deleteDefaultApp(app: FirebaseApp | undefined): Promise<void> {
  if (app === undefined) {
    return;
  }
  await deleteApp(app);
}

describe("initializeFirebase", () => {
  let app: FirebaseApp | undefined;

  beforeEach(() => {
    setPersistenceMock.mockClear();
    setPersistenceMock.mockImplementation(async () => undefined);
  });

  afterEach(async () => {
    const defaultApp = app;
    app = undefined;
    await deleteDefaultApp(defaultApp);
    for (const leftover of getApps()) {
      if (leftover.name === "[DEFAULT]") {
        await deleteApp(leftover);
      }
    }
    vi.unstubAllEnvs();
  });

  it("initializes Firebase Auth from validated public configuration without a session", () => {
    const runtime = initializeFirebase(COMPLETE_PUBLIC_CONFIG);
    app = runtime.app;

    expect(runtime.app.name).toBe("[DEFAULT]");
    expect(runtime.app.options).toMatchObject(COMPLETE_PUBLIC_CONFIG.firebase);
    expect(runtime.auth.app).toBe(runtime.app);
    expect(runtime.auth.currentUser).toBeNull();
    expect(setPersistence).toBeTypeOf("function");
    expect(setPersistenceMock).not.toHaveBeenCalled();
  });

  it("reuses the default app and Auth instance on a later call", () => {
    const first = initializeFirebase(COMPLETE_PUBLIC_CONFIG);
    app = first.app;

    const second = initializeFirebase({
      firebase: {
        apiKey: "other-key",
        authDomain: "other.firebaseapp.com",
        projectId: "other-project",
        appId: "1:1:web:other",
      },
    });

    expect(second.app).toBe(first.app);
    expect(second.auth).toBe(first.auth);
    expect(setPersistenceMock).not.toHaveBeenCalled();
  });

  it("fail-closes through PublicEnvError when required public configuration is missing", () => {
    for (const key of REQUIRED_PUBLIC_ENV_KEYS) {
      vi.stubEnv(key, "");
    }

    expect(() => initializeFirebase()).toThrow(PublicEnvError);

    try {
      initializeFirebase();
    } catch (error) {
      expect(isPublicEnvError(error)).toBe(true);
      expect((error as PublicEnvError).missingKeys).toEqual([
        ...REQUIRED_PUBLIC_ENV_KEYS,
      ]);
      expect((error as PublicEnvError).message).not.toContain(
        "public-web-api-key",
      );
    }

    expect(getApps().some((candidate) => candidate.name === "[DEFAULT]")).toBe(
      false,
    );
    expect(setPersistenceMock).not.toHaveBeenCalled();
  });

  it("selects memory persistence without sign-in UI, credential APIs or local storage", () => {
    const source = firebaseInitSource();

    expect(source).toContain("initializeApp");
    expect(source).toContain("initializeAuth");
    expect(source).toContain("persistence: inMemoryPersistence");
    expect(source).not.toContain("indexedDBLocalPersistence");
    expect(source).not.toContain("browserLocalPersistence");
    expect(source).not.toContain("browserSessionPersistence");
    expect(source).not.toContain("browserPopupRedirectResolver");
    expect(source).not.toContain("getRedirectResult");
    expect(source).not.toContain("indexedDB");
    expect(source).not.toMatch(
      /import\s*\{[^}]*\bsetPersistence\b[^}]*\}\s*from\s*["']firebase\/auth["']/,
    );
    expect(source).not.toMatch(/\bsetPersistence\s*\(/);
    expect(source).not.toMatch(
      /\b(signInWith|createUserWith|sendPasswordReset)/,
    );
    expect(source).not.toMatch(
      /\b(GoogleAuthProvider|FacebookAuthProvider|EmailAuthProvider)\b/,
    );
    expect(source).not.toMatch(/from\s+["']vue["']/);
    expect(source).not.toMatch(/\.vue["']/);
  });

  it("keeps the Auth user in memory and does not install redirect persistence", async () => {
    const runtime = initializeFirebase(COMPLETE_PUBLIC_CONFIG);
    app = runtime.app;
    const internal = runtime.auth as unknown as {
      _initializationPromise: Promise<unknown>;
      persistenceManager?: { persistence?: { type?: string } };
      _popupRedirectResolver?: unknown;
      redirectPersistenceManager?: unknown;
    };

    await internal._initializationPromise;

    expect(internal.persistenceManager?.persistence?.type).toBe("NONE");
    expect(internal._popupRedirectResolver == null).toBe(true);
    expect(internal.redirectPersistenceManager == null).toBe(true);
  });
});
