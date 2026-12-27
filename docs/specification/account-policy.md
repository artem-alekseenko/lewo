# Account policy

Prefix `POL`. This module describes registration in the web client, the policy that decides whether a verified principal may use the
product, the evidence of required consent, the synchronization of the decision with identity and access, the administration of access
and the state of the legal documents. Coverage: [`004.md`](../../specs/031-current-state-baseline/coverage/004.md) (all identifiers and
ADR-0001).

The backend code is in `backend/crates/account_policy`; the HTTP routes are in `backend/crates/api_runtime/src/http/routes/account_policy.rs`;
the contract is `contracts/account-policy/main.tsp`; the web code is in `web/src/features/account`. Authentication, the product user and
the web session are in identity and access. Rate limits of the HTTP boundary belong to security in delivery and operation.

## Legal documents

- **POL-001**: No legal document is published on lewo.app. The production registry holds no approved Terms of Service and no approved
  Privacy Notice. While the closed preview of OPS-058 is on, the policy runs in the mode without documents (POL-009), so a person with
  the preview password and a verified email passes the account gate without a document. While it is off, the application bound to
  `lewo-prod` does not start (OPS-061); a process of the mode with documents over this registry would return `policy_unavailable` on every
  synchronization by POL-012. The initial migration seeds no document and the administration command of POL-023 has no command that
  publishes one.
- **POL-002**: The development drafts of the Terms of Service and the Privacy Notice written for 004 are kept with unchanged text and unapproved in
  [`docs/legal-drafts/`](../legal-drafts/). They are not served by the application and are not entries of the registry.

## Registration in the web client

- **POL-003**: The web client offers Google popup sign-in, email and password registration and sign-in, email verification and its
  resend, password reset and sign-out. Email Link sign-in, redirect sign-in, Facebook, Apple and Twitter are not offered.
- **POL-004**: When Google sign-in collides with an existing account, the pending credential stays only in memory and is linked only after
  the user has signed in to the existing account and asks to link explicitly. Two Firebase accounts are never merged because their emails
  match. A password is linked only to the verified email of the signed-in account. Provider errors and password reset for an unknown
  address do not reveal account data.
- **POL-005**: After sign-in the account gate synchronizes the account policy and mounts onboarding only when the state is `eligible`.
  When a later synchronization returns `policy_unavailable`, onboarding is unmounted. A stalled synchronization fails closed and can be retried; the result of a
  synchronization that is still pending when the user signs out is ignored.
- **POL-006**: The account forms work by keyboard: focus moves to the heading on each transition, every field has a label, errors are
  announced and associated with their field, and the error summary receives focus when synchronization fails. The consent form
  shows the exact document versions unchanged and does not show the digests; the acceptance request sends each document's purpose,
  version and digest unchanged.
- **POL-007**: The web build reads the Firebase API key, auth domain, project ID and app ID from build-time public variables. A missing or
  blank value fails closed with an error that lists the missing keys and does not contain the present values.

## Decision

- **POL-008**: The policy is evaluated for a verified principal before any product user exists. Its key is `ap1:` followed by the
  lowercase hex HMAC-SHA-256 of the length-framed issuer and subject under a key derived from protected material. The email is not part of
  the key and no raw subject or email is stored by the module.
- **POL-009**: The policy makes two independent decisions: product access is `allowed`, `denied` or `unavailable`; required consent is
  `satisfied`, `unsatisfied` or `unavailable`. The public state is `policy_unavailable` when either decision is unavailable, otherwise
  `subscription_required` when access is denied, otherwise `consent_required` when consent is unsatisfied, otherwise `eligible`. Only
  `allowed` with `satisfied` gives `eligible`. The policy is built in one of two modes, fixed for the life of the process: with documents
  or without documents. The process uses the mode without documents exactly when the closed preview of OPS-058 is on. In that mode the
  registry counts as valid for both decisions (POL-012), consent follows POL-013, and the state body lists no document. Every other rule
  of access stays, so a revision saved in one mode is checked again by the other mode on the next synchronization (POL-020): when the
  preview is switched off, a person must accept the current documents again.
- **POL-010**: The open beta ends at the end instant of the latest beta revision; the seeded revision ends at 2027-12-30T21:00:00Z. Before
  that instant access is allowed. At and after it access is allowed only with an active entitlement and denied otherwise. Without a beta
  revision, with an invalid registry or with an invalid entitlement interval access is unavailable. The time is the PostgreSQL
  `clock_timestamp()`; the time of the browser is never used.
- **POL-011**: The latest entitlement revision of a principal counts. A grant has an explicit start and either an end after the start or
  the mark indefinite; it is active from its start up to, not including, its end. A revocation or an elapsed end gives denied access; the
  lifecycle sent to identity and access stays `Active` and never becomes disabled.
- **POL-012**: A document of the registry has a purpose `terms` or `privacy`, a version, a SHA-256 digest, an effective time, a locale, a
  source URL, the applicability `all`, the mark required, an approval mark, a controller and a contact. The current document of a purpose
  is the one with the latest effective time not after now whose source belongs to the origin of POL-014. The registry is valid only when
  both current documents exist and are approved. In the mode with documents, when it is not valid, access and consent are unavailable
  and no document is shown. In the mode without documents (POL-009) the registry counts as valid for the decision, whatever it holds, and
  no document is shown.
- **POL-013**: Required consent is satisfied only when the email is verified, the current evidence of the principal holds exactly once the
  purpose, version and digest of each current document, and the representation "I am 18 or older" is given. No date of birth is collected.
  In the mode with documents a verified email alone never satisfies consent. In the mode without documents (POL-009) required consent is
  satisfied exactly when the email is verified: no document and no adult representation is required, and no acceptance is recorded; a
  new validly shaped acceptance returns HTTP 409 `operation_conflict`, and an exact retry of an earlier one records nothing.
- **POL-014**: A process binds the document origin once at start from its environment. Without a context or with `lewo-prod` only sources
  under `https://lewo.app/legal/` count. The context `lewo-test` requires the Firebase project `lewo-test` and counts only sources under
  `https://test.lewo.app/legal/`. Any other combination stops the start of the process. A request cannot change the binding.

## Evidence

- **POL-015**: Evidence is an append-only list of events per principal, each with a client operation UUID: an acceptance of exact documents
  with the adult representation, a choice of the optional analytics and marketing purposes, and a withdrawal of one purpose among `terms`,
  `privacy`, `adult`, `analytics` and `marketing`. The current evidence is the result of the events in order. An event holds no IP address
  and no device data.
- **POL-016**: A request body that is not valid JSON of the expected shape returns HTTP 400 `invalid_request`. For an acceptance this
  includes a missing or false adult confirmation, a document count other than two, and a document whose purpose is not `terms` or
  `privacy`, whose version is not 1–128 characters or whose digest is not 64 lowercase hexadecimal characters. An operation ID that is
  not a UUID or an unknown withdrawal purpose also returns HTTP 400 `invalid_request`. A validly shaped new acceptance while the
  registry is not valid, or whose two documents are not exactly the current ones, returns HTTP 409 `operation_conflict`. A repeated
  operation ID with the same event is accepted once; with a different event it returns HTTP 409 `operation_conflict`.
- **POL-017**: The optional analytics and marketing choices start as false, are independent of each other and never change access or
  required consent. The client initializes no analytics and no marketing delivery.
- **POL-018**: The adult representation never supplies adult experiment evidence. The policy always sends adult experiment eligibility
  `Unknown` without adult evidence.

## Synchronization

- **POL-019**: A synchronization holds a PostgreSQL session advisory lock for the principal on a connection that is closed, not returned to
  the pool, when it ends or is cancelled. It saves a decision revision, calls the policy-principal port of identity and access with that
  revision, and then records the attempt as applied. `eligible` is returned only after the attempt is applied. When the port fails, the
  attempt is recorded for retry and the result is `policy_unavailable`.
- **POL-020**: A saved revision that is not applied is sent again with its exact stored command when it is still valid and the fresh
  evaluation gives the same decision. Otherwise it is recorded as expired and a new revision replaces it, so a revocation, a withdrawal or
  a document change cannot bring back an older grant.
- **POL-021**: A decision revision has a unique policy version of at most 128 characters, and its decision time strictly increases per
  principal; when the clock does not advance the result is `policy_unavailable`. It is valid for at most 240 seconds and never past the
  next beta end, entitlement start or end, or effective time of a document. An applied revision with the same decision is reused while it is
  valid and does not outlast the validity of the new evaluation.
- **POL-022**: Every protected product request runs a synchronization before the product user is resolved. A state other than `eligible`
  returns HTTP 403 with the state body; a failure returns the bounded error of POL-024. A grant, revocation or withdrawal therefore takes
  effect on the next protected request, and the decision held by identity and access expires within 240 seconds.

## Administration

- **POL-023**: The command `account_policy_admin` connects with its own database URL as exactly the administration role and refuses a
  session that also has the runtime or migration role. It offers `open-beta status`, `open-beta set-end`, `grant` with a start and either
  an end or `--indefinite`, `revoke` and `status`; every change requires a reason and records the operator. The principal is given as a
  Firebase UID and turned into the key of POL-008 with the issuer of the bound origin. The output never contains a raw UID, email, token,
  password or key material.

## Interface and storage

- **POL-024**: The routes `GET /api/v1/account-policy` and `POST /api/v1/account-policy/sync`, `/accept`, `/choices` and `/withdraw` need a
  bearer token and never resolve a product user. Every response has `Cache-Control: no-store`. Only in closed preview, a successful response
  has `X-Lewo-Closed-Preview: true`. The web client requires a verified email for `eligible` in both modes. With this header it expects no
  documents. Without it the client requires both documents and adult confirmation. The state body has `state`, `emailVerified`,
  `documents`, `adultConfirmed`, `analytics` and `marketing`. An error body is only `{code}`: `invalid_request` with 400,
  `operation_conflict` with 409, `policy_unavailable` with 503. Unknown request fields are rejected, so a body cannot supply an identity.
- **POL-025**: The schema `account_policy` belongs to the migration role. The runtime role reads it, appends evidence, decisions and
  attempts, and may set only the applied and superseded marks of a decision. The administration role reads and appends beta revisions,
  documents and entitlements. Neither role may delete or truncate. The roles of this module have no right on the schemas of other modules
  and those modules have none on this schema; the crate has no SQL naming another schema.
- **POL-026**: The crate has an owner export that removes secrets and operator fields, an owner erasure that deletes the attempts,
  decisions, evidence and entitlements of one principal, and an expiry of provisioning attempts older than a configured horizon; consent
  evidence is never expired. The running service does not call these functions.
