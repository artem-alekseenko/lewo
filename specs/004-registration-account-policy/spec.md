# Feature Specification: Registration and Account Policy

**Feature Branch**: `004-registration-account-policy`
**Created**: 2026-10-08
**Status**: Ready for planning
**Input**: Registration, Firebase authentication and audited account policy for Lewo.

This is a new feature. Features 001–003 and historical execution/RC records are not
reopened. Source: `artifacts/rollout/policy-principal-producer-handoff.md`.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Register and enter guided onboarding (Priority: P1)

A visitor signs in with Google or registers/signs in with email/password, verifies email,
accepts exact Terms and acknowledges exact Privacy Notice, and explicitly represents
“Мне исполнилось 18 лет”. Independent optional choices default to false.

**Independent Test**: Before cutoff, a verified account with current required evidence
becomes eligible through the policy provisioning port before its first onboarding call.
Missing email verification, age representation, or required evidence never permits entry.

**Acceptance Scenarios**:
1. Verified + approved documents + acceptance + adult representation before cutoff → eligible.
2. Bare verified token → consent_required; unavailable registry → policy_unavailable.
3. Denying both optional choices leaves eligibility unchanged.
4. An unverified email never becomes eligible, including after policy acceptance.

**Measurable Acceptance Criteria**: AC-US1: every positive and negative fixture returns
the specified bounded result; zero onboarding requests precede eligible synchronization.

### User Story 2 - Manage access and required evidence (Priority: P1)

The owner administers beta and manual entitlements with audited, non-interactive commands.
Users review current requirements, change optional choices, and withdraw evidence.

**Independent Test**: Exercise before/exactly-at/after cutoff; active/future/expired/revoked/
indefinite grants; missing/outdated/withdrawn versions. Required withdrawal fails closed
synchronously. Changes reach effective authorization within 300 seconds.

**Acceptance Scenarios**:
1. At `2026-12-30T21:00:00Z` beta ceases; only an active entitlement allows access.
2. Indefinite grant has no fabricated end date; revoke removes entitlement access.
3. Missing/conflicting/invalid business state produces unavailable, never allowed.
4. Lost responses, crashes and concurrent sync preserve one ordered decision history.

**Measurable Acceptance Criteria**: AC-US2: 100 concurrent same-principal synchronizations
never apply a stale revision; every grant/revoke is enforced within 300 seconds.

### User Story 3 - Recover and link authentication (Priority: P1)

Users resend verification, reset passwords, sign out and link Google/password credentials
after proving control of the existing Firebase account. Errors do not disclose account data.

**Independent Test**: Fake-provider/browser fixtures cover both linking directions,
collision, cancellation, incorrect existing credentials, logout and account switching.

**Acceptance Scenarios**:
1. Collision requires authenticating the existing account before explicit linking.
2. Two Firebase subjects are never merged because emails match.
3. Logout/account change hides prior account state immediately.

**Measurable Acceptance Criteria**: AC-US3: all flows work by keyboard with visible focus,
labelled inputs, announced errors and zero sensitive offline persistence.

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001**: Google and email/password registration/sign-in, verification/resend, reset,
  logout and explicit credential linking; exclude Email Link and `/auth/email-link`,
  Facebook, Apple and Twitter. Preserve provider-neutral AuthTokenProvider.
- **FR-002**: Backend verifies JWT locally using public certificates for `lewo-prod`;
  issuer/subject come exclusively from verified request extensions. Policy routes work
  before ProductUser mapping. Verified email is necessary but insufficient for access.
- **FR-003**: Registry records purpose, exact version/digest, effective time, locale/source,
  applicability and required/optional classification. Require Terms acceptance, Privacy
  Notice acknowledgement and explicit 18+ representation without date of birth.
- **FR-004**: Immutable acceptance/withdrawal events derive current evidence; optional
  analytics/non-essential cookies and marketing email are independent and never block access.
  Do not initialize analytics or marketing delivery.
- **FR-005**: Owned versioned/audited beta state ends initially at `2026-12-30T21:00:00Z`.
  PostgreSQL time is authoritative. At/after cutoff require active manual entitlement.
  Missing/conflicting/invalid policy produces ProductAccessDecision::Unavailable.
- **FR-006**: Explicit starts_at and either ends_at or indefinite; audited grant/revoke,
  status, no default duration. Revocation and grant propagation ≤300 seconds. Expiry
  changes access, never irreversible PolicyLifecycle::Disabled.
- **FR-007**: Save an idempotent decision revision, call ProvisionPolicyPrincipal, then
  save applied status. Exact retry preserves the complete command. Serialize each principal,
  reject stale/conflicting evidence, use unique bounded policy_version and strictly newer
  decided_at for changed decisions. Crash recovery must not resurrect obsolete grants.
- **FR-008**: account_policy owns domain/application/infrastructure/interface/schema,
  migrations, repositories, audit and runtime/admin/migration roles. No direct foreign
  schema SQL. api_runtime composes only. k6 fixtures never produce production policy.
- **FR-009**: Non-interactive account_policy_admin uses separate admin URL and canonical
  issuer + UID through versioned keyed digest. Commands: open-beta status/set-end,
  grant, revoke, status with required bounded reason/operator attribution for mutations.
  Never print raw UID, email, token, passwords or key material.
- **FR-010**: TypeSpec first: read requirements/state, accept exact required versions,
  update optional choices, withdraw, synchronize. Public states: eligible,
  consent_required, subscription_required, policy_unavailable. No internal identifiers
  or sensitive failure reasons. Unknown body fields cannot supply identity authority.
- **FR-011**: Synchronize after sign-in before onboarding; never call onboarding without
  eligible. Sensitive auth/policy data stays out of IndexedDB and service worker caches.
- **FR-012**: Missing approved legal texts/controller/contact configuration fails closed.
  Fixtures are non-production only; no invented legal text or compliance/approval claims.
- **FR-013**: Accessible keyboard/focus/error flows, existing localization conventions,
  Chromium and Firefox/Edge where available; Safari/WebKit/external screen reader remain
  documented follow-ups, not implementation blockers under this instruction.
- **FR-014**: Preserve existing backend/web/architecture tests; add redaction, isolation,
  concurrency, fault, migration, contract and browser tests on Rust pin and Node 26.14.0.
- **FR-015**: Preserve canonical `https://lewo.app`; www redirect-only; immutable build
  binds Firebase authDomain/projectId/appId from user instruction, protected API key.
  No extra Firebase products/config fields, runtime web config or service-account JSON.
- **FR-016**: Export/deletion/retention contributions for owned personal data, bounded
  telemetry and abuse controls. No IP/device fingerprint consent evidence.

### Key Entities

PolicyPrincipalKey (versioned keyed digest), BetaRevision, DocumentVersion,
AcceptanceEvent, WithdrawalEvent, ManualEntitlementRevision, DecisionRevision,
DecisionApplicationAttempt. Raw Firebase subject exists transiently at verified boundary.

## Domain Model Impact *(mandatory)*

**Affected Concepts**: Account policy and independent access/required consent decisions.
**Invariants**: DM-001: only applied Allowed + Satisfied yields eligible. DM-002: beta
interval is end-exclusive. DM-003: exact evidence includes version and digest. DM-004:
history is append-only except applied/retry bookkeeping. DM-005: adult experiment
eligibility always Unknown without adult evidence. DM-006: email never identifies ProductUser.
**Learning Subject Impact / LearningUnit Readiness**: N/A; no learning data change.

## Failure Modes *(mandatory)*

| ID | Trigger | Required Behavior | Data Integrity | Retry or Fallback | User-Visible Result |
|----|---------|-------------------|----------------|-------------------|---------------------|
| FM-001 | Invalid/missing token | Authenticate first | No policy mutation | Sign in | Existing bounded auth error |
| FM-002 | Missing/unapproved/conflicting registry or beta | Fail closed | Preserve evidence | Correct configuration | policy_unavailable |
| FM-003 | Unverified email, missing/outdated/withdrawn evidence | Deny required consent | Preserve history | Verify/reaccept exact current versions | consent_required |
| FM-004 | No active entitlement at/after cutoff | Deny access | Lifecycle stays Active | Audited grant | subscription_required |
| FM-005 | Port/DB failure or crash | Never report eligible | Persist revision before port | Exact retry; expired attempts recorded then superseded | policy_unavailable |
| FM-006 | Concurrent mutation or operation ID reuse | Serialize/reject conflict | No lost/duplicate event | Reload exact requirements | Bounded conflict/unavailable |
| FM-007 | Provider collision | Require existing-account proof | No internal merge | Explicit linking | Safe recovery guidance |
| FM-008 | Offline/unknown account | Block policy-dependent calls | Hide prior partition | Reconnect and sync | Safe retry UI |

## Contract and Compatibility Impact *(mandatory)*

Canonical source: `specs/004-registration-account-policy/contracts/main.tsp`; additive
`/api/v1/account-policy` surface. Reuse pinned TypeSpec toolchain, generate OpenAPI and
compatibility fixtures before consumers, CI regeneration detects drift. Existing v1
onboarding wire shapes remain supported; prior-major support remains 180 days.
Backend owns requirement order, classifications and decisions; client owns auth SDK
interaction, form layout, focus, local transient state. Only allowlisted purposes/actions
and safe document source references are rendered. Unknown required data fails closed;
future native consumers share contracts, not Vue implementation.

## Offline Behavior *(mandatory)*

Registration/policy are online-only because they require live decisions. Stable client
operation IDs make exact mutation retries idempotent; changed payload reuse conflicts.
No persisted pending consent operations or auth/policy cache. Server responses no-store.
PostgreSQL time controls policy boundaries; browser time never extends authorization.
Existing onboarding offline behavior remains account-bound and server-authorized on replay.

## Security, Privacy, and Child Safety *(mandatory)*

Verified principal owns only its own evidence; runtime cannot administer grants/documents,
admin cannot provision identity, migration authority is separate. Validate bounds before
mutation, reuse ingress limits and add principal-scoped bounds before ProductUser exists.
Required audit covers beta, document publication, evidence, grant/revoke and decision retries.
Data export excludes secrets and other owners. Deletion contribution erases/de-identifies
within 30 days active/90 days backups; security audit retention 365 days, logs 60, traces 14,
centrally configured. Evidence retention/legal inventory require owner approval before
production; no speculative legal retention claim. Separate threat/privacy analysis is
required for consent records. No child/parent/teacher access; adult representation is not
verified age evidence. Voice/generated content/AI prompt data: N/A, none collected.

## Observability Requirements *(mandatory)*

Correlated structured logs/traces and bounded outcome/latency/retry counters; no raw
subject/email/token/password/evidence payload, SQL error or key material. Alert after
5 consecutive sync failures or >5% failures in ≥20 attempts/24h. IDs never metric labels.
No paid operations or experiment exposure are introduced.

## AI and Infrastructure Cost Impact *(mandatory)*

AI capabilities/stages/schemas/checks/evaluation/operation records/provider replacement:
N/A; feature invokes no AI/media. Paid-operation attribution: N/A, manual entitlement
does not charge anyone. Existing ≤USD100/month budget at ~1,000 users remains the envelope;
reuse the modular monolith/PostgreSQL with no new deployed services.

## Experiment Impact *(mandatory)*

A/B remains disabled; no assignments/exposure, feature activation or adult evidence.
Registration 18+ representation never changes Unknown adult experiment eligibility.

## Accessibility and Localization *(mandatory)*

Web only; future native clients consume platform-neutral contracts. Label and associate
errors with inputs; visible focus, heading focus on transitions and error summary focus;
native buttons/checkboxes and autocomplete. Existing locale/direction/NFC conventions;
opaque versions/digests untouched, dates localized only for display. Browser keyboard and
automated accessibility evidence maps to AC-US3/FR-013. No pronunciation/media controls.

## Test Strategy *(mandatory)*

| Risk or Requirement | Test Type | Fixture, Dataset, or Matrix | Required Evidence |
|---------------------|-----------|-----------------------------|-------------------|
| FR-003..007, DM-001..005 | Domain/property | Cutoff ±1µs/exact, all entitlements/evidence states | Exact bounded decisions |
| FR-002,007,008 | DB/fault/concurrency | 100 same-principal syncs, response loss, crash phases, expired retry | No stale/duplicate grants; port only |
| FR-008,009,016 | Migration/security | Runtime/admin/migration privilege matrix, foreign schemas, CLI/log capture | No privilege/leakage regression |
| FR-010,014 | Contract/consumer | Generated v1 valid/invalid/unknown-field fixtures | Reproducible generation, matching clients |
| FR-001,011,013 | Browser/accessibility/offline | Google/password, verification/reset, linking/collision, logout/keyboard | No early onboarding or sensitive persistence |
| FR-006,014 | Time/load/regression | Grant/revoke TTL, 25 concurrent sessions for 5min, old suites | ≤300s propagation, p95 screen/p99 sync ≤2s |
| FR-012,015,016 | Architecture/restore/rights | Empty registry, image, own-schema restore/export/deletion | Fail closed and owner isolation |

Omitted: AI/media/A-A/native UI tests (no such work); live production OAuth and deployment
validation (explicitly prohibited). Local fixtures do not certify production gates.

## Migration Requirements *(mandatory)*

Add owned schema and capability roles through explicit migration ledger, never startup
migration. Preserve prior schemas/data; no approved legal document seed. Initial beta
revision is audited business data with exact UTC cutoff. Contracts precede consumers.
Deploy only a future new immutable RC after review; old T297 image is stale. Rollback
preserves evidence and stops writes if incompatible, no destructive down migration.
Test empty install, reapply/checksums, role isolation and isolated backup/restore.

## Success Criteria *(mandatory)*

- **SC-001**: Every access/consent/time fixture passes; zero bare-token admissions.
- **SC-002**: Every grant/revoke enforced within 300 seconds, including idle clients.
- **SC-003**: 100 concurrent syncs and every crash phase preserve ordered idempotent history.
- **SC-004**: Zero sensitive values in captured CLI/log/error/offline artifacts; keyboard
  completion has zero traps and all controls labelled.
- **SC-005**: At 25 concurrent sessions over 5 minutes, p95 requirements display and p99
  synchronization finish within 2 seconds, excluding external provider interaction.

## Assumptions

Owner is sole operator initially; operator ID is required but final convention is a
production prerequisite. Approved legal documents, controller/contact, deletion/disable/
reactivation UX, support email and OAuth publication are owner gates, not implementation
blockers. Firebase Authorized domains and linking configuration already exist; the handoff
instruction to add lewo.app is fulfilled per user input. No external admin actions,
deployment/VPS/DNS/TLS/Vault/Ansible/push/config-cherryserver edits are authorized.
