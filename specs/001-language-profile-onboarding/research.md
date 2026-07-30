# Phase 0 Research: Authenticated Language Profile Onboarding

**Feature**: `001-language-profile-onboarding`
**Date**: 2026-07-19
**Authority**: [spec.md](spec.md), the project constitution, and the planning constraints

This document resolves the implementation choices needed to design the feature. Each
decision favors the smallest deployable system that preserves the specification's
identity, consent, idempotency, compatibility, accessibility, and experiment invariants.

## 1. Supported Toolchain and Dependency Baseline

### Decision

Use these initial production and validation versions, with exact transitive dependency
resolution committed in lockfiles and immutable container digests recorded by CI:

| Area | Selection |
|------|-----------|
| Rust | Rust 1.97.1, edition 2024 |
| Async/HTTP | Tokio 1.51.4 LTS, Axum 0.8.9, Tower 0.5.3, tower-http 0.7.0 |
| Serialization/data | Serde 1.0.228, SQLx 0.9.0, PostgreSQL 18.4 |
| Auth/network | jsonwebtoken 10.4.0 with non-default Rust-crypto/PEM features, reqwest 0.13.4 with rustls and JSON, governor 0.10.4 |
| Observability | tracing 0.1.44, tracing-subscriber 0.3.23, opentelemetry 0.32.0, tracing-opentelemetry 0.33.0 |
| Web | Node.js 24.18.0 LTS, Vue 3.5.40, TypeScript 6.0.3, Vite 8.1.5, `@vitejs/plugin-vue` 6.0.8, `vue-tsc` 3.3.7 |
| Web support | vue-i18n 11.4.6 and idb 8.0.3 |
| Contracts | TypeSpec compiler, HTTP, OpenAPI, OpenAPI 3, and JSON Schema packages, all 1.14.0 |
| Tests | proptest 1.11, testcontainers-modules 0.15, Vitest 4.1.10, Vue Test Utils 2.4.11, Playwright 1.61.1, axe-core 4.12.1, k6 2.1.x by image digest |

Application crates and web packages use compatible direct-version ranges where useful,
but Cargo.lock, package-lock files, the Rust toolchain file, and CI image digests are the
reproducibility boundary. The implementation validates licenses and advisories with
RustSec plus `cargo-deny`; JavaScript audit output is triaged rather than automatically
mutating a lockfile.

### Rationale

These are current compatible releases for the selected stack. Tokio's supported LTS
line is preferable to adopting a newer short-support line. TypeScript 6 remains the
compatible stable choice for Vue/Volar programmatic tooling while TypeScript 7 adoption
settles. The selected libraries cover only requirements already present: HTTP,
PostgreSQL, external-token verification, bounded rate limiting, localization, IndexedDB,
telemetry, and required test evidence.

### Alternatives considered

- TypeScript 7 was rejected for this slice because the Vue language-tool integration
  still has a compatibility transition to complete.
- SQLx 0.8.6 is a documented fallback only if the pre-implementation SQLx 0.9/PostgreSQL
  18 compile-and-migration spike finds a concrete incompatibility.
- An ORM was rejected because aggregate ownership and explicit locking are clearer with
  SQLx queries and transactions.
- A third-party Firebase Rust SDK was rejected because Firebase has no official Admin
  SDK for Rust and the required JWT verification path is small and auditable.

### Post-gate resolution (2026-07-20)

Pre-implementation dependency gates closed the following versions. Gate evidence lives under
`artifacts/rollout/`:

| Gate | Accepted version | Record |
|------|------------------|--------|
| SQLx / PostgreSQL 18.4 | `sqlx` = 0.9.0 | [sqlx-pg18-gate.md](../../artifacts/rollout/sqlx-pg18-gate.md) |
| jsonwebtoken | `jsonwebtoken` = 10.4.0 | [jsonwebtoken-gate.md](../../artifacts/rollout/jsonwebtoken-gate.md) |
| JSON Schema validator | `jsonschema` = 0.48.1 | [schema-validator-gate.md](../../artifacts/rollout/schema-validator-gate.md) |
| Firebase web SDK | `firebase` = 12.16.0 | [firebase-web-sdk-gate.md](../../artifacts/rollout/firebase-web-sdk-gate.md) |

**Validator strategy**

- Rust `jsonschema` is the accepted backend/integration fixture validator.
- The web client uses its separately pinned AJV consumer boundary.
- Both consume the canonical generated JSON Schema from TypeSpec.
- Neither validator becomes a canonical contract source.

This note records post-gate decisions only; it does not rewrite the pre-gate rationale
above as though these exact versions were known before the standalone probes ran.

## 2. Modular-Monolith Boundaries

### Decision

Use one Rust process and one PostgreSQL database with three business modules and a thin
composition runtime:

1. `identity_access` owns `ProductUser`, exact external-principal mapping, product-access
   policy, required-consent state, adult evidence, account lifecycle, and deleted-principal
   non-rebinding tombstones.
2. `language_profile` owns the language catalogue, immutable `LanguageSet` versions,
   the active profile head, mutation authorization/idempotency, and a feature-local
   transactional outbox.
3. `onboarding` owns onboarding sessions, ScreenDocument resolution/issuance metadata,
   capability negotiation, the single approved experiment, assignments, client events,
   counted exposures, and completion/outcome projections.
4. `api_runtime` composes Axum/Tower interfaces, infrastructure adapters, configuration,
   health checks, telemetry, and small durable worker loops; it owns no product rules.

Each business module contains explicit `domain`, `application`, `infrastructure`, and
`interface` boundaries. Domain code has no Axum, SQLx, Serde wire-model, or telemetry
types. Cross-module use goes through versioned application ports or committed internal
events, not direct table access. PostgreSQL schemas and runtime roles mirror ownership;
a migration owner may change all schemas, while each module's pool receives only its
required privileges. Each module owns the audit facts it creates and exposes bounded
export/deletion contributions, so an atomic profile change never needs a cross-schema
audit write.

### Rationale

This division follows aggregates and consistency needs without adding process or network
boundaries. Keeping access/consent and experiment eligibility in-process allows one
fail-closed policy evaluation. The language-profile transaction can atomically publish
the authoritative completion event. Architecture tests can mechanically reject domain
framework imports and unauthorized SQL schema references.

### Alternatives considered

- Four modules separating onboarding delivery from its one experiment were rejected;
  the experiment has no independent lifecycle or scaling need.
- Microservices, Kafka, Redis, Kubernetes, a general rules engine, and general analytics
  or experiment platforms were rejected because no measured requirement needs them.
- A shared CRUD/data-access layer was rejected because it obscures aggregate ownership.

## 3. External Identity, Internal Identity, Access, Consent, and Adult Eligibility

### Decision

Adopt Firebase Authentication as the initial external identity provider behind a
provider-neutral `ExternalTokenVerifier` application port and a Firebase infrastructure
adapter. A successful token yields only a verified `(issuer, subject)` principal plus
allowlisted evidence. `identity_access` maps that exact pair to a product-generated UUID
`ProductUserId`; Firebase UID is never stored in product-owned foreign keys or emitted as
the canonical product identifier.

On first access, `identity_access` creates the mapping and ProductUser atomically, but
only after reading an internally persisted policy-principal record and confirming allowed
product access plus satisfied required consent. That policy record is provisioned by the
external **Policy Principal Provisioning Boundary** owned by the future
registration/account-policy capability. The producer calls a provider-neutral
`identity_access` application port or command and MUST NOT write private PostgreSQL
tables directly. Its production authentication, authorization, and operational interface
are deferred to that owning feature. Local, contract, integration, and staging tests use
bounded synthetic fixtures. Missing, stale, ambiguous, or unreliable provisioning
continues to fail closed. No valid Firebase token alone creates allowed access or
satisfied consent. Concurrent first-access attempts lock that principal and rely on a
unique `(issuer, subject)` constraint; the losing transaction discards its candidate user
and resolves the committed winner. Every later request re-reads internal access and
consent state. Missing, stale, disabled, deleted, or inconsistent policy state fails
closed. Conflicting identity mappings that prevent safe account resolution return HTTP
409 `account_access_unavailable` without issuer, subject, or competing ProductUser
details; an unchanged automatic retry does not resolve the conflict. After deletion,
non-rebinding uses an HMAC-SHA-256 digest of the length-prefixed exact issuer and
subject. Its dedicated versioned Ansible-managed key ring remains verifiable for the full
180-day tombstone horizon; raw subjects follow the 30-day deletion deadline.

For this release, experiment eligibility requires persisted, auditable internal
confirmed-adult evidence. Unknown age, unavailable policy data, or conflicting evidence
allows product behavior only according to access policy but forces guided onboarding
without experiment assignment. Firebase claims are not treated as adult proof. A future
trusted, privileged, versioned age claim may be added only through a new adapter and ADR.

### Rationale

The provider-neutral port limits lock-in while still using Firebase's documented JWT
format. A product identifier preserves relationships through provider migration and
supports deletion/non-rebinding policy. Internal policy data is the authoritative source
required by the approved specification and keeps consent evaluation atomic with access.

### Alternatives considered

- Using Firebase UID as `ProductUserId` was rejected because it makes product identity
  provider-specific and violates the approved identity boundary.
- Just-in-time provisioning from any valid Firebase token was rejected because it can
  bypass internal access, consent, and deleted-identity controls.
- Using an ordinary Firebase custom claim for age was rejected because no reliable
  product evidence and conflict policy exists in this release.
- A separate eligibility service was rejected because there is no independent scaling,
  ownership, or regulatory boundary.

## 4. Firebase ID-Token Verification and Key Availability

### Decision

The Firebase adapter accepts exactly one Bearer credential with a maximum token size of
16 KiB and performs bounded parsing. It requires `alg=RS256`, a non-empty `kid`, ignores
token-supplied key URLs, and obtains keys only from Firebase's fixed Google certificate
endpoint. It verifies the signature before classifying expiry, then requires:

- audience exactly equal to the configured Firebase project ID;
- issuer exactly `https://securetoken.google.com/<project-id>`;
- a non-empty subject no longer than 128 characters;
- integral `exp`, `iat`, and `auth_time` values, with expiry in the future and creation,
  authentication, and optional `nbf` not in the future;
- zero clock leeway initially, with clock-skew alarms instead of silent widening.

Production rejects emulator and custom tokens. The certificate cache honors validated
HTTP cache lifetime, subtracts `Age`, refreshes ahead with jitter and single-flight, and
uses only fresh keys. The fetcher permits no redirect, caps the response at 256 KiB, caps
the set at 16 certificates and each PEM value at 16 KiB, uses a two-second connect and
five-second total timeout, and caps an advertised fresh lifetime at 24 hours. Refresh
starts with single-flight and ±10% jitter when the greater of five minutes or 10% of the
validated lifetime remains, capped at 30 minutes. An unknown `kid` while a fresh key set
exists is an invalid token and does not trigger a refresh storm. Once the last key set is
stale, refresh failure fails closed with the typed retryable
`authentication_unavailable` response; it is not mislabeled as an invalid credential.

This release accepts Firebase's local-verification semantics: provider-side revocation or
disablement may take until the already-issued ID token expires (normally about one hour),
while internal disablement/deletion is checked on every request. There is no per-request
Firebase account lookup. The accepted residual risk and monitoring are recorded in
ADR-0004; a future immediate-revocation requirement would add a provider-neutral session
state checker and a new ADR.

### Rationale

Firebase documents offline verification for unsupported Admin-SDK languages. Pinning the
issuer, audience, algorithm, and certificate origin prevents algorithm and key-confusion
attacks. Separating dependency outage from bad credentials gives clients a safe retry
path without failing open.

### Alternatives considered

- A Node sidecar solely for an official Admin SDK was rejected because it creates an
  unnecessary process and network trust boundary.
- Calling Firebase on every request was rejected because it adds latency, availability
  coupling, and cost without a requirement for immediate provider revocation.
- Using stale signing keys indefinitely was rejected because it fails open during key
  rotation or a prolonged network outage.

## 5. PostgreSQL Aggregate and Mutation Model

### Decision

Use PostgreSQL as the sole canonical store. A language profile has one mutable head row
containing its active version and active immutable `LanguageSet` ID. Each accepted change
inserts a new immutable set and target rows, advances the locked head, and adds an outbox
event in one `READ COMMITTED` transaction. Targets are an unordered normalized set;
canonical hashing is over the normalized native option, learning option, sorted targets,
and observed version. Server time is read after required locks are acquired.

For a mutation, lock the operation row first and the profile head second. Enforce public
outcome precedence exactly:

1. authenticate and verify ownership;
2. at or after server expiry, return `operation_expired`, including for a known prior
   result;
3. before expiry, return the stored result for an exact payload retry, reject a changed
   payload as reuse, otherwise claim the operation and evaluate validation/version state;
4. on acceptance, atomically write the new set, head, terminal result, and outbox event.

The first canonical submission records its payload hash and terminal result even when
that result is validation failure or optimistic-version conflict; a correction needs a
new operation ID. Full operation details follow the approved 90-day retention. A compact
integrity record containing operation ID, owner, and expiry remains while the account is
active so retention cleanup cannot resurrect an ID. It is not analytics data, is included
in export/deletion handling, and is deleted within the account-deletion window.

Canonical mutation and event payload digests use versioned, length-prefixed HMAC-SHA-256
so low-entropy language selections are not guessable from stored digests. Persist the
digest key ID. Version-1 profile-operation digests include the server-resolved
`AccountBindingId` as its raw 16 UUID bytes and exclude `ProductUserId` and any
client-supplied binding (ADR 0007). Operation-digest keys remain usable for every
seven-day operation they issued; event-digest keys remain usable for the 90-day
exact-event deduplication period. These key rings are separate from Firebase
verification, deleted-identity tombstones, and timing anchors.

### Rationale

Row locks and uniqueness constraints provide deterministic results for 100-way races
without distributed locks. An immutable history plus one head makes current state and
reproducibility explicit. The compact operation record is the minimum state that satisfies
the anti-resurrection invariant after detailed deduplication data expires.

### Alternatives considered

- Serializable transactions were rejected as a default because a fixed lock order and
  unique constraints cover the known invariants with less retry complexity.
- Advisory or distributed locks were rejected because all canonical writes use one
  PostgreSQL database.
- Deleting every operation trace at day 90 was rejected because it would make an old ID
  reusable for an active account.
- A mutable JSON profile document was rejected because it weakens uniqueness,
  optimistic-version, history, and migration guarantees.

## 6. TypeSpec-First v1 Contract

### Decision

Maintain the TypeSpec project under this feature's `contracts/` directory, namespace it
as `Lewo.Contracts.AuthenticatedLanguageProfileOnboarding.V1`, and expose `/api/v1` with
provider-neutral Bearer authentication. TypeSpec is canonical for:

- the profile read and mutation request/outcome;
- ScreenDocument resolution, capabilities, semantic sections, fallback, actions, and
  embedded catalogue snapshot;
- all seven client-event variants, timing evidence, ingestion outcomes, and retries;
- typed error bodies and their HTTP status/header envelopes;
- standalone JSON Schema roots consumed by the web client and fixture validation.

OpenAPI 3.1 and JSON Schema are generated with pinned TypeSpec 1.14.0 emitters and stable
settings into committed `contracts/generated/openapi/` and
`contracts/generated/json-schema/` trees. Those paths are tracked and are not
Git-ignored. Future CI MUST: (1) remove the generated output directory; (2) regenerate
from the lockfile and pinned configuration; (3) run `git diff --exit-code` against the
committed baseline; (4) fail when `git ls-files --others --exclude-standard` finds any
unexpected generated file; and (5) generate a second time in a clean temporary copy of
the contracts project (excluding `node_modules` and `generated`) and compare file paths
and byte hashes. The contract project validates fixtures and compiles with warnings as
errors. Generated OpenAPI, schemas, SDK inputs, and documentation are derived and never
hand-edited. No SDK generator is introduced in this slice because there is only one
implemented consumer; generated OpenAPI/JSON Schema remain future SDK inputs. Do not
create the CI workflow during this planning revision.

TypeSpec expresses wire shape and closed variants. Relational invariants, normalized
BCP-47/NFC rules, aggregate byte-size limits, ownership, hashes, timing-anchor
authenticity, assignment correctness, and operation precedence remain application rules
with contract fixtures; no parallel handwritten canonical schema is created.

### Rationale

One versioned contract source prevents drift between server, web client, documentation,
and future native clients. An explicit v1 route and namespace are sufficient now; the
TypeSpec versioning package adds value only when a second contract version exists.

### Alternatives considered

- Handwritten OpenAPI or JSON Schema was rejected because generated outputs must not
  become competing canonical sources.
- Adding TypeSpec REST/versioning libraries before a v2 exists was rejected as unused
  complexity.
- Choosing an SDK generator now was rejected because the web consumer can use generated
  schemas/types and there is no second-client requirement yet.

## 7. Semantic, Compatible Backend-Driven UI

### Decision

The ScreenDocument describes semantic roles, not geometry. Its allowlist contains only
language-profile concepts such as role explanation, source/target selection, compact
profile selection, confirmation, submission, progress, and validation summary. Actions
are a closed set: advance, go back, confirm role, submit profile, and exit onboarding.
There are no URLs, scripts, HTML, CSS, arbitrary component names, coordinates, view-tree
primitives, or server-selected focus behavior.

Every required section has a capability-compatible typed fallback whose component type,
variant, and actions can be supported independently of the primary. Learning-language
selection uses `language_role_selector` / `guided` as primary and the distinct baseline
`learning_language_selector_fallback` / `default` as fallback; the compact guided
fallback reuses that same baseline learning selector. Known optional sections are typed.
Extension sections use a bounded allowlisted component type, version, variant, and
localized text-only copy; they have no action or opaque payload, and older clients may
skip unsupported tuples. The server returns a safe guided fallback or a typed
compatibility error if required semantics cannot be rendered.
The document embeds the exact catalogue snapshot and includes schema/contract version,
cache expiry, account binding, operation authorization, experiment delivery state,
locale, direction, message IDs, bounded arguments, and fallback NFC text.

The Vue client owns responsive layout, visual styling, native controls, focus order,
live-region behavior, reduced motion, and accessibility semantics. Message catalogs are
precompiled locally; TypeSpec carries semantic message identifiers and numeric/plural
arguments, not executable ICU strings from the server.

### Rationale

The model permits experiment variants and future compatible clients without creating a
pixel-level DSL or transferring accessibility ownership to backend content. Embedding
the catalogue snapshot prevents offline and stale-document ambiguity.

### Alternatives considered

- Server-supplied HTML or a general JSON component tree was rejected for security,
  accessibility, compatibility, and reviewability reasons.
- Shipping only server-rendered pages was rejected because bounded offline mutation and
  future native consumers require semantic contracts.
- Letting clients silently invent fallbacks was rejected because compatibility behavior
  must be testable and centrally bounded.

## 8. Bounded Offline Client and Account Separation

### Decision

Use the `idb` wrapper over IndexedDB for exactly one pending mutation per active
onboarding session, its ScreenDocument/catalogue snapshot, and bounded pending client
events. Partition key is the exact pair `(AccountBindingId, OnboardingSessionId)`.
`AccountBindingId` is a server-generated UUIDv4 stored on the `language_profile` profile
head, copied into authorized operations and issued screen resolutions, and returned on
public profile/screen responses. A `ProductUser` may have no binding before a
language-profile head is initialized; each head has exactly one binding that remains
stable for that `ProductUser` while the head exists. Binding is not pre-created in
`identity_access`. The client never stores `ProductUserId`, JWT, or Firebase UID. There
is no routine binding rotation across login/logout or new onboarding sessions. On a changed or uncertain authenticated principal, or when online re-resolution
returns a different binding, close and hide the old partition and require online server
re-resolution before exposing or submitting cached data. The server independently
authorizes every request from authenticated `ProductUserId`.

A small first-party service worker caches only content-addressed static application shell
assets. It never caches authenticated API responses or JWTs and does not use Background
Sync; reconnect ordering is managed by application code so Safari behavior is explicit.
Terminal/expired operations and events are purged according to the approved bounds.
IndexedDB is treated as minimization and partitioning, not as protection from XSS; same-
origin delivery, CSP, dependency controls, and no arbitrary server HTML are the primary
browser defenses.

### Rationale

This supports the one specified offline mutation without inventing a generalized sync
engine. A stable server-issued `AccountBindingId` plus mandatory online re-resolution
prevents accidental cross-account presentation while retaining server-side
`ProductUserId` authorization as the real trust boundary (ADR 0007).

### Alternatives considered

- Exposing `ProductUserId` as the public partition key was rejected because it reveals
  the internal owner identifier and couples the browser to backend authority.
- Deriving the binding from `ProductUserId` (copy, hash, or HMAC) was rejected because a
  rename or keyed transform either remains recoverable as the owner key or couples
  partition stability to key rotation.
- Per-session or client-generated bindings were rejected because they cannot define
  stable account-level owner boundaries.
- A generalized offline command log or CRDT was rejected because only one bounded
  mutation is required.
- Service-worker Background Sync was rejected because it is not consistently available
  across the required Safari matrix and obscures event ordering.
- Encrypting IndexedDB with a browser-held key was rejected as misleading protection
  against same-origin script compromise.

## 9. Server-Anchored Offline Exposure Timing

### Decision

Issue each experiment-bearing ScreenDocument with a compact HS256 JWS timing anchor using
a dedicated key ring of at least 256-bit secrets and a strict token type. Bind the
authenticated anchor to its server
time, document/session/correlation IDs, experiment and rule version, assignment/variant,
expiry, and random anchor ID; include no direct PII. Keep active and prior keys for at
least the 24-hour document lifetime plus the 7-day evidence retry window plus one day of
margin (nine days total). Keys are supplied by the external Ansible secret store and are
never shared with the Firebase verifier.

When the document becomes visible in the accessibility tree and operable, the client
records a monotonic `performance.now()` delta from anchor acceptance and later sends the
opaque anchor, integer elapsed duration, and wall-clock occurrence time (diagnostic only).
The server first validates signature, key, purpose, bindings, assignment, duration bounds,
and document lifetime, then derives `candidate = server_anchor_time + elapsed`. If the
event arrives before document expiry and `receivedAt - candidate` is between negative two
seconds and positive 30 seconds, classify it `online_received` and use `receivedAt` as the
canonical time. Otherwise it is `offline_anchored` only when the candidate is no more than
two seconds after receipt and no more than seven days before it; use the candidate. The
two-second allowance covers serialization/timestamp precision and the 30-second online
window bounds receipt-time bias. A reload/restart that loses the monotonic baseline, bad
evidence, or exhausted retries creates a bounded diagnostic reason and never a canonical
exposure. `occurredAt` is never substituted, and `receivedAt` is never used outside the
bounded online classification.

The phrase “verifiable evidence” is intentionally scoped to an authentic server anchor,
correct binding, and bounded reported monotonic delta for low-stakes experiment telemetry.
Ordinary browsers cannot attest that elapsed time was not forged; this evidence never
controls authentication, access, consent, age, or user-visible product behavior. Only the
first adjudication for an event ID can count; a later event cannot upgrade a diagnostic
record.

### Rationale

This preserves server-time authority while accepting temporary disconnection and makes
all trust assumptions explicit. A compact standard envelope can be verified with the
already selected crypto dependency and rotated without invalidating legitimate evidence.

### Alternatives considered

- Client wall-clock timestamps were rejected because they are mutable and contradict
  server-time authority.
- Counting at document delivery was rejected because assignment is not exposure.
- Treating browser timing as cryptographic attestation was rejected because portable web
  runtimes provide no such guarantee.
- Requiring a new online ping at render time was rejected because it breaks the approved
  offline exposure path.

## 10. Experiment Assignment, Events, and Outcome Analysis

### Decision

Persist one sticky assignment per `(ProductUserId, experiment_key, experiment_version)`.
For an eligible user with no assignment, hash a length-prefixed tuple of those values
with SHA-256, map it to buckets `0..9999`, and apply the persisted 50/50 rule version.
Users without currently confirmed adult eligibility receive guided onboarding with no
assignment in the delivered document and no exposure. No new assignment row is created;
an older sticky row, if one exists, remains dormant and is not deleted or reinterpreted.

Ingest the seven closed event types immutably with event ID and canonical payload hash.
Retries of an exact event are idempotent; changed payload reuse is rejected. Counted
exposure is a separate projection with a unique user/experiment/version key and the
validated anchor result. Client `onboarding_completed` is diagnostic. The accepted first
LanguageSet transaction emits `FirstLanguageSetAcceptedV1` through a local outbox; an
idempotent onboarding consumer creates the authoritative completion projection.

Small Tokio worker loops poll PostgreSQL with `FOR UPDATE SKIP LOCKED` for outbox delivery,
event/exposure retry processing, and batched retention. There is no broker or separate
worker deployable. Outcome analysis waits until the 90-day review point, all eligible
24-hour windows have matured, and the relevant outbox backlog is empty. It uses a
versioned two-sided Newcombe-Wilson 95% confidence interval for the difference in
completion proportions, requires at least 100 counted exposures per variant and a point
uplift of at least five percentage points, and applies the approved guardrails. The
review input snapshot, algorithm version, result, and decision are persisted; an
inconclusive result defaults to guided onboarding. Deterministic and seeded A/A fixtures
must pass, but no production A/A sample-volume gate blocks the first release.

### Rationale

Persisted assignment survives configuration changes and is reproducible. A local outbox
makes the profile acceptance—not a fallible client event—the completion source. The
analysis is a single versioned product decision, not a general analytics platform.

### Alternatives considered

- Recomputing assignment on every request was rejected because rule changes would break
  stickiness.
- A secret assignment hash was rejected because the input is an internal UUID and the
  requirement is stable bucketing, not an externally adversarial lottery.
- Kafka or a hosted analytics pipeline was rejected because PostgreSQL durability and
  the feature's scale are sufficient.
- Wald intervals were rejected because their coverage is poor near probability bounds.

## 11. Rate Limiting and Trusted Proxy Boundary

### Decision

Use `governor`'s GCRA/token-bucket semantics in Tower with a one-minute refill horizon and
maximum burst equal to each approved route quota: 60 authenticated reads, 10 mutations,
60 events per user per minute, and 120 pre-auth attempts per network scope per minute.
Return a typed 429 plus `Retry-After`; use server monotonic time.

Deploy behind exactly one trusted TLS reverse proxy. Accept forwarded source information
only when the socket peer is in the configured proxy allowlist. The proxy strips inbound
forwarding headers and writes one RFC 7239 `Forwarded` `for=` IP; the application rejects
multiple, obfuscated, or malformed values and ignores `X-Forwarded-For`. Otherwise it uses
the socket address. Pre-auth scopes are IPv4 `/32` or IPv6 `/64`. Hash address family and
prefix with a process-local random HMAC key, retain only the bounded digest in the limiter,
and never log it or use it as an unbounded metric label. Evict idle entries after 10 minutes; cap
pre-authentication scopes at 10,000 and authenticated user keys at 5,000. Reject a new key
with typed 429 when its map is full rather than allocating without bound. One application
process is the approved topology. Restarting it grants one fresh bounded burst; proxy
connection limits and restart alerts make that explicit. A second replica would multiply
quotas and requires either ingress enforcement or a new shared-limiter decision, not
Redis by default.

### Rationale

The mechanism gives precise, testable burst/refill semantics without a new datastore.
Trusted-proxy validation prevents spoofed forwarding headers, and keyed prefix hashes
reduce retained pre-auth network data.

### Alternatives considered

- An unbounded per-IP map was rejected for memory and privacy risk.
- Redis was rejected because the approved single-process deployment does not require a
  distributed limiter.
- Fixed calendar windows were rejected because boundary bursts are harder to explain and
  test than continuous refill.

## 12. Observability, Delivery, Backup, and Cost

### Decision

Build one multi-stage, non-root application image containing the Rust binary and hashed
Vue static assets. Axum serves the same-origin API and static shell behind the trusted
host reverse proxy. PostgreSQL 18.4 is the only stateful service. A local OpenTelemetry
Collector receives OTLP traces/metrics; Rust emits structured JSON logs to stdout because
OpenTelemetry Rust log integration is not required for correctness. Export failure never
fails a product request. Signals carry bounded route/outcome/module dimensions and
correlation IDs only in logs/traces, never metric labels.

Expose `/live` for process liveness and `/ready` for configuration, fresh Firebase keys,
database access, and migration compatibility. Apply reviewed migrations as an explicit
one-shot before rollout; do not auto-migrate in the serving process. Support graceful
shutdown and drain. Local Compose runs the immutable-shape application, PostgreSQL, and
collector substitutes. Production Ansible—kept outside this repository—owns host
hardening, TLS proxy, secrets, pinned image digests, volumes, collector sinks, rollout,
and rollback.

Use daily encrypted off-host `pg_dump` backups with an approved recovery point objective
of 24 hours and recovery time objective of four hours, keep backup material no longer
than 90 days, and perform a quarterly isolated restore test. Add WAL/PITR only if a later
business recovery objective requires it. Capacity evidence at 25 concurrent onboarding
sessions and a budget worksheet for the actual VPS, backup storage, DNS/TLS, and telemetry
sinks must remain at or below USD 100/month near 1,000 users.

### Rationale

One image and one database minimize deployment and same-origin security complexity while
meeting the measured scale. External Ansible preserves the requested separation without
making the application repository responsible for a particular host provider.

### Alternatives considered

- Separate backend and static-web runtime containers were rejected because independent
  scaling or release cadence is not required for this slice.
- Kubernetes and multiple replicas were rejected because they add coordination costs
  without an availability or scale requirement.
- In-process telemetry storage was rejected because retention/search/backups belong to
  the deployment environment.
- Continuous WAL archiving was deferred because the approved daily-backup objectives do
  not require it.

## 13. Risk-Based Test Mechanisms

### Decision

Use Rust unit and property tests for domain invariants and normalization; SQLx integration
tests against PostgreSQL 18.4 Testcontainers for migrations, lock ordering, 100-request
races, exact replay, outbox, retention, and rollback fixtures; TypeSpec clean compilation,
determinism, schema fixture validation, and compatibility diffs; Axum/Tower tests for auth,
errors, rate limits, limits, ownership, and failure injection; Vitest/Vue Test Utils for
semantic rendering/localization/account partitions; and Playwright plus axe for end-to-end,
offline, keyboard, focus, reduced-motion, and supported-browser evidence. Use k6 for the
25-concurrent latency gate and an A/A seeded dataset before interpreting the A/B result.

Fixtures cover every risk named by the approved specification: identity mapping races,
policy outages, token/key rotation, profile ordering/versioning, catalogue changes,
operation expiry/reuse/cleanup, disconnect points, account switches, timing evidence,
assignment/exposure uniqueness, outbox lag, previous-client contracts, locale/script/
direction, input boundaries, migration/rollback, restore, and telemetry failure.

### Rationale

Each test tool maps to a concrete layer and risk rather than duplicating coverage. Real
PostgreSQL and real browser engines are necessary for concurrency, IndexedDB, service
worker, accessibility, and compatibility claims that mocks cannot establish.

### Alternatives considered

- SQLite-backed integration tests were rejected because PostgreSQL locking, constraints,
  collation, and migrations are part of correctness.
- Snapshot-only UI tests were rejected because they do not establish keyboard, focus,
  browser, or offline behavior.
- A generalized test-data or analytics platform was rejected; versioned fixtures in the
  feature are sufficient.

## 14. Explicitly Bounded Follow-up Research and Rollout Gates

The following items are intentionally not silently selected. They do not change the
approved domain or contract architecture, but implementation or production rollout must
close them with recorded evidence:

| Item | When it must close | Exit criterion and fallback |
|------|--------------------|-----------------------------|
| Policy Principal Provisioning Boundary | Before production guided onboarding is enabled | The future registration/account-policy capability provisions exact verified issuer-subject policy input through a provider-neutral `identity_access` application port or command, never by writing private PostgreSQL tables. Access and required-consent evidence are reliable. Missing, stale, ambiguous, or unreliable provisioning continues to fail closed. No valid Firebase token alone creates allowed access or satisfied consent. Local/contract/integration/staging continue to use bounded synthetic fixtures until the producer is operational. Production guided onboarding remains blocked until this gate closes. |
| SQLx 0.9 / PostgreSQL 18 validation | Before application implementation depends on SQLx macros or offline metadata | Compile representative nullable, enum, array, transaction, and migration queries against PostgreSQL 18.4. Keep 0.9 if successful; use 0.8.6 only for a reproduced blocking regression and record the lockfile/plan amendment. |
| `jsonwebtoken` maintenance/security review | Before dependency approval | Run advisory/license review, verify RS256 and PEM/X.509 fixtures plus malformed-token limits, and document passive-maintenance acceptance. Replace only if the selected crate cannot satisfy the strict adapter tests without unsafe workarounds. |
| Generated-schema fixture validator and public JSON Schema `$id` | Before the first contract CI workflow | Validate generated Draft 2020-12 schemas with a pinned validator chosen by the web toolchain. Use repository-relative stable `$id` values until a public schema host is actually required; changing publication location requires a compatibility review. The CI regeneration gate must already detect changed, deleted, unexpected untracked, and nondeterministic generated files as documented in [contracts/README.md](contracts/README.md). |
| Production TLS proxy and telemetry sink products | Before the external Ansible production inventory is approved | The chosen proxy must preserve the one-trusted-hop source contract. The log/trace stores must enforce 60-day/14-day retention, the approved alerts, redaction, restore behavior, and the total USD 100/month ceiling. Application interfaces stay stdout JSON and OTLP. |
| Latest-two Safari evidence environment | Before browser support sign-off for each release | Record the two stable Safari versions current at test time and run them on real macOS devices or an approved browser provider; Playwright WebKit alone is supporting, not substitutive, evidence. |
| Firebase revocation latency and adult-evidence privacy acceptance | Before production security/privacy sign-off | Security explicitly accepts provider revocation delay no longer than token expiry, and privacy/legal review accepts the minimized internal adult-evidence and active-account operation-integrity records. Otherwise amend ADR-0004 or ADR-0002 before rollout. |

An SDK generator, a public schema hosting service, immediate Firebase revocation lookup,
multi-tenancy, distributed rate limiting, WAL/PITR, and a second application replica are
not unresolved requirements. They are deliberately absent until a measured requirement
triggers a new decision.

## Sources Consulted

- [Firebase: Verify ID tokens](https://firebase.google.com/docs/auth/admin/verify-id-tokens)
- [Firebase: Manage sessions and revocation](https://firebase.google.com/docs/auth/admin/manage-sessions)
- [TypeSpec compiler and emitters](https://typespec.io/docs/)
- [TypeSpec OpenAPI 3 emitter options](https://typespec.io/docs/emitters/openapi3/)
- [TypeSpec JSON Schema emitter](https://typespec.io/docs/emitters/json-schema/)
- [Node.js releases](https://nodejs.org/en/about/previous-releases)
- [Vue release notes](https://github.com/vuejs/core/releases)
- [Playwright browser model](https://playwright.dev/docs/browsers)
- [W3C High Resolution Time](https://www.w3.org/TR/hr-time-3/)
- [PostgreSQL explicit locking](https://www.postgresql.org/docs/current/explicit-locking.html)
- [PostgreSQL `SKIP LOCKED`](https://www.postgresql.org/docs/current/sql-select.html)
- [OpenTelemetry Rust](https://opentelemetry.io/docs/languages/rust/)
- [Tokio support policy](https://github.com/tokio-rs/tokio/blob/master/tokio/README.md#supported-rust-versions)
