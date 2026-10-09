import { readFileSync } from "node:fs";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Auth, User } from "firebase/auth";
import { FirebaseAuthSession } from "@/app/auth/firebase_auth_session";
import type { SessionState } from "@/app/auth/auth_session";

type FakeUser = {
  email: string | null;
  emailVerified: boolean;
  getIdToken: ReturnType<typeof vi.fn>;
};

const firebase = vi.hoisted(() => {
  let currentUser: FakeUser | null = null;
  const listeners = new Set<() => void>();
  const observerErrors = new Set<() => void>();

  const calls = {
    createUserWithEmailAndPassword: vi.fn(),
    signInWithEmailAndPassword: vi.fn(),
    signInWithPopup: vi.fn(),
    sendEmailVerification: vi.fn(),
    sendPasswordResetEmail: vi.fn(),
    signOut: vi.fn(),
    reload: vi.fn(),
    linkWithPopup: vi.fn(),
    linkWithCredential: vi.fn(),
    credentialFromError: vi.fn(),
  };

  function emit(): void {
    for (const listener of listeners) {
      listener();
    }
  }

  class GoogleAuthProvider {
    static credentialFromError(error: unknown): unknown {
      return calls.credentialFromError(error);
    }
  }

  class EmailAuthProvider {
    static credential(email: string, password: string): {
      email: string;
      password: string;
    } {
      return { email, password };
    }
  }

  return {
    calls,
    GoogleAuthProvider,
    EmailAuthProvider,
    browserPopupRedirectResolver: function BrowserPopupRedirectResolver() {},
    emit,
    failObservers(): void {
      for (const fail of observerErrors) {
        fail();
      }
    },
    get currentUser(): FakeUser | null {
      return currentUser;
    },
    setUser(user: FakeUser | null): void {
      currentUser = user;
      emit();
    },
    reset(): void {
      currentUser = null;
      listeners.clear();
      observerErrors.clear();
      for (const fn of Object.values(calls)) {
        fn.mockReset();
      }
    },
    onIdTokenChanged(
      _auth: unknown,
      next: () => void,
      error?: () => void,
    ): () => void {
      listeners.add(next);
      if (error !== undefined) {
        observerErrors.add(error);
      }
      next();
      return () => {
        listeners.delete(next);
        if (error !== undefined) {
          observerErrors.delete(error);
        }
      };
    },
  };
});

vi.mock("firebase/auth", () => ({
  GoogleAuthProvider: firebase.GoogleAuthProvider,
  EmailAuthProvider: firebase.EmailAuthProvider,
  browserPopupRedirectResolver: firebase.browserPopupRedirectResolver,
  createUserWithEmailAndPassword: firebase.calls.createUserWithEmailAndPassword,
  signInWithEmailAndPassword: firebase.calls.signInWithEmailAndPassword,
  signInWithPopup: firebase.calls.signInWithPopup,
  sendEmailVerification: firebase.calls.sendEmailVerification,
  sendPasswordResetEmail: firebase.calls.sendPasswordResetEmail,
  signOut: firebase.calls.signOut,
  reload: firebase.calls.reload,
  linkWithPopup: firebase.calls.linkWithPopup,
  linkWithCredential: firebase.calls.linkWithCredential,
  onIdTokenChanged: firebase.onIdTokenChanged,
}));

function user(partial: Partial<FakeUser> = {}): FakeUser {
  return {
    email: "owner@example.com",
    emailVerified: false,
    getIdToken: vi.fn(async () => "synthetic-id-token"),
    ...partial,
  };
}

function authHandle(): Auth {
  return {
    get currentUser() {
      return firebase.currentUser as unknown as User | null;
    },
  } as Auth;
}

function sessionSource(): string {
  return readFileSync("src/app/auth/firebase_auth_session.ts", "utf8");
}

describe("FirebaseAuthSession", () => {
  beforeEach(() => {
    firebase.reset();
    firebase.calls.signOut.mockImplementation(async () => {
      firebase.setUser(null);
    });
    firebase.calls.sendEmailVerification.mockResolvedValue(undefined);
    firebase.calls.reload.mockResolvedValue(undefined);
    firebase.calls.linkWithPopup.mockResolvedValue(undefined);
    firebase.calls.linkWithCredential.mockResolvedValue(undefined);
    firebase.calls.credentialFromError.mockReturnValue(null);
  });

  it("publishes a provider-neutral snapshot with missing emailVerified as false", () => {
    firebase.setUser(user({ emailVerified: undefined as unknown as boolean }));
    const seen: SessionState[] = [];
    const session = new FirebaseAuthSession(authHandle());
    session.subscribe((state) => seen.push(state));

    expect(seen.at(-1)).toEqual({
      signedIn: true,
      emailVerified: false,
      pendingLink: false,
    });
    expect(Object.keys(seen.at(-1) ?? {})).toEqual([
      "signedIn",
      "emailVerified",
      "pendingLink",
    ]);
  });

  it("retains a collision credential only in memory until explicit link", async () => {
    const credential = { providerId: "google.com", idToken: "synthetic" };
    firebase.calls.credentialFromError.mockReturnValue(credential);
    firebase.calls.signInWithPopup.mockRejectedValue({
      code: "auth/account-exists-with-different-credential",
    });
    firebase.calls.signInWithEmailAndPassword.mockImplementation(async () => {
      firebase.setUser(user({ emailVerified: true }));
    });

    const seen: SessionState[] = [];
    const session = new FirebaseAuthSession(authHandle());
    session.subscribe((state) => seen.push(state));

    await expect(session.act("google")).rejects.toMatchObject({
      code: "collision",
    });
    expect(seen.at(-1)?.pendingLink).toBe(true);

    await session.act("signIn", "owner@example.com", "secret");
    expect(seen.at(-1)).toMatchObject({
      signedIn: true,
      pendingLink: true,
    });

    await session.act("completeLink");
    expect(firebase.calls.linkWithCredential).toHaveBeenCalledWith(
      firebase.currentUser,
      credential,
    );
    expect(seen.at(-1)?.pendingLink).toBe(false);
  });

  it("fail-closes a collision when the credential cannot be retained", async () => {
    firebase.calls.credentialFromError.mockReturnValue(null);
    firebase.calls.signInWithPopup.mockRejectedValue({
      code: "auth/account-exists-with-different-credential",
    });
    const seen: SessionState[] = [];
    const session = new FirebaseAuthSession(authHandle());
    session.subscribe((state) => seen.push(state));

    await expect(session.act("google")).rejects.toMatchObject({
      code: "invalid",
    });
    expect(seen.at(-1)?.pendingLink).toBe(false);
  });

  it("does not merge or delete when the credential is already in use", async () => {
    const credential = { providerId: "google.com" };
    firebase.calls.credentialFromError.mockReturnValue(credential);
    firebase.calls.signInWithPopup.mockRejectedValue({
      code: "auth/account-exists-with-different-credential",
    });
    firebase.setUser(user({ emailVerified: true }));
    firebase.calls.linkWithCredential.mockRejectedValue({
      code: "auth/credential-already-in-use",
    });

    const seen: SessionState[] = [];
    const session = new FirebaseAuthSession(authHandle());
    session.subscribe((state) => seen.push(state));
    await expect(session.act("google")).rejects.toMatchObject({
      code: "collision",
    });

    await expect(session.act("completeLink")).rejects.toMatchObject({
      code: "link_failed",
    });
    expect(seen.at(-1)?.pendingLink).toBe(false);
    expect(sessionSource()).not.toMatch(/\bdeleteUser\b/);
  });

  it("keeps the collision credential when linking fails with a retryable error", async () => {
    firebase.calls.credentialFromError.mockReturnValue({ providerId: "google.com" });
    firebase.calls.signInWithPopup.mockRejectedValue({
      code: "auth/account-exists-with-different-credential",
    });
    firebase.setUser(user({ emailVerified: true }));
    firebase.calls.linkWithCredential.mockRejectedValue({
      code: "auth/network-request-failed",
    });

    const seen: SessionState[] = [];
    const session = new FirebaseAuthSession(authHandle());
    session.subscribe((state) => seen.push(state));
    await expect(session.act("google")).rejects.toMatchObject({
      code: "collision",
    });

    await expect(session.act("completeLink")).rejects.toMatchObject({
      code: "retry",
    });
    expect(seen.at(-1)?.pendingLink).toBe(true);
  });

  it("discards a stale sign-in that finishes after logout", async () => {
    let releaseSignIn: () => void = () => {};
    const gate = new Promise<void>((resolve) => {
      releaseSignIn = resolve;
    });
    firebase.calls.signInWithEmailAndPassword.mockImplementation(async () => {
      await gate;
      firebase.setUser(user({ emailVerified: true }));
    });

    const session = new FirebaseAuthSession(authHandle());
    const signingIn = session.act("signIn", "owner@example.com", "secret");
    const loggingOut = session.act("logout");
    releaseSignIn();

    await expect(signingIn).rejects.toMatchObject({ code: "cancelled" });
    await loggingOut;
    expect(firebase.currentUser).toBeNull();
    expect(firebase.calls.signOut).toHaveBeenCalled();
  });

  it("maps popup cancellation and hides unknown reset accounts", async () => {
    firebase.calls.signInWithPopup.mockRejectedValue({
      code: "auth/popup-closed-by-user",
    });
    firebase.calls.sendPasswordResetEmail.mockRejectedValue({
      code: "auth/user-not-found",
    });
    const session = new FirebaseAuthSession(authHandle());

    await expect(session.act("google")).rejects.toMatchObject({
      code: "cancelled",
    });
    await expect(session.act("reset", "owner@example.com")).resolves.toBeUndefined();
  });

  it("rejects verify, link, and password link without an owned verified session", async () => {
    const session = new FirebaseAuthSession(authHandle());
    await expect(session.act("verify")).rejects.toMatchObject({ code: "invalid" });
    await expect(session.act("linkGoogle")).rejects.toMatchObject({
      code: "invalid",
    });
    await expect(session.act("completeLink")).rejects.toMatchObject({
      code: "invalid",
    });

    firebase.setUser(user({ email: null, emailVerified: false }));
    await expect(session.act("linkPassword", "", "secret")).rejects.toMatchObject({
      code: "invalid",
    });
    expect(firebase.calls.linkWithCredential).not.toHaveBeenCalled();
  });

  it("fail-closes every listener when the auth observer errors", () => {
    firebase.setUser(user({ emailVerified: true }));
    const seen: SessionState[] = [];
    const session = new FirebaseAuthSession(authHandle());
    session.subscribe((state) => seen.push(state));

    firebase.failObservers();

    expect(seen.at(-1)).toEqual({
      signedIn: false,
      emailVerified: false,
      pendingLink: false,
    });
  });

  it("uses popup Google sign-in and excludes redirect, email-link, and other providers", () => {
    const source = sessionSource();

    expect(source).toContain("signInWithPopup");
    expect(source).toContain("linkWithCredential");
    expect(source).toContain("browserPopupRedirectResolver");
    expect(source).not.toMatch(/\bsignInWithRedirect\b/);
    expect(source).not.toMatch(/\bgetRedirectResult\b/);
    expect(source).not.toMatch(/\b(isSignInWithEmailLink|signInWithEmailLink)\b/);
    expect(source).not.toMatch(
      /\b(FacebookAuthProvider|TwitterAuthProvider|GithubAuthProvider|OAuthProvider)\b/,
    );
    expect(source).not.toMatch(/\b(localStorage|sessionStorage|indexedDB)\b/);
    expect(source).not.toMatch(/\bdeleteUser\b/);
  });
});
