/**
 * Firebase adapter for provider-neutral interactive auth (FR-001, FR-011).
 *
 * Google uses a popup so redirect credentials are not persisted. Collision
 * credentials stay only in this object. Existing-provider sign-in then
 * explicit `linkWithCredential` is required; `credential-already-in-use`
 * never merges or deletes accounts. A newer logout discards a stale reply
 * and signs out again if that reply established a user. Snapshots expose
 * no uid, email, or token. `AuthTokenProvider` stays a separate port.
 */

import {
  EmailAuthProvider,
  GoogleAuthProvider,
  browserPopupRedirectResolver,
  createUserWithEmailAndPassword,
  linkWithCredential,
  linkWithPopup,
  onIdTokenChanged,
  reload,
  sendEmailVerification,
  sendPasswordResetEmail,
  signInWithEmailAndPassword,
  signInWithPopup,
  signOut,
  type Auth,
  type OAuthCredential,
  type User,
} from "firebase/auth";
import {
  AuthFlowError,
  type AuthAction,
  type AuthSession,
  type SessionState,
} from "./auth_session";

const POPUP_CANCELLED_CODES = new Set([
  "auth/popup-closed-by-user",
  "auth/cancelled-popup-request",
]);

const RETRYABLE_CODES = new Set([
  "auth/network-request-failed",
  "auth/too-many-requests",
  "auth/popup-blocked",
]);

const RESET_SILENT_CODES = new Set([
  "auth/user-not-found",
  "auth/invalid-email",
]);

const SIGNED_OUT: SessionState = {
  signedIn: false,
  emailVerified: false,
  pendingLink: false,
};

function errorCode(error: unknown): string {
  if (typeof error === "object" && error !== null && "code" in error) {
    const code = (error as { code: unknown }).code;
    return typeof code === "string" ? code : "";
  }
  return "";
}

function retainedGoogleCredential(error: unknown): OAuthCredential | null {
  if (typeof error !== "object" || error === null) {
    return null;
  }
  return GoogleAuthProvider.credentialFromError(
    error as Parameters<typeof GoogleAuthProvider.credentialFromError>[0],
  );
}

export class FirebaseAuthSession implements AuthSession {
  private pending: OAuthCredential | null = null;
  private generation = 0;
  private latest: AuthAction | null = null;
  private accountUid: string | null = null;
  private accountEpoch = 0;
  private readonly listeners = new Set<(state: SessionState) => void>();

  constructor(private readonly auth: Auth) {}

  private snapshot(): SessionState {
    const user = this.auth.currentUser;
    const uid = user?.uid ?? null;
    if (uid !== this.accountUid) {
      this.accountUid = uid;
      this.accountEpoch += 1;
    }
    return {
      signedIn: user !== null,
      emailVerified: user?.emailVerified === true,
      pendingLink: this.pending !== null,
      ...(user === null ? {} : { accountEpoch: this.accountEpoch }),
    };
  }

  private notify(): void {
    const snapshot = this.snapshot();
    for (const listener of this.listeners) {
      listener(snapshot);
    }
  }

  private failClosed(): void {
    this.pending = null;
    this.accountUid = null;
    this.accountEpoch += 1;
    for (const listener of this.listeners) {
      listener(SIGNED_OUT);
    }
  }

  private stale(epoch: number): boolean {
    return epoch !== this.generation;
  }

  private requireUser(): User {
    const user = this.auth.currentUser;
    if (user === null) {
      throw new AuthFlowError("invalid");
    }
    return user;
  }

  subscribe(listener: (state: SessionState) => void): () => void {
    this.listeners.add(listener);
    const stop = onIdTokenChanged(
      this.auth,
      () => this.notify(),
      () => this.failClosed(),
    );
    return () => {
      stop();
      this.listeners.delete(listener);
    };
  }

  async act(action: AuthAction, email = "", password = ""): Promise<void> {
    const epoch = ++this.generation;
    this.latest = action;
    try {
      await this.perform(action, email, password, epoch);
      if (this.stale(epoch)) {
        await this.discardStale(action);
        throw new AuthFlowError("cancelled");
      }
      this.notify();
    } catch (error: unknown) {
      if (
        error instanceof AuthFlowError &&
        error.code === "cancelled" &&
        this.stale(epoch)
      ) {
        throw error;
      }
      if (this.stale(epoch)) {
        await this.discardStale(action);
        throw new AuthFlowError("cancelled");
      }
      const mapped = this.mapError(action, error);
      throw mapped;
    }
  }

  private async discardStale(action: AuthAction): Promise<void> {
    if (this.latest !== "logout" || action === "logout") {
      return;
    }
    this.pending = null;
    if (this.auth.currentUser === null) {
      return;
    }
    try {
      await signOut(this.auth);
    } catch {
      this.failClosed();
    }
  }

  private async perform(
    action: AuthAction,
    email: string,
    password: string,
    epoch: number,
  ): Promise<void> {
    switch (action) {
      case "register": {
        const created = await createUserWithEmailAndPassword(
          this.auth,
          email,
          password,
        );
        if (this.stale(epoch)) {
          return;
        }
        await sendEmailVerification(created.user);
        if (!this.stale(epoch)) {
          this.pending = null;
        }
        return;
      }
      case "signIn":
        await signInWithEmailAndPassword(this.auth, email, password);
        return;
      case "google":
        await this.signInWithGoogle(epoch);
        return;
      case "reset":
        await this.resetPassword(email);
        return;
      case "logout":
        this.pending = null;
        await signOut(this.auth);
        return;
      case "verify":
        await sendEmailVerification(this.requireUser());
        return;
      case "reload": {
        const user = this.requireUser();
        await reload(user);
        if (!this.stale(epoch)) {
          await user.getIdToken(true);
        }
        return;
      }
      case "linkGoogle": {
        const user = this.requireUser();
        await linkWithPopup(
          user,
          new GoogleAuthProvider(),
          browserPopupRedirectResolver,
        );
        if (!this.stale(epoch)) {
          this.pending = null;
          await user.getIdToken(true);
        }
        return;
      }
      case "linkPassword": {
        const user = this.requireUser();
        if (
          user.emailVerified !== true ||
          typeof user.email !== "string" ||
          user.email.length === 0
        ) {
          throw new AuthFlowError("invalid");
        }
        await linkWithCredential(
          user,
          EmailAuthProvider.credential(user.email, password),
        );
        if (!this.stale(epoch)) {
          await user.getIdToken(true);
        }
        return;
      }
      case "completeLink": {
        const user = this.requireUser();
        const pending = this.pending;
        if (pending === null) {
          throw new AuthFlowError("invalid");
        }
        await linkWithCredential(user, pending);
        if (this.stale(epoch)) {
          return;
        }
        this.pending = null;
        await user.getIdToken(true);
        return;
      }
      default: {
        const unexpected: never = action;
        void unexpected;
        throw new AuthFlowError("invalid");
      }
    }
  }

  private async signInWithGoogle(epoch: number): Promise<void> {
    try {
      await signInWithPopup(
        this.auth,
        new GoogleAuthProvider(),
        browserPopupRedirectResolver,
      );
    } catch (error: unknown) {
      if (errorCode(error) !== "auth/account-exists-with-different-credential") {
        throw error;
      }
      if (this.stale(epoch)) {
        return;
      }
      const credential = retainedGoogleCredential(error);
      if (credential === null) {
        throw new AuthFlowError("invalid");
      }
      this.pending = credential;
      this.notify();
      throw new AuthFlowError("collision");
    }
    if (!this.stale(epoch)) {
      this.pending = null;
    }
  }

  private async resetPassword(email: string): Promise<void> {
    try {
      await sendPasswordResetEmail(this.auth, email);
    } catch (error: unknown) {
      if (RESET_SILENT_CODES.has(errorCode(error))) {
        return;
      }
      throw error;
    }
  }

  private mapError(action: AuthAction, error: unknown): AuthFlowError {
    if (error instanceof AuthFlowError) {
      return error;
    }
    const code = errorCode(error);
    if (code === "auth/credential-already-in-use") {
      this.pending = null;
      this.notify();
      return new AuthFlowError("link_failed");
    }
    if (POPUP_CANCELLED_CODES.has(code)) {
      this.notify();
      return new AuthFlowError("cancelled");
    }
    if (RETRYABLE_CODES.has(code)) {
      this.notify();
      return new AuthFlowError("retry");
    }
    if (action === "completeLink") {
      this.pending = null;
    }
    this.notify();
    return new AuthFlowError("invalid");
  }
}
