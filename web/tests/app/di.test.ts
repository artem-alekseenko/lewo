import { readFileSync } from "node:fs";
import { afterEach, describe, expect, it, vi } from "vitest";
import { deleteApp, getApps, type FirebaseApp } from "firebase/app";
import { AuthTokenProviderError } from "@/app/auth/auth_token_provider";
import {
  FAKE_AUTH_REFRESHED_TOKEN,
  FAKE_AUTH_TOKEN,
  FakeAuthTokenProvider,
} from "@/app/auth/fake_auth_token_provider";
import { FirebaseAuthTokenProvider } from "@/app/auth/firebase_auth_token_provider";
import {
  AuthCompositionError,
  createAppDependencies,
  isAuthCompositionError,
  isAuthCompositionKind,
  type AuthComposition,
} from "@/app/di";
import {
  PublicEnvError,
  REQUIRED_PUBLIC_ENV_KEYS,
  isPublicEnvError,
  type PublicAppConfig,
} from "@/app/env";

const COMPLETE_PUBLIC_CONFIG: PublicAppConfig = {
  firebase: {
    apiKey: "public-web-api-key",
    authDomain: "demo.firebaseapp.com",
    projectId: "demo-project",
    appId: "1:000000000000:web:demo",
  },
};

function diSource(): string {
  return readFileSync("src/app/di.ts", "utf8");
}

async function deleteDefaultApp(app: FirebaseApp | undefined): Promise<void> {
  if (app === undefined) {
    return;
  }
  await deleteApp(app);
}

describe("createAppDependencies", () => {
  afterEach(async () => {
    for (const leftover of getApps()) {
      if (leftover.name === "[DEFAULT]") {
        await deleteDefaultApp(leftover);
      }
    }
    vi.unstubAllEnvs();
  });

  it("production composition selects FirebaseAuthTokenProvider", async () => {
    const deps = createAppDependencies({
      kind: "production",
      config: COMPLETE_PUBLIC_CONFIG,
    });

    expect(deps.authTokenProvider).toBeInstanceOf(FirebaseAuthTokenProvider);
    expect(deps.authTokenProvider).not.toBeInstanceOf(FakeAuthTokenProvider);
    await expect(deps.authTokenProvider.getValidIdToken()).rejects.toMatchObject(
      {
        name: "AuthTokenProviderError",
        code: "authentication_required",
        message: "error.authentication_required",
      },
    );
    await expect(deps.authTokenProvider.refresh()).rejects.toBeInstanceOf(
      AuthTokenProviderError,
    );
    expect(getApps().some((candidate) => candidate.name === "[DEFAULT]")).toBe(
      true,
    );
  });

  it("omitted composition is production and fail-closes on missing public config", () => {
    for (const key of REQUIRED_PUBLIC_ENV_KEYS) {
      vi.stubEnv(key, "");
    }

    expect(() => createAppDependencies()).toThrow(PublicEnvError);

    try {
      createAppDependencies();
    } catch (error) {
      expect(isPublicEnvError(error)).toBe(true);
      expect((error as PublicEnvError).missingKeys).toEqual([
        ...REQUIRED_PUBLIC_ENV_KEYS,
      ]);
    }

    expect(getApps().some((candidate) => candidate.name === "[DEFAULT]")).toBe(
      false,
    );
  });

  it("explicit test composition selects FakeAuthTokenProvider without Firebase init", async () => {
    for (const key of REQUIRED_PUBLIC_ENV_KEYS) {
      vi.stubEnv(key, "");
    }

    const deps = createAppDependencies({
      kind: "test",
      session: {
        kind: "valid",
        token: FAKE_AUTH_TOKEN,
        refreshedToken: FAKE_AUTH_REFRESHED_TOKEN,
      },
    });

    expect(deps.authTokenProvider).toBeInstanceOf(FakeAuthTokenProvider);
    expect(deps.authTokenProvider).not.toBeInstanceOf(FirebaseAuthTokenProvider);
    await expect(deps.authTokenProvider.getValidIdToken()).resolves.toBe(
      FAKE_AUTH_TOKEN,
    );
    await expect(deps.authTokenProvider.refresh()).resolves.toBe(
      FAKE_AUTH_REFRESHED_TOKEN,
    );
    expect(getApps()).toEqual([]);
  });

  it("test composition defaults to fail-closed absent session", async () => {
    const deps = createAppDependencies({ kind: "test" });

    await expect(deps.authTokenProvider.getValidIdToken()).rejects.toMatchObject(
      {
        name: "AuthTokenProviderError",
        code: "authentication_required",
        message: "error.authentication_required",
      },
    );
    expect(getApps()).toEqual([]);
  });

  it("unknown composition kinds fail closed without selecting the fake adapter", () => {
    const appsBefore = getApps().length;

    expect(() =>
      createAppDependencies({
        kind: "emulator",
      } as unknown as AuthComposition),
    ).toThrow(AuthCompositionError);

    try {
      createAppDependencies({
        kind: "test-double",
      } as unknown as AuthComposition);
    } catch (error) {
      expect(isAuthCompositionError(error)).toBe(true);
      expect((error as AuthCompositionError).message).toBe(
        "Unsupported auth token provider composition",
      );
    }

    expect(isAuthCompositionKind("production")).toBe(true);
    expect(isAuthCompositionKind("test")).toBe(true);
    expect(isAuthCompositionKind("emulator")).toBe(false);
    expect(getApps().length).toBe(appsBefore);
  });

  it("does not infer test composition from Vite mode or public env flags", () => {
    const source = diSource();

    expect(source).toContain("FirebaseAuthTokenProvider");
    expect(source).toContain("FakeAuthTokenProvider");
    expect(source).toContain('kind: "production"');
    expect(source).not.toMatch(/import\.meta\.env\.(DEV|MODE|PROD)/);
    expect(source).not.toMatch(/VITE_.*(FAKE|TEST).*AUTH|VITE_AUTH/);
    expect(source).not.toMatch(/\b(localStorage|sessionStorage|indexedDB)\b/);
    expect(source).not.toMatch(
      /import\s*\{[^}]*\bsetPersistence\b[^}]*\}\s*from\s*["']firebase\/auth["']/,
    );
    expect(source).not.toMatch(/\bsetPersistence\s*\(/);
    expect(source).not.toMatch(
      /\b(signInWith|createUserWith|sendPasswordReset)/,
    );
    expect(source).not.toMatch(/from\s+["']vue["']/);
    expect(source).not.toMatch(/\.vue["']/);
  });
});
