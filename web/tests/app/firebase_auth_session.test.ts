import { readFileSync } from "node:fs";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Auth, User } from "firebase/auth";
import { FirebaseAuthSession } from "@/app/auth/firebase_auth_session";
import type { SessionState } from "@/app/auth/auth_session";

type FakeUser = {
  uid: string;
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
    uid: "synthetic-uid",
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
      accountEpoch: expect.any(Number),
    });
    expect(Object.keys(seen.at(-1) ?? {})).toEqual([
      "signedIn",
      "emailVerified",
      "pendingLink",
      "accountEpoch",
    ]);
    expect(JSON.stringify(seen)).not.toContain("synthetic-uid");
  });

  it("keeps the account epoch on a token renewal and changes it with the account", () => {
    firebase.setUser(user());
    const seen: SessionState[] = [];
    new FirebaseAuthSession(authHandle()).subscribe((state) => seen.push(state));
    const epoch = () => seen.at(-1)?.accountEpoch;
    const first = epoch();
    expect(first).toEqual(expect.any(Number));

    firebase.emit();
    expect(epoch()).toBe(first);
    firebase.setUser(user({ uid: "another-synthetic-uid" }));
    const second = epoch();
    expect(second).not.toBe(first);
    firebase.setUser(null);
    expect(epoch()).toBeUndefined();
    firebase.setUser(user({ uid: "another-synthetic-uid" }));
    expect(epoch()).not.toBe(second);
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
    expect(source).not.toMatch(/\bfetchSignInMethodsForEmail\b/);
    expect(source).not.toMatch(/\blinkWithRedirect\b/);
    expect(source).not.toMatch(/\bupdateEmail\b/);
  });

  it("clears an in-memory collision credential on logout without linking", async () => {
    firebase.calls.credentialFromError.mockReturnValue({
      providerId: "google.com",
      idToken: "synthetic-collision-token",
    });
    firebase.calls.signInWithPopup.mockRejectedValue({
      code: "auth/account-exists-with-different-credential",
      message: "owner@example.com synthetic-collision-token",
    });
    const seen: SessionState[] = [];
    const session = new FirebaseAuthSession(authHandle());
    session.subscribe((state) => seen.push(state));

    const collision = await session.act("google").then(
      () => null,
      (error: unknown) => error,
    );
    expect(collision).toMatchObject({ code: "collision", message: "collision" });
    expect(JSON.stringify(collision)).not.toContain("owner@example.com");
    expect(JSON.stringify(collision)).not.toContain("synthetic-collision-token");
    expect(seen.at(-1)?.pendingLink).toBe(true);
    expect(firebase.calls.linkWithCredential).not.toHaveBeenCalled();

    await session.act("logout");
    expect(seen.at(-1)).toEqual({
      signedIn: false,
      emailVerified: false,
      pendingLink: false,
    });
    expect(JSON.stringify(seen)).not.toContain("synthetic-collision-token");
    expect(firebase.calls.linkWithCredential).not.toHaveBeenCalled();
  });

  it("does not retain a collision credential once logout has superseded Google sign-in", async () => {
    let rejectPopup: (error: unknown) => void = () => {};
    firebase.calls.signInWithPopup.mockImplementation(
      () =>
        new Promise((_resolve, reject) => {
          rejectPopup = reject;
        }),
    );
    let releaseSignOut: () => void = () => {};
    firebase.calls.signOut.mockImplementation(
      () =>
        new Promise((resolve) => {
          releaseSignOut = () => {
            firebase.setUser(null);
            resolve(undefined);
          };
        }),
    );
    const seen: SessionState[] = [];
    const session = new FirebaseAuthSession(authHandle());
    session.subscribe((state) => seen.push(state));

    const google = session.act("google");
    const loggingOut = session.act("logout");
    rejectPopup({
      code: "auth/account-exists-with-different-credential",
      customData: { email: "owner@example.com" },
    });

    const failure = await google.then(
      () => null,
      (error: unknown) => error,
    );
    expect(failure).toMatchObject({ code: "cancelled", message: "cancelled" });
    expect(JSON.stringify(failure)).not.toContain("owner@example.com");
    expect(seen.at(-1)?.pendingLink).toBe(false);
    expect(firebase.calls.credentialFromError).not.toHaveBeenCalled();
    expect(firebase.calls.linkWithCredential).not.toHaveBeenCalled();

    releaseSignOut();
    await loggingOut;
    expect(seen.at(-1)).toEqual({
      signedIn: false,
      emailVerified: false,
      pendingLink: false,
    });
  });

  it("drops a retained collision credential after a later Google sign-in succeeds", async () => {
    firebase.calls.credentialFromError.mockReturnValue({
      providerId: "google.com",
      idToken: "synthetic-collision-token",
    });
    firebase.calls.signInWithPopup.mockRejectedValueOnce({
      code: "auth/account-exists-with-different-credential",
    });
    const seen: SessionState[] = [];
    const session = new FirebaseAuthSession(authHandle());
    session.subscribe((state) => seen.push(state));
    await expect(session.act("google")).rejects.toMatchObject({ code: "collision" });
    expect(seen.at(-1)?.pendingLink).toBe(true);

    firebase.calls.signInWithPopup.mockImplementation(async () => {
      firebase.setUser(user({ emailVerified: true }));
    });
    await session.act("google");
    expect(seen.at(-1)).toMatchObject({
      signedIn: true,
      pendingLink: false,
    });
    expect(firebase.calls.linkWithCredential).not.toHaveBeenCalled();
    expect(JSON.stringify(seen)).not.toContain("synthetic-collision-token");
  });

  it("links Google only through an explicit popup and keeps the credential if that popup is cancelled", async () => {
    firebase.calls.credentialFromError.mockReturnValue({
      providerId: "google.com",
      idToken: "synthetic-collision-token",
    });
    firebase.calls.signInWithPopup.mockRejectedValue({
      code: "auth/account-exists-with-different-credential",
    });
    firebase.setUser(user({ emailVerified: true }));
    const seen: SessionState[] = [];
    const session = new FirebaseAuthSession(authHandle());
    session.subscribe((state) => seen.push(state));
    await expect(session.act("google")).rejects.toMatchObject({ code: "collision" });

    firebase.calls.linkWithPopup.mockRejectedValueOnce({
      code: "auth/popup-closed-by-user",
      message: "owner@example.com synthetic-collision-token",
    });
    const cancelled = await session.act("linkGoogle").then(
      () => null,
      (error: unknown) => error,
    );
    expect(cancelled).toMatchObject({ code: "cancelled", message: "cancelled" });
    expect(JSON.stringify(cancelled)).not.toContain("synthetic-collision-token");
    expect(seen.at(-1)?.pendingLink).toBe(true);

    firebase.calls.linkWithPopup.mockResolvedValueOnce(undefined);
    await session.act("linkGoogle");
    expect(firebase.calls.linkWithPopup).toHaveBeenCalledTimes(2);
    expect(firebase.calls.linkWithPopup.mock.calls[1]?.[0]).toBe(firebase.currentUser);
    expect(seen.at(-1)?.pendingLink).toBe(false);
    expect(JSON.stringify(seen)).not.toContain("synthetic-collision-token");
  });

  it("links a password only for the verified signed-in email", async () => {
    const session = new FirebaseAuthSession(authHandle());
    firebase.setUser(user({ email: "owner@example.com", emailVerified: false }));
    const rejected = await session
      .act("linkPassword", "other@example.com", "secret-password")
      .then(
        () => null,
        (error: unknown) => error,
      );
    expect(rejected).toMatchObject({ code: "invalid", message: "invalid" });
    expect(JSON.stringify(rejected)).not.toContain("other@example.com");
    expect(JSON.stringify(rejected)).not.toContain("secret-password");
    expect(firebase.calls.linkWithCredential).not.toHaveBeenCalled();

    firebase.setUser(user({ email: "owner@example.com", emailVerified: true }));
    await session.act("linkPassword", "other@example.com", "secret-password");
    expect(firebase.calls.linkWithCredential).toHaveBeenCalledWith(
      firebase.currentUser,
      { email: "owner@example.com", password: "secret-password" },
    );
    expect(firebase.calls.linkWithCredential.mock.calls[0]?.[1]).not.toMatchObject({
      email: "other@example.com",
    });
  });

  it("drops the collision credential when explicit linking fails closed", async () => {
    firebase.calls.credentialFromError.mockReturnValue({
      providerId: "google.com",
      idToken: "synthetic-collision-token",
    });
    firebase.calls.signInWithPopup.mockRejectedValue({
      code: "auth/account-exists-with-different-credential",
    });
    firebase.setUser(user({ emailVerified: true }));
    firebase.calls.linkWithCredential.mockRejectedValue({
      code: "auth/invalid-credential",
      message: "synthetic-collision-token owner@example.com",
    });
    const seen: SessionState[] = [];
    const session = new FirebaseAuthSession(authHandle());
    session.subscribe((state) => seen.push(state));
    await expect(session.act("google")).rejects.toMatchObject({ code: "collision" });

    const failure = await session.act("completeLink").then(
      () => null,
      (error: unknown) => error,
    );
    expect(failure).toMatchObject({ code: "invalid", message: "invalid" });
    expect(JSON.stringify(failure)).not.toContain("synthetic-collision-token");
    expect(JSON.stringify(failure)).not.toContain("owner@example.com");
    expect(seen.at(-1)?.pendingLink).toBe(false);
  });

  it("maps cancellation and provider errors without echoing account material", async () => {
    const cases = [
      ["auth/cancelled-popup-request", "cancelled"],
      ["auth/popup-blocked", "retry"],
      ["auth/too-many-requests", "retry"],
      ["auth/invalid-credential", "invalid"],
    ] as const;
    const session = new FirebaseAuthSession(authHandle());

    for (const [firebaseCode, expected] of cases) {
      firebase.calls.signInWithPopup.mockRejectedValueOnce({
        code: firebaseCode,
        message: "owner@example.com synthetic-id-token",
      });
      const failure = await session.act("google").then(
        () => null,
        (error: unknown) => error,
      );
      expect(failure).toMatchObject({ code: expected, message: expected });
      expect(JSON.stringify(failure)).not.toContain("owner@example.com");
      expect(JSON.stringify(failure)).not.toContain("synthetic-id-token");
    }
  });

  it("hides invalid reset accounts and retries network failures without the address", async () => {
    firebase.calls.sendPasswordResetEmail.mockRejectedValueOnce({
      code: "auth/invalid-email",
      message: "invalid owner@example.com",
    });
    const session = new FirebaseAuthSession(authHandle());
    await expect(session.act("reset", "owner@example.com")).resolves.toBeUndefined();

    firebase.calls.sendPasswordResetEmail.mockRejectedValueOnce({
      code: "auth/network-request-failed",
      message: "owner@example.com synthetic-id-token",
    });
    const failure = await session.act("reset", "owner@example.com").then(
      () => null,
      (error: unknown) => error,
    );
    expect(failure).toMatchObject({ code: "retry", message: "retry" });
    expect(JSON.stringify(failure)).not.toContain("owner@example.com");
    expect(JSON.stringify(failure)).not.toContain("synthetic-id-token");
  });

  it("cancels a superseded sign-in without signing out the newer attempt", async () => {
    let releaseFirst: () => void = () => {};
    let releaseSecond: () => void = () => {};
    let calls = 0;
    firebase.calls.signInWithEmailAndPassword.mockImplementation(async () => {
      calls += 1;
      if (calls === 1) {
        await new Promise<void>((resolve) => {
          releaseFirst = resolve;
        });
        firebase.setUser(user({ email: "first@example.com", emailVerified: true }));
        return;
      }
      await new Promise<void>((resolve) => {
        releaseSecond = resolve;
      });
      firebase.setUser(user({ email: "second@example.com", emailVerified: false }));
    });
    const seen: SessionState[] = [];
    const session = new FirebaseAuthSession(authHandle());
    session.subscribe((state) => seen.push(state));

    const first = session.act("signIn", "first@example.com", "secret-one");
    const second = session.act("signIn", "second@example.com", "secret-two");
    releaseFirst();
    const firstFailure = await first.then(
      () => null,
      (error: unknown) => error,
    );
    expect(firstFailure).toMatchObject({ code: "cancelled", message: "cancelled" });
    expect(firebase.calls.signOut).not.toHaveBeenCalled();

    releaseSecond();
    await second;
    expect(seen.at(-1)).toEqual({
      signedIn: true,
      emailVerified: false,
      pendingLink: false,
      accountEpoch: expect.any(Number),
    });
    expect(JSON.stringify(seen)).not.toContain("first@example.com");
    expect(JSON.stringify(seen)).not.toContain("secret-one");
    expect(JSON.stringify(seen)).not.toContain("secret-two");
  });

  it("fail-closes listeners when a stale sign-in cannot be signed out", async () => {
    let releaseSignIn: () => void = () => {};
    firebase.calls.signInWithEmailAndPassword.mockImplementation(async () => {
      await new Promise<void>((resolve) => {
        releaseSignIn = resolve;
      });
      firebase.setUser(user({ email: "owner@example.com", emailVerified: true }));
    });
    let signOutCalls = 0;
    firebase.calls.signOut.mockImplementation(async () => {
      signOutCalls += 1;
      if (signOutCalls === 1) {
        firebase.setUser(null);
        return;
      }
      throw Object.assign(new Error("sign-out failed owner@example.com synthetic-id-token"), {
        code: "auth/network-request-failed",
      });
    });
    const seen: SessionState[] = [];
    const session = new FirebaseAuthSession(authHandle());
    session.subscribe((state) => seen.push(state));

    const signingIn = session.act("signIn", "owner@example.com", "secret");
    const loggingOut = session.act("logout");
    releaseSignIn();

    const failure = await signingIn.then(
      () => null,
      (error: unknown) => error,
    );
    expect(failure).toMatchObject({ code: "cancelled", message: "cancelled" });
    expect(JSON.stringify(failure)).not.toContain("owner@example.com");
    expect(JSON.stringify(failure)).not.toContain("synthetic-id-token");
    await loggingOut;
    expect(seen.at(-1)).toEqual({
      signedIn: false,
      emailVerified: false,
      pendingLink: false,
    });
  });
});
