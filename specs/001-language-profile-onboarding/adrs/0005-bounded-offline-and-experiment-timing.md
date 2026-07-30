# ADR 0005: Bounded Offline Completion and Experiment Timing Evidence

- **Status**: Accepted
- **Date**: 2026-07-19
- **Decision owners**: Web, backend, security, and experimentation architecture
- **Related requirements**: AC-US3-003 through AC-US3-007, AC-US4-001 through
  AC-US4-005, FR-EXP-006 through FR-EXP-017, FR-OFF-001 through FR-OFF-011,
  FR-SEC-005 through FR-SEC-007, DM-009, DM-010, DM-012, RISK-010, RISK-011,
  RISK-016 through RISK-018

## Context and evidence

One compatible onboarding completion must survive temporary disconnection without
duplicating or leaking a profile. Assignment, document receipt, and cache storage must not
count as exposure. An offline exposure may enter experiment analysis only when the server
can derive `canonicalExposureAt` from server-anchored evidence rather than trusting client
wall-clock time or substituting delayed receipt time.

The web platform offers a monotonic elapsed-time clock during one browsing context, but it
does not offer cross-browser trusted hardware attestation of arbitrary render time. A
browser can report an elapsed value dishonestly. This experiment is low-stakes product
telemetry and never uses exposure timing for authentication, consent, age, authorization,
payment, or profile validity. The technical meaning of “verifiable” must therefore be
explicit rather than overstated.

The approved slice allows one pending mutation per active onboarding session, a 24-hour
screen cache, a seven-day operation lifetime, and at most 10 exposure delivery attempts
within seven days. It expressly rejects a generalized offline or analytics platform.

## Decision

Use an authenticated server time anchor plus a bounded client monotonic elapsed duration
for experiment timing, and a first-party account-partitioned IndexedDB store for the one
offline mutation and related exposure. The mechanisms are feature-specific.

### Timing anchor

Every experiment-bearing `ScreenDocument` carries a compact JWS using HS256 with a
dedicated symmetric key ring whose secrets are at least 256 bits. The verifier requires a
distinct `typ` value of `lewo-onboarding-time-anchor+jwt`, fixed internal issuer and
audience, a version and purpose, and no algorithm negotiation. This verifier is separate from the
Firebase RS256 verifier.

The signed claims bind:

- a random anchor ID and server `anchoredAt`;
- document ID, issue time, and 24-hour document expiry;
- onboarding session and correlation IDs;
- experiment ID/version, assignment ID, and assigned variant;
- the supported screen schema/allowlist versions; and
- the evidence deadline, set no later than seven days after the document's latest valid
  render time.

The token contains no bearer credential, external subject, selected language, date of
birth, or other direct personal value. The signing key and active key ID come from
Ansible-managed secrets. The backend retains active and previous verification keys for at
least nine days: the 24-hour document window plus seven delivery days plus one day of
operational margin. Verification keys are purpose-limited and never shared with Firebase
or another token class.

When the assigned required content first becomes visible, present in the accessibility
tree, and operable, the client records its current monotonic `performance.now()` relative
to the value captured when it accepted the anchored document. It sends the unchanged
opaque anchor, a non-negative integral elapsed duration, render evidence fields, and a
diagnostic `occurredAt`. Reload, browser restart, sleep behavior outside the accepted
bounds, or loss of the original monotonic baseline yields `clock_discontinuity` and never
falls back to wall time.

For every exposure, the server verifies the JWS signature, key, type, issuer, audience,
purpose, all request bindings, assigned variant, and document/evidence bounds, then
computes `candidate = anchoredAt + elapsed`. If receipt occurs before document expiry and
`receivedAt - candidate` is between negative two seconds and positive 30 seconds, the
event is `online_received` and `receivedAt` is canonical. Otherwise it is
`offline_anchored` only when the candidate is no later than receipt plus the fixed
two-second serialization/timestamp-precision tolerance and no more than seven days before
receipt; the candidate is canonical. A valid canonical value is stored as `counted`;
otherwise the immutable event is stored `diagnostic_only` with a bounded reason such as
invalid anchor, binding mismatch, out-of-range elapsed, expired evidence, or clock
discontinuity. `occurredAt` never substitutes, and `receivedAt` is not used outside the
bounded online classification.

“Verifiable server-anchored timing evidence” in this release means that the server proves
the anchor and all experiment/session bindings and bounds the client-reported monotonic
delta. It does not prove that a malicious browser reported the true render instant. That
limitation is accepted because the value is used only for aggregate low-stakes experiment
analysis. If trusted render attestation becomes a requirement, ordinary supported web
browsers cannot satisfy it and the experiment must exclude offline exposures or adopt a
separately reviewed attestation platform.

The first ingestion result for an event ID is final. Exact retries replay it; changed
payload reuse rejects; a later retry or event cannot upgrade a diagnostic-only exposure.
Only the assigned variant can count, and the product counting key remains unique by
`ProductUserId`, experiment ID, and experiment version.

### Bounded client persistence and synchronization

The Vue client uses `idb` 8.0.3 as a small typed wrapper over IndexedDB. One partition is
keyed by the exact pair `(AccountBindingId, OnboardingSessionId)` from a schema-valid
server response (ADR 0007). It may hold:

- one compatible `ScreenDocument` and its catalogue snapshot until document expiry;
- one server-preauthorized, client-generated `OperationId`, canonical mutation payload,
  and operation expiry; and
- the related exposure event with its original event ID, anchor, attempt count, and
  seven-day deadline.

No JWT, refresh token, Firebase UID, `ProductUserId`, raw external subject, trust key,
password, or unrelated profile history is stored. On a newly resolved `AccountBindingId`
that differs from the open partition, authentication-principal change, sign-out, or
account ambiguity, the client immediately closes and hides the prior partition and
requires online server re-resolution before reopening any pending work. It never guesses
account equality from a Firebase UID or an old binding. The server independently enforces
operation ownership from the authenticated `ProductUserId` and returns no cross-owner
result.

A first-party service worker caches only versioned, content-hashed static application
assets. It does not cache authenticated API responses or tokens and does not perform the
mutation. The application manages reconnection because Background Sync is not uniformly
available across the required browser window.

On reconnect with a valid token for the original account, the client attempts the related
exposure first, then the profile mutation. Both are independently idempotent. Exposure
delay or terminal failure never blocks or rolls back a valid profile save. A stale profile
version remains an explicit conflict; the client displays recovery and never automatically
merges or applies last-write-wins. Pending data is purged on terminal completion, operation
expiry, attempt/deadline exhaustion, deletion instruction, or account-policy invalidation.
Central lifecycle configuration applies the 90-day analytics/deduplication, 30-day active
deletion, and 90-day backup deletion limits to corresponding server records.

IndexedDB is not presented as protection from same-origin script execution. The design
minimizes stored data, uses a strict same-origin Content Security Policy, forbids remote
scripts in screen documents, and avoids client-side “encryption” whose key would be
available to the same compromised origin.

### Assignment and outcome decision

Feature enablement remains separate from experiment assignment. For a confirmed eligible
adult without a persisted assignment, hash a length-prefixed tuple of `ProductUserId`,
experiment ID `language-profile-onboarding-layout`, version `1`, and deterministic-rule
version with SHA-256, map it to buckets `0..9999`, and apply the persisted 50/50 guided/
compact weights. Persist the chosen assignment before issuing the document; never
recompute a stored version-1 assignment after configuration changes. Users without
currently confirmed adult eligibility receive guided onboarding with no delivered
assignment or exposure. No new row is created; any older sticky row remains dormant and
is not reinterpreted.

The authoritative completion comes from the language-profile transaction's versioned
`FirstLanguageSetAcceptedV1` outbox event, not from the client completion event. At the
90-day review, analysis waits until every eligible 24-hour outcome window has matured and
relevant outbox work is drained. It compares absolute completion-rate difference with a
two-sided Newcombe-Wilson 95% confidence interval. Compact wins only with at least 100
counted exposures in each variant, observed uplift of at least five percentage points,
the interval lower bound above zero, and every approved guardrail passing. Persist the
input snapshot, algorithm version, interval, guardrails, and decision. Any other normal
result is inconclusive and guided remains the default; a protection regression stops new
experimental delivery immediately.

## Dependency rationale

Compact JWS reuses the already reviewed `jsonwebtoken` implementation while using a
strictly separate HS256 verifier, key ring, token type, issuer, audience, and purpose.
HMAC provides anchor authenticity without storing every issued token solely for
verification; issued-document metadata remains stored for authorization and audit. The
small `idb` wrapper keeps IndexedDB transactions explicit and avoids a generalized sync
framework. `performance.now()` supplies the browser's monotonic elapsed source; client
wall clock is diagnostic only. SHA-256 supplies stable assignment bucketing; the
Newcombe-Wilson calculation is a small versioned onboarding rule and does not introduce a
statistics or experimentation platform.

## Alternatives considered

- **Trust client `occurredAt`**: rejected because wall-clock skew or manipulation can move
  an exposure across the 24-hour outcome window.
- **Use delayed `receivedAt` for every offline event**: rejected because retry delay would
  bias both exposure and abandonment windows.
- **Store only server receipt and exclude every offline exposure**: safe but rejected for
  the initial design because bounded anchored evidence meets the approved low-stakes
  analysis definition and preserves the specified offline scenario.
- **Claim that browser elapsed time is cryptographic render attestation**: rejected as
  technically false. The accepted limitation is explicit above.
- **Persist every time anchor server-side without a MAC**: possible but adds lookup and
  retention pressure while still trusting the elapsed report; signed binding plus issued
  document state is simpler.
- **WebAuthn or device attestation**: rejected because it does not attest arbitrary DOM
  render time consistently across the latest two Chrome, Edge, Firefox, and Safari majors.
- **Generalized offline queue, Background Sync, or conflict merging**: rejected because
  one pending mutation and one exposure are the complete approved scope and browser
  support is inconsistent.
- **Store tokens in IndexedDB or encrypt local records with a script-held key**: rejected
  because it increases credential impact or creates misleading protection against XSS.

## Consequences

- Offline analysis has a defensible server reference and bounded delay without treating a
  client wall clock as authoritative.
- Honest browser restarts may turn an exposure diagnostic-only; onboarding and profile
  mutation still work.
- The key ring must preserve old verification keys for nine days and rotate by key ID.
- Account switching intentionally pauses pending work until online identity resolution.
- The client implements a narrow state machine rather than a reusable offline subsystem.
- Event delivery and profile mutation can finish independently and associate later through
  shared correlation fields.

## Risks and mitigations

- **Malicious elapsed-time report**: results affect only aggregate experiment telemetry,
  remain bounded by a signed anchor/document/receipt window, and never authorize product
  behavior. Diagnostic rates and A/A fixtures detect systematic differences.
- **Anchor substitution or cross-session replay**: JWS binds user session, correlation,
  document, assignment, variant, schema, purpose, and deadline; mismatches are diagnostic
  only and audited.
- **Key confusion or disclosure**: distinct type/issuer/audience/purpose, HS256-only
  verification, separate key material, non-image Ansible secrets, scheduled rotation, and
  nine-day verification retention.
- **Cross-account local disclosure**: account partitions close on identity change, values
  are hidden until online re-resolution, and the server independently enforces owner
  binding with non-enumerating denial.
- **XSS reads local profile choices**: no remote/executable screen content, strict CSP,
  dependency pinning/scanning, short bounded cache, minimum fields, and terminal purging.
- **Analytics outage blocks save**: separate event and mutation endpoints/idempotency,
  exposure-first as an ordering preference only, and a durable profile outbox ensure the
  save is not rolled back.
- **Retry bias or duplicate outcomes**: stable event/operation IDs, immutable first
  results, unique counting keys, outbox association, and completion-over-exit rules are
  exercised with delayed and repeated fixtures.

## Constitutional compliance

This decision implements Principles III, IV, VIII, IX, X, XI, XIII, and XIV. Screens
remain non-executable, assignment and exposure are distinct, server and client time are
not interchangeable, offline state is idempotent and account-bound, privacy limitations
are explicit, and the design avoids a generalized synchronization platform. The security
trust boundary, browser persistence dependency, and coordinated-client behavior are
recorded here as required by Principle XIV.

## Reversal and migration

The experiment feature flag can stop new assigned documents immediately; guided
onboarding and profile saves continue. During a key incident, rotate to a new active key,
retain uncompromised prior keys only for their remaining evidence window, and classify
unverifiable pending exposure as diagnostic-only. No profile result is rolled back.

If offline exposure is later excluded, release a contract-compatible policy version that
marks delayed events diagnostic-only while continuing to ingest old envelopes for their
seven-day retry window. If a new attestation mechanism is approved, introduce a new timing
evidence version and dual-validate fixtures before enabling it; never reinterpret stored
v1 results. IndexedDB schema changes are additive first, migrate only the active account
partition transactionally, and preserve a safe purge path. A rollback reads the prior
schema or purges incompatible pending data with a user-visible reconnect path rather than
submitting it under changed semantics.
