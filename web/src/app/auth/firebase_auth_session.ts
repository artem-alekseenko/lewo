import {
  GoogleAuthProvider, EmailAuthProvider, createUserWithEmailAndPassword,
  signInWithEmailAndPassword, signInWithPopup, sendEmailVerification,
  sendPasswordResetEmail, signOut, reload, onIdTokenChanged, linkWithCredential,
  linkWithPopup, type Auth, type OAuthCredential,
} from "firebase/auth";
import { AuthFlowError, type AuthAction, type AuthSession, type SessionState } from "./auth_session";

export class FirebaseAuthSession implements AuthSession {
  private pending: OAuthCredential | null = null;
  private listeners = new Set<(state: SessionState) => void>();
  constructor(private readonly auth: Auth) {}
  private snapshot(): SessionState {
    return { signedIn: this.auth.currentUser !== null, emailVerified: this.auth.currentUser?.emailVerified === true, pendingLink: this.pending !== null };
  }
  private notify() { for (const listener of this.listeners) listener(this.snapshot()); }
  subscribe(listener: (state: SessionState) => void) {
    this.listeners.add(listener);
    const stop = onIdTokenChanged(this.auth, () => this.notify(), () => listener({signedIn:false,emailVerified:false,pendingLink:false}));
    return () => { stop(); this.listeners.delete(listener); };
  }
  async act(action: AuthAction, email = "", password = ""): Promise<void> {
    try {
      const user = this.auth.currentUser;
      switch (action) {
        case "register": {
          const created = await createUserWithEmailAndPassword(this.auth, email, password);
          await sendEmailVerification(created.user); break;
        }
        case "signIn": await signInWithEmailAndPassword(this.auth, email, password); break;
        case "google": await signInWithPopup(this.auth, new GoogleAuthProvider()); break;
        case "reset": await sendPasswordResetEmail(this.auth, email); break;
        case "logout": this.pending = null; await signOut(this.auth); break;
        case "verify": if (!user) throw new AuthFlowError("invalid"); await sendEmailVerification(user); break;
        case "reload": if (!user) throw new AuthFlowError("invalid"); await reload(user); await user.getIdToken(true); break;
        case "linkGoogle": if (!user) throw new AuthFlowError("invalid"); await linkWithPopup(user, new GoogleAuthProvider()); await user.getIdToken(true); break;
        case "linkPassword":
          if (!user?.email || !user.emailVerified) throw new AuthFlowError("invalid");
          await linkWithCredential(user, EmailAuthProvider.credential(user.email, password));
          await user.getIdToken(true); break;
        case "completeLink":
          if (!user || !this.pending) throw new AuthFlowError("invalid");
          await linkWithCredential(user, this.pending); this.pending = null;
          await user.getIdToken(true); break;
      }
      this.notify();
    } catch (error: unknown) {
      const code = typeof error === "object" && error !== null && "code" in error ? String(error.code) : "";
      if (action === "google" && code === "auth/account-exists-with-different-credential") {
        this.pending = GoogleAuthProvider.credentialFromError(error as Parameters<typeof GoogleAuthProvider.credentialFromError>[0]);
        this.notify(); throw new AuthFlowError("collision");
      }
      if (action === "reset" && ["auth/user-not-found", "auth/invalid-email"].includes(code)) return;
      if (action.startsWith("link") || action === "completeLink" || action === "logout") this.pending = null;
      this.notify();
      if (error instanceof AuthFlowError) throw error;
      if (["auth/popup-closed-by-user", "auth/cancelled-popup-request"].includes(code)) throw new AuthFlowError("cancelled");
      if (code === "auth/credential-already-in-use") throw new AuthFlowError("link_failed");
      if (["auth/network-request-failed", "auth/too-many-requests", "auth/popup-blocked"].includes(code)) throw new AuthFlowError("retry");
      throw new AuthFlowError("invalid");
    }
  }
}
