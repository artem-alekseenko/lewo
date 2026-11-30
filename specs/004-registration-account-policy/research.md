# Research

## Identity and policy boundaries

Decision: allowlist verified email_verified boolean only (missing=false); never email.
Existing verifier validates signatures before principal construction. Policy routes must
skip ProductUser resolution; protected product requests also refresh policy. Client-only
gating is bypassable and periodic workers cannot synthesize verified principals.

## Durable retries

Decision: per-principal PostgreSQL session advisory lock on a connection closed on drop;
persist complete revision before port call, then applied/retry bookkeeping. Live verified
principal supplies identity without persisted UID. Retry identical unexpired commands;
record expired revision as superseded then create a strictly newer revision. Re-evaluate
after pending replay so withdrawal/revoke cannot return eligible. DB clock is authoritative;
clock skew/nonadvancing timestamps fail closed. Validity ≤240s and all future boundaries.
Alternatives: one transaction loses pre-port durability on crash; process mutex cannot
serialize across processes; refreshing a stale command in place breaks exact retry.

## Storage and digest

Decision: additive 5xxx migrations; append-only business/event history, separate runtime/
admin/migration grants, explicit architecture inventories. HMAC-SHA256 v1 over purpose and
length-framed exact issuer/subject with a domain-separated key derived from protected
operation-digest material; same encoder in CLI. No email identity or foreign schema SQL.

## Web research

The [feature 010 Firebase persistence decision](../010-firebase-tab-session/spec.md)
supersedes this feature's memory-only Firebase Auth decision. `initializeAuth` uses
`browserSessionPersistence` to keep Firebase-managed session state in `sessionStorage`.
Sign-in survives a reload in the same tab, a fresh independent tab starts signed out,
and reloading after explicit sign-out stays signed out. Google sign-in still uses a
popup to avoid redirect credential persistence.

Application-managed credentials, client-side account-policy state, and in-progress
provider linking state (including pending collision credentials) remain memory-only.
Sensitive auth and policy data stay out of IndexedDB and service-worker caches.
The app gate waits for the first Auth snapshot and synchronizes policy before
mounting OnboardingView for an eligible account. When OnboardingView unmounts on
logout or account switch, it marks the prior account partition uncertain. Generation
fencing discards stale asynchronous replies. Preserve AuthTokenProvider downstream.

To link after a collision, sign in with the existing provider and explicitly call
linkWithCredential. credential-already-in-use never merges/deletes accounts. Firebase
may auto-link authoritative Google email; internal identity still exact issuer/subject.
Sources: https://firebase.google.com/docs/auth/web/account-linking,
https://firebase.google.com/docs/auth/web/google-signin,
https://firebase.google.com/docs/auth/web/auth-state-persistence and installed SDK types.
Provider smoke is still required before production, including documented linking issues.

modern-web-guidance guides autofill-sign-up-form and autofill-sign-in-form: native forms,
labels/buttons, email type/username autocomplete, new-password/current-password, required
fields, paste allowed, focus/error association. No extra UI dependency.

## Clarification coverage

Zero questions. Scope/domain/interaction/nonfunctional/integration/failure/constraints/
terminology/completion clear. Owner legal/controller/contact/operator/lifecycle inputs
are explicitly deferred production gates; fail-closed implementation is authorized.
