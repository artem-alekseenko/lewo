import { afterEach, describe, expect, it, vi } from "vitest";
import {
  REQUIRED_PUBLIC_ENV_KEYS,
  PublicEnvError,
  isPublicEnvError,
  readPublicEnv,
  type PublicEnvSource,
} from "@/app/env";

const COMPLETE_PUBLIC_ENV: PublicEnvSource = {
  VITE_FIREBASE_API_KEY: "public-web-api-key",
  VITE_FIREBASE_AUTH_DOMAIN: "demo.firebaseapp.com",
  VITE_FIREBASE_PROJECT_ID: "demo-project",
  VITE_FIREBASE_APP_ID: "1:000000000000:web:demo",
};

function withoutKey(key: string): PublicEnvSource {
  const next: Record<string, string> = { ...COMPLETE_PUBLIC_ENV } as Record<
    string,
    string
  >;
  delete next[key];
  return next;
}

describe("readPublicEnv", () => {
  afterEach(() => {
    vi.unstubAllEnvs();
  });

  it("returns trimmed Firebase public configuration when every required key is present", () => {
    const config = readPublicEnv({
      ...COMPLETE_PUBLIC_ENV,
      VITE_FIREBASE_API_KEY: "  public-web-api-key  ",
    });

    expect(config).toEqual({
      firebase: {
        apiKey: "public-web-api-key",
        authDomain: "demo.firebaseapp.com",
        projectId: "demo-project",
        appId: "1:000000000000:web:demo",
      },
    });
  });

  it("fail-closes listing every missing required public key", () => {
    expect(() => readPublicEnv({})).toThrow(PublicEnvError);

    try {
      readPublicEnv({});
    } catch (error) {
      expect(isPublicEnvError(error)).toBe(true);
      expect(error).toMatchObject({
        name: "PublicEnvError",
        missingKeys: [...REQUIRED_PUBLIC_ENV_KEYS],
      });
      expect((error as PublicEnvError).message).toBe(
        "Missing required public configuration: VITE_FIREBASE_API_KEY, VITE_FIREBASE_AUTH_DOMAIN, VITE_FIREBASE_PROJECT_ID, VITE_FIREBASE_APP_ID",
      );
    }
  });

  it.each([...REQUIRED_PUBLIC_ENV_KEYS])(
    "fail-closes when %s is absent",
    (key) => {
      expect(() => readPublicEnv(withoutKey(key))).toThrow(PublicEnvError);
      try {
        readPublicEnv(withoutKey(key));
      } catch (error) {
        expect(isPublicEnvError(error)).toBe(true);
        expect((error as PublicEnvError).missingKeys).toEqual([key]);
        expect((error as PublicEnvError).message).toContain(key);
        expect((error as PublicEnvError).message).not.toContain(
          "public-web-api-key",
        );
      }
    },
  );

  it("treats whitespace-only and non-string values as missing", () => {
    expect(() =>
      readPublicEnv({
        ...COMPLETE_PUBLIC_ENV,
        VITE_FIREBASE_PROJECT_ID: "   ",
      }),
    ).toThrow(PublicEnvError);

    expect(() =>
      readPublicEnv({
        ...COMPLETE_PUBLIC_ENV,
        VITE_FIREBASE_APP_ID: true,
      }),
    ).toThrow(PublicEnvError);
  });

  it("does not put present configuration values into the error message", () => {
    const secretLike = "must-not-appear-in-diagnostics";
    try {
      readPublicEnv({
        VITE_FIREBASE_API_KEY: secretLike,
        VITE_FIREBASE_AUTH_DOMAIN: "demo.firebaseapp.com",
        VITE_FIREBASE_PROJECT_ID: "",
      });
      expect.fail("expected PublicEnvError");
    } catch (error) {
      expect(isPublicEnvError(error)).toBe(true);
      const message = (error as PublicEnvError).message;
      expect(message).toContain("VITE_FIREBASE_PROJECT_ID");
      expect(message).toContain("VITE_FIREBASE_APP_ID");
      expect(message).not.toContain(secretLike);
      expect(JSON.stringify(error)).not.toContain(secretLike);
    }
  });

  it("reads import.meta.env by default and fail-closes when Vite public keys are unset", () => {
    for (const key of REQUIRED_PUBLIC_ENV_KEYS) {
      vi.stubEnv(key, "");
    }

    expect(() => readPublicEnv()).toThrow(PublicEnvError);
  });

  it("reads import.meta.env by default when Vite public keys are present", () => {
    vi.stubEnv("VITE_FIREBASE_API_KEY", "stub-api-key");
    vi.stubEnv("VITE_FIREBASE_AUTH_DOMAIN", "stub.firebaseapp.com");
    vi.stubEnv("VITE_FIREBASE_PROJECT_ID", "stub-project");
    vi.stubEnv("VITE_FIREBASE_APP_ID", "1:1:web:stub");

    expect(readPublicEnv()).toEqual({
      firebase: {
        apiKey: "stub-api-key",
        authDomain: "stub.firebaseapp.com",
        projectId: "stub-project",
        appId: "1:1:web:stub",
      },
    });
  });
});
