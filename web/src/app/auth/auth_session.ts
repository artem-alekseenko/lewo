/**
 * Provider-neutral interactive authentication; no UID/email leaves the adapter.
 * A superseded in-flight operation rejects with {@link AuthFlowError} code
 * `cancelled` and must not be treated as success.
 */
export type SessionState = { signedIn: boolean; emailVerified: boolean; pendingLink: boolean };
export type AuthAction = "register" | "signIn" | "google" | "verify" | "reload" | "reset" | "logout" | "linkGoogle" | "linkPassword" | "completeLink";
export interface AuthSession {
  subscribe(listener: (state: SessionState) => void): () => void;
  act(action: AuthAction, email?: string, password?: string): Promise<void>;
}
export class AuthFlowError extends Error {
  constructor(readonly code: "collision" | "cancelled" | "retry" | "invalid" | "link_failed") {
    super(code);
    this.name = "AuthFlowError";
  }
}
