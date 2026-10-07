# Registration and account-policy producer handoff

**Status:** implementation task for a separate feature; not production approval  
**Target origin:** `https://lewo.app`  
**Firebase project:** `lewo-bf6da`  
**Initial delivery:** guided onboarding only; A/B assignment disabled

## Product decisions already made

- Authentication methods for the first release: Google, email/password, and Email Link.
  Facebook, Apple, and Twitter are explicitly deferred.
- During the bounded test period, every correctly authenticated account may receive
  product access after satisfying the required product-use policy.
- The open beta ends at `2026-12-31T00:00:00+03:00` (Moscow time), which is the exact
  instant `2026-12-30T21:00:00Z` in UTC. Access at that instant is no longer open-beta
  access.
- After the test period, product access is controlled by a manually managed paid-access
  entitlement. No payment provider, checkout, invoice, or billing implementation belongs
  to this task.
- The approved language catalogue is version 1; catalogue administration is not part of
  this task.
- The project owner is initially the only account-policy operator and rollout approver.
- The service is adult-only (`18+`) for the first release. Do not collect date of birth;
  registration records the user's explicit 18+ representation. Child/parent-account
  support is outside this release.
- A verified email is required before account-policy registration can become eligible.
- Grant/revoke changes must reach the effective product-access decision within five
  minutes.
- Google and email credentials must be linkable to the same Firebase user in v1; never
  auto-merge two independently created Firebase users merely because their email strings
  match.
- The canonical web origin is `https://lewo.app`. `www.lewo.app` is redirect-only because
  a DNS CNAME already exists; it is not a second application origin.
- Email Link completes at `https://lewo.app/auth/email-link`.
- Adult experiment eligibility stays `Unknown`, with no adult evidence, because A/B is
  disabled. Do not invent age evidence.

## Required reading and immutable boundaries

Read these files before designing or editing code:

- `backend/crates/identity_access/src/application/ports/provision_policy_principal.rs`
- `backend/crates/identity_access/src/application/provision_policy_principal.rs`
- `backend/crates/identity_access/src/interface/identity_runtime.rs`
- `backend/crates/identity_access/src/domain/eligibility.rs`
- `backend/crates/identity_access/src/domain/external_identity.rs`
- `backend/crates/identity_access/src/domain/product_user.rs`
- `backend/crates/api_runtime/src/http/auth_middleware.rs`
- `artifacts/rollout/policy-principal-gate.md`
- `specs/001-language-profile-onboarding/spec.md` (`FR-AUTH-004..009`, `CL-004`)

The producer MUST call `ProvisionPolicyPrincipal` and MUST NOT write any
`identity_access` table directly. A valid Firebase token alone is not positive access or
consent evidence. `backend/crates/api_runtime/src/k6_fixture.rs` and
`deploy/k6-fixture/` are non-production fixtures and MUST NOT be reused as the producer
or admin path.

## Scope

Implement a new `account_policy` capability with its own domain, application,
infrastructure, and interface layers, owned PostgreSQL schema, least-privilege runtime and
admin roles, migrations, audit trail, tests, and TypeSpec/API contracts. `api_runtime`
may compose the capability but MUST NOT own its product rules.

The capability owns:

1. registration-policy state derived from a verified Firebase principal;
2. versioned legal/policy document metadata;
3. immutable acceptance and withdrawal events;
4. the derived required-consent decision;
5. open-test and manual-entitlement access decisions;
6. idempotent decision revisions and their application status;
7. a manual entitlement administration CLI and audit records.

It does not own billing, payments, catalogue administration, experiment activation, age
collection, or direct writes to another module's schema.

## Authentication and registration flow

Implement accessible web flows for:

- Google sign-in;
- email/password sign-up, sign-in, verification, password reset, and safe errors;
- Email Link send and completion, with the recommended callback
  `https://lewo.app/auth/email-link`.

Add `lewo.app` to Firebase authorized domains through deployment configuration. Email
Link uses `handleCodeInApp: true`; do not place an email address in its redirect URL.
Preserve the provider-neutral downstream `AuthTokenProvider` boundary. Never log or
persist passwords, bearer tokens, raw Firebase UID, or email addresses in telemetry,
offline IndexedDB, service-worker caches, or public error envelopes.

An authenticated account-policy sync route must be callable before a `ProductUser`
mapping exists. Trust issuer and subject only from the verified request extension; never
accept them as trusted request-body fields.

## Access policy

Store access-policy state in the owned `account_policy` PostgreSQL schema as versioned,
audited business data. Ansible, Compose environment, and release metadata MUST NOT own
the beta cutoff, an access-mode switch, legal-document versions, or entitlements.

The active open-beta record ends at the exact instant `2026-12-30T21:00:00Z`. At and
after that instant, only an active manual entitlement can allow product access. A
missing, conflicting, or invalid active policy returns
`ProductAccessDecision::Unavailable`. Use database time for boundary decisions and a
bounded decision TTL/refresh threshold of no more than five minutes.

- In `open_test`, an authenticated user is `Allowed` only before the configured end
  instant. `valid_until` cannot exceed that instant.
- In `manual_subscription`, a user is `Allowed` only while a non-revoked manual
  entitlement is active. Unpaid or expired is `Denied`, not a terminal lifecycle state.
- Subscription expiry MUST NOT use `PolicyLifecycle::Disabled`, because that lifecycle
  transition is intentionally irreversible.
- A changed decision receives a unique bounded `policy_version` and a strictly newer
  `decided_at`. Exact retries reuse the complete command and produce `Unchanged`.
- Never return `eligible` until `ProvisionPolicyPrincipal` confirms
  `Created`, `Updated`, or `Unchanged`.

Persist an idempotent account-policy decision revision before calling the port, then
record its applied state. Retry the exact revision after failures. Serialize concurrent
sync for the same subject key.

## Manual paid-access stub

Provide a production-safe non-interactive `account_policy_admin` binary with a dedicated
least-privilege database URL and these commands:

```text
open-beta status
open-beta set-end --ends-at RFC3339 --reason TEXT
grant  --firebase-uid UID --starts-at RFC3339 (--ends-at RFC3339 | --indefinite) --reason TEXT
revoke --firebase-uid UID --reason TEXT
status --firebase-uid UID
```

The initial audited open-beta record uses
`--ends-at 2026-12-30T21:00:00Z`. Updating it creates a new policy revision; it never
rewrites or deletes the previous audit record and never requires application deployment.

`--ends-at` and `--indefinite` are mutually exclusive and one is required. There is no
implicit default duration. An indefinite entitlement remains active until an audited
revoke; it is not represented by a fabricated far-future timestamp.

The CLI resolves the canonical issuer `https://securetoken.google.com/lewo-bf6da` and
Firebase UID into a versioned keyed digest. Avoid storing or printing the UID where it is
not operationally required. Audit operator id, bounded reason, timestamps, and previous
and new state. The CLI writes only through `account_policy` application/repository code;
it never provisions synthetic identities or writes `identity_access` tables.

Provisioning occurs on the next authenticated policy sync using the live verified
principal. Document the maximum entitlement-revocation propagation interval implied by
the policy TTL.

## Consent and policy model

Do not implement one mandatory "agree to everything" checkbox and do not invent legal
text. Model a versioned registry with:

- stable document/purpose id, version, digest, effective instant, locale/source reference,
  applicability and required/optional classification;
- immutable acceptance event bound to the exact version and digest;
- immutable withdrawal event;
- a derived current decision.

At minimum, keep these concerns independent:

- acceptance of Terms of Service where required for the contract;
- delivery/acknowledgement of the Privacy Notice (do not falsely label all necessary
  processing as consent);
- optional analytics/non-essential cookie choice;
- optional marketing-email opt-in and withdrawal.

`RequiredConsentDecision::Satisfied` means every currently required exact policy version
is accepted and not withdrawn. Missing/outdated/withdrawn evidence is `Unsatisfied`;
configuration or data-source failure is `Unavailable`. Optional marketing or analytics
choices MUST NOT block product use.

Use a conservative privacy baseline globally, but do not claim legal compliance until
the owner has supplied and approved the actual controller/business identity, contact
details, privacy/terms text, processing inventory, cookie inventory, retention policy,
and jurisdiction matrix. Add export/deletion/retention contributions for producer-owned
data. Do not collect an IP address or device fingerprint merely as consent evidence.

## Required API behavior

Define contracts before implementation. The exact paths may be selected in the new
feature plan, but the surface must include:

- read current requirements and bounded account access state;
- accept exact required policy versions and synchronize policy;
- withdraw a choice and synchronously fail closed where it was required;
- return only bounded states such as `eligible`, `consent_required`,
  `subscription_required`, or `policy_unavailable`.

The frontend must synchronize policy after sign-in and before the first guided request.
It must not call the onboarding API while the account-policy result is not `eligible`.

## Tests and acceptance

Cover at least:

- open test before, exactly at, and after its end;
- active, future, expired, and revoked manual entitlements;
- current, outdated, missing, and withdrawn required versions;
- dependency/configuration unavailable paths;
- verified-principal-only trust and absence of bare-token inference;
- unique revisions, exact retry, stale/conflict handling, crash recovery, and concurrent
  first synchronization;
- runtime/admin/migration role separation and module SQL-boundary checks;
- grant/revoke/status CLI behavior without secrets or UID leakage;
- keyboard, focus, accessible errors, Google/password/Email Link flows, and provider
  account-collision behavior;
- token, UID, email, and evidence redaction;
- preservation of all existing identity, migration, architecture, backend, and web suites.

T325 may be amended only after real users authenticate, accept approved exact versions,
and the producer reliably provisions `Allowed + Satisfied` only through
`ProvisionPolicyPrincipal`. Do not flip the gate based solely on unit tests or this task
description.

## Owner decisions still required

Before final production behavior, obtain explicit answers for:

1. exact approved legal documents, versions, controller identity, and support/privacy
   contact;
2. operator-id convention for the sole initial admin;
3. account deletion, disablement, and reactivation UX.
