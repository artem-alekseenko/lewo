# Identity and access

Prefix `IDA`. This module describes how a request is authenticated, how an external identity becomes a product user, which account
states deny access, how ownership is derived, and how the web client keeps its Firebase session. Coverage:
[`001.md`](../../specs/031-current-state-baseline/coverage/001.md) (rows with `AUTH` and `OWN`, ADR-0004, ADR-0007) and
[`010.md`](../../specs/031-current-state-baseline/coverage/010.md).

The backend code is in `backend/crates/identity_access`; the HTTP boundary is in `backend/crates/api_runtime/src/http`. Rate limits and
input limits of the HTTP boundary belong to security in delivery and operation.

## Bearer token

- **IDA-001**: Every protected request carries exactly one `Authorization: Bearer` value. The JWT credential is at most 16 KiB; the
  header value may be longer by the seven bytes of the `Bearer ` framing, so a 16 KiB JWT reaches the verifier. A missing value returns
  `authentication_required`. A malformed or oversized header is rejected before the token is verified.
- **IDA-002**: The backend verifies a Firebase ID token locally. The header `alg` is exactly `RS256` and `kid` is non-empty. `kid` is
  resolved only against keys fetched from the fixed Google certificate endpoint; `jku`, `x5u` and other key locations in the token are
  ignored. The signature is checked before claims are used.
- **IDA-003**: `aud` equals the configured Firebase project ID and `iss` equals `https://securetoken.google.com/<project-id>`. `sub` is
  non-empty and at most 128 characters. `exp`, `iat` and `auth_time` are integers; `iat` and `auth_time` in the future are rejected; an
  optional `nbf` is enforced. Server time is used with zero leeway.
- **IDA-004**: A token whose signature and trust claims are valid but whose `exp` has passed returns `token_expired`. Every other rejected
  token, including Firebase emulator and custom tokens, returns `invalid_token` with one bounded shape. No identity mapping or profile
  operation happens after any of these results.
- **IDA-005**: Signing keys are cached for the HTTP `max-age` minus `Age`, at most 24 hours. Each cached set has a scheduled refresh time
  before its hard expiry. Before the scheduled refresh time, an unknown `kid` is `invalid_token` without a network request. From the
  scheduled refresh time on, a request starts one single-flight refresh and resolves the `kid` against the new set when it succeeds. When
  that refresh fails before hard expiry, a known `kid` stays usable and an unknown `kid` returns `authentication_unavailable`; further
  refresh attempts are suppressed for 60 seconds. After hard expiry without a new set, protected requests return
  `authentication_unavailable`. The difference from ADR-0004 is open in
  [`differences.md`](../../specs/031-current-state-baseline/coverage/differences.md).
- **IDA-006**: The backend does not call Firebase on each request. A revocation or disablement at Firebase takes effect when the ID token
  expires; the local account state of IDA-013 applies on every request.
- **IDA-007**: Domain code, application ports and public contracts are provider-neutral. Firebase types stay in the Firebase adapter, which
  returns a verified principal with the exact issuer, the subject and an allowlist of claims.

## Product user

- **IDA-008**: An external identity is the exact pair of issuer and subject. `ProductUserId` is a server-generated UUID version 4 and is not
  derived from the external identity.
- **IDA-009**: The first access with allowed product access and satisfied required consent creates one product user and one mapping in one
  transaction, also under 100 concurrent requests. Later access resolves the same user. Adult experiment eligibility is not a condition.
- **IDA-010**: Resolution evaluates in this order: authentication, account lifecycle, product access, required consent, the deleted-identity
  tombstone, the mapping. A denial at one step skips every later step.
- **IDA-011**: Denied product access returns `identity_not_mappable`. Unsatisfied required consent returns `consent_required`. Unknown or
  unavailable product access or required consent, or a missing policy principal, returns `eligibility_unavailable` with the decision kind
  `product_access` or `required_consent`. None of these creates a user, a mapping, a profile change or an experiment assignment.
- **IDA-012**: Adult experiment eligibility is evaluated separately. Every state other than `confirmed` gives guided onboarding without an
  experiment assignment and never denies access.

## Account states

- **IDA-013**: A disabled account returns `account_disabled`; an account in `deletion_pending` or `deleted` returns `account_deleted`. The
  denial is written to the identity audit. If the audit record cannot be written, the request fails without access.
- **IDA-014**: Conflicting identity mappings return `account_access_unavailable`, leave every mapping unchanged and emit a redacted alert. A
  retry without a change stays unresolved.
- **IDA-015**: Deleting an identity writes a tombstone keyed by an HMAC digest of issuer and subject. For 180 days the tombstone blocks a new
  mapping to that identity with `account_deleted` and an audit record. The raw issuer and subject are not stored in the tombstone.

## Ownership

- **IDA-016**: Every profile read and mutation takes its owner from the authenticated product user. A read, submit, retry or pending
  operation on a resource of another owner returns `resource_not_found` and changes nothing.
- **IDA-017**: `AccountBindingId` is a server-generated UUID version 4, one per language-profile head, stable while the head exists and not
  derived from `ProductUserId`. Public profile and screen bodies carry it and never carry `ProductUserId`. It grants no access by itself.

## Web session

- **IDA-018**: The web client initializes Firebase Auth once with `browserSessionPersistence`. Google popup sign-in and password sign-in use
  that one instance.
- **IDA-019**: After sign-in, a reload of the same tab keeps the account. A new independent tab starts signed out. A reload after sign-out
  shows the sign-in form.
- **IDA-020**: Until the first Firebase session snapshot the account gate shows a loading state and no sign-in form. An anonymous snapshot
  shows sign-in. A signed-in snapshot runs the account-policy synchronization before onboarding is mounted.
- **IDA-021**: Only Firebase keeps its own session state, in `sessionStorage` of the tab. Tokens, a pending provider-link credential and
  account-policy data stay in memory: not in Web Storage, IndexedDB, the Cache API or the service-worker cache.
