# Data Model: Authenticated Language Profile Onboarding

**Feature**: `001-language-profile-onboarding`

**Date**: 2026-07-19

**Authoritative inputs**: [spec.md](spec.md), the project constitution, and the accepted
ADRs in [adrs/](adrs/)

This document is a logical design, not SQL DDL. It fixes ownership, invariants,
transaction boundaries, retention, and the evidence implementation must provide. Column
names and PostgreSQL types are planning-level mappings; reviewed migrations remain the
only source for physical database definitions.

## Model Boundaries

Three representations are intentionally separate:

| Representation | Canonical source | Purpose | Must not contain |
|----------------|------------------|---------|------------------|
| Domain model | Rust module domain types and rules described here | Product identity, policy, profile, onboarding, and experiment invariants | SQLx rows, Axum extractors, Serde wire annotations, Firebase types, or Vue state |
| Persistence model | Module-owned PostgreSQL schemas and repositories described here | Transactions, uniqueness, immutable history, replay, retention, and projections | External API compatibility decisions or cross-module table access |
| Wire model | TypeSpec v1 under [contracts/](contracts/) | External HTTP requests/results, semantic screens, events, mutations, and typed errors | Database tables, internal eligibility ports, provider-specific identity types, or pixel/layout implementation |

Wire identifiers named `AccountBindingId` always contain the server-generated
pseudonymous partition UUID. Internal domain and persistence identifiers named
`ProductUserId` remain the product-generated owner authority and are not part of the
public TypeSpec v1 surface. The Firebase UID is only the `subject` component of an
`ExternalIdentity`; it never keys a profile, assignment, event fact, or future learning
entity.

## Ownership and Dependency Direction

| Owner | Domain responsibility | PostgreSQL schema | Public application surface |
|-------|-----------------------|-------------------|----------------------------|
| `identity_access` | Internal product identity, exact external-principal mapping, lifecycle, product-access policy, required consent, adult experiment evidence, deleted-identity non-rebinding, identity/policy audit | `identity_access` | `AuthenticateExternalIdentity`, `ResolveProductUser`, `EvaluateEligibility`, `AuthorizeActiveUser`, policy-principal provisioning command/port for the external Policy Principal Provisioning Boundary, owner export/deletion contribution |
| `language_profile` | Versioned language catalogue, immutable `LanguageSet` history, active profile head with stable `AccountBindingId`, pre-authorized/idempotent profile operations, profile audit, profile domain outbox | `language_profile` | `ReadLanguageProfile`, `AuthorizeProfileOperation`, `MutateLanguageProfile`, `ReadCatalogue`, profile export/deletion contribution |
| `onboarding` | Onboarding sessions, semantic document delivery metadata, one experiment configuration and sticky assignment, event ingestion, counted exposure, completion projection, screen/experiment audit, outcome analysis | `onboarding` | `ResolveScreenDocument`, `IngestOnboardingEvent`, `ConsumeProfileEvent`, `ReadExperimentReport`, onboarding export/deletion contribution |
| `api_runtime` | Axum composition, authentication middleware, provider adapters, configuration, transaction-independent workflow orchestration, worker lifecycle, health, tracing and metrics | none | HTTP v1 adapter and process lifecycle only |
| **Policy Principal Provisioning Boundary** (external) | Future registration/account-policy capability that provisions exact verified issuer-subject policy input before onboarding | none owned here | Calls the provider-neutral `identity_access` application port or command only. MUST NOT write private PostgreSQL tables. Production authz/ops interface deferred to that feature. Tests use bounded synthetic fixtures. Missing/stale/ambiguous/unreliable provisioning fails closed. No Firebase token alone creates allowed access or satisfied consent. |

Dependencies point from `api_runtime` into module application interfaces, from module
application layers into their own domain and declared ports, and from module
infrastructure adapters back into those ports. A module may not issue SQL against another
module's schema. Cross-module communication uses an application interface or a versioned
domain event; architecture tests enforce both rules. Each infrastructure adapter receives
a schema-scoped SQLx pool/role; a separate migration-owner role alone may apply reviewed
migrations. The external Policy Principal Provisioning Boundary is the only approved
writer of `policy_principals` / `account_policy_states` input for production; this feature
must not silently implement registration, consent collection, age collection, or policy
administration.

The eligibility and consent boundary remains an in-process, provider-neutral
`identity_access` application interface. It is not an external TypeSpec surface. Only its
client-visible outcomes and typed errors cross the HTTP boundary, including HTTP 409
`account_access_unavailable` when conflicting external identity mappings prevent safe
account resolution.

## Shared Conventions

- `ProductUserId`, `AccountBindingId`, `LanguageSetId`, `OperationId`,
  `OnboardingSessionId`, `DocumentId`, `AssignmentId`, and `EventId` are distinct domain
  types. Their initial physical form is UUID, but interchangeability is forbidden.
  `AccountBindingId` is represented in the shared kernel and owned by `language_profile`
  (ADR 0007). A `ProductUser` may have no binding before a language-profile head is
  initialized; each head has exactly one binding that remains stable while the head
  exists; binding is not pre-created in `identity_access`. The system MUST NOT
  intentionally reuse, recycle, or assign a previously stored `AccountBindingId` to
  another `ProductUser`. Each new binding is generated independently with a CSPRNG as
  UUIDv4. After deletion the old value is not retained solely as a permanent reuse
  registry. Accidental equality is bounded by UUIDv4 collision probability and is not
  treated as an authorization property. Every request remains authorized by
  `ProductUserId`, never by `AccountBindingId`.
- Additive binding schema migrations fail closed on legacy rows and MUST NOT silently
  backfill or synthesize bindings (ADR 0007):
  - `language_profile/2003_add_account_binding_id.sql` requires empty
    `language_profiles` and `profile_operations`, then atomically adds
    `account_binding_id` columns without a permanent `DEFAULT gen_random_uuid()`;
  - `onboarding/3003_add_account_binding_id.sql` requires empty
    `screen_document_resolutions`, then adds nullable `account_binding_id` with the
    draft/compatibility_unavailable/issued state constraint.
  Binding creation remains application/repository head initialization. Onboarding must
  not read private `language_profile` tables to invent binding for old resolutions.
- All server timestamps are PostgreSQL `timestamptz` in UTC. Commit ordering, document
  expiry, operation expiry, ingestion time, and outcome windows use server time.
- Client `occurredAt` is diagnostic unless a rule explicitly accepts it. It never orders
  profile commits or extends an expiry.
- Enumerations use database constraints or lookup values controlled by a versioned rule;
  unknown persisted values fail closed in the owning module.
- External issuer and subject comparisons are exact bytewise comparisons after JWT
  validation. Their text columns use deterministic `C` collation and are never Unicode
  normalized.
- User-visible catalogue and contract text is NFC. Opaque identifiers, hashes, bearer
  tokens, issuer strings, and external subjects are never normalized.
- Canonical request hashes use a versioned, length-prefixed serialization and a dedicated
  keyed HMAC so low-entropy language choices cannot be guessed from a stored digest.
  Version-1 profile-operation digests include the stored `AccountBindingId` as exact
  16 UUID bytes in network/RFC order and exclude `ProductUserId`.
- Foreign keys never cross schema ownership. Cross-module identifiers are copied as
  typed references and validated through public ports/events.
- All per-user rows participate in owner export and deletion unless specifically marked
  as irreversibly de-identified operational state.

## `identity_access` Domain and Persistence

### Domain entities and values

`ProductUser` is the canonical product principal. `ExternalIdentity` is the exact trusted
issuer/subject pair. `EligibilityDecision` contains three independent values:

- product access: `allowed`, `denied`, `unknown`, or `unavailable`;
- required consent: `satisfied`, `unsatisfied`, `unknown`, or `unavailable`; and
- adult experiment eligibility: `confirmed`, `ineligible`, `unknown`, or `unavailable`.

Only reliable `allowed` plus `satisfied` permits public onboarding. Adult status controls
experiment assignment only: every value other than `confirmed` routes an otherwise
authorized adult-product user to guided onboarding without assignment or exposure.

### Logical tables

#### `identity_access.policy_principals`

This trusted registration/policy input MUST pre-exist before the first onboarding request.
It is provisioned by the external **Policy Principal Provisioning Boundary** through a
provider-neutral `identity_access` application port or command. Onboarding never creates
it, and no external producer writes this table directly. `ProductUser` and mapping rows
are still created just in time and atomically, only after the policy checks below pass.
Production guided onboarding remains blocked until that producer and its access/consent
evidence are operational; tests use bounded synthetic fixtures.

| Field | PostgreSQL mapping | Rule |
|-------|--------------------|------|
| `policy_principal_id` | `uuid` PK | Internal row identity |
| `issuer` | bounded `text COLLATE "C"` | Exact verified issuer; never exposed or logged |
| `subject` | bounded `text COLLATE "C"` | Exact verified subject; never a product identifier |
| `source_version` | bounded `text` | Version of the registration/policy source |
| `created_at`, `updated_at` | `timestamptz` | Server times |

A unique constraint applies to `(issuer, subject)`. A missing or ambiguous row is not
auto-created by onboarding and produces a fail-closed eligibility outcome.

#### `identity_access.account_policy_states`

| Field | PostgreSQL mapping | Rule |
|-------|--------------------|------|
| `policy_principal_id` | `uuid` PK | References the exact trusted principal inside `identity_access` |
| `lifecycle_status` | constrained text | `active`, `disabled`, `deletion_pending`, or `deleted` |
| `product_access` | constrained text | Four-state decision |
| `required_consent` | constrained text | Four-state decision |
| `adult_experiment_eligibility` | constrained text | Four-state decision |
| `adult_evidence_kind` | constrained nullable text | Internal verified-age record initially; privileged versioned IdP claim is a later adapter |
| `adult_evidence_version` | bounded nullable text | Required when eligibility is `confirmed` or `ineligible` |
| `policy_version` | bounded text | Version of the complete decision rule/input |
| `decided_at`, `valid_until`, `updated_at` | `timestamptz` | Server times; an expired policy snapshot evaluates as unavailable |

The three decisions are not collapsed into one allow bit. Conflicting or malformed adult
evidence becomes `unavailable`, is audited, stops new assignment, and does not block
ordinary guided onboarding. `disabled`, `deletion_pending`, and `deleted` always deny
data access regardless of the other values.

#### `identity_access.product_users`

| Field | PostgreSQL mapping | Rule |
|-------|--------------------|------|
| `product_user_id` | `uuid` PK | Product-generated canonical identifier |
| `created_at` | `timestamptz` | Server time |

Lifecycle policy is read through the owning module rather than duplicated into consumer
schemas. A retained row for referential cleanup is never evidence that access is allowed.

#### `identity_access.external_identity_mappings`

| Field | PostgreSQL mapping | Rule |
|-------|--------------------|------|
| `mapping_id` | `uuid` PK | Internal mapping identity |
| `policy_principal_id` | `uuid` unique | Resolves exact issuer/subject through the owned principal table |
| `product_user_id` | `uuid` | Indexed; one product user may later have more than one trusted principal |
| `created_at` | `timestamptz` | Server time |
| `mapping_rule_version` | bounded `text` | Audits how the link was authorized |

The unique principal constraint enforces DM-001. A database state in which one exact
principal resolves through competing paths is a mapping conflict: the request fails with
HTTP 409 `account_access_unavailable`, the rows remain unchanged, and a high-priority
audit/alert is emitted. The public error context contains no issuer, external subject,
competing `ProductUser` identifiers, or other mapping details. An unchanged automatic
retry does not resolve the conflict; operator resolution outside this feature is required.

#### `identity_access.deleted_identity_tombstones`

| Field | PostgreSQL mapping | Rule |
|-------|--------------------|------|
| `identity_digest` | fixed `bytea` PK | Versioned HMAC of length-prefixed issuer/subject; no raw identity |
| `digest_key_id` | bounded text | Selects the retained non-rebinding key |
| `blocked_until` | `timestamptz` | Exactly the centrally configured 180-day non-rebinding boundary |
| `created_at` | `timestamptz` | Server time |

This is narrowly scoped anti-rebinding integrity state. It has no `ProductUserId`, cannot
restore old data, is inaccessible outside authentication checks, and expires after the
approved 180-day period. Key rotation retains verification ability through the maximum
`blocked_until` of every digest made by that key, and does not extend the digest row's
retention. Its privacy classification and deletion behavior are included in the
security review because it is pseudonymous even though it is not reversible.

#### `identity_access.identity_audit_records`

| Field | PostgreSQL mapping | Rule |
|-------|--------------------|------|
| `audit_id` | `uuid` PK | Server generated |
| `occurred_at` | `timestamptz` | Server time |
| `category`, `outcome`, `reason` | constrained bounded text | Bounded values only |
| `product_user_id` | nullable `uuid` | Access controlled; removed/de-identified on account deletion |
| `correlation_id` | nullable `uuid` | Never a metric label |
| `actor_kind`, `rule_version` | bounded text | Provider-neutral audit context |
| `details` | bounded `jsonb` | Allowlisted keys; no token, raw subject, trust material, or selected language values |

This owned table records mapping creation/conflict and identity, lifecycle, access, and
consent denials. Profile and onboarding audit facts remain in their owning schemas below;
no module inserts another module's audit table.

### Identity resolution transaction

After the Firebase adapter has fully verified a JWT, `ResolveProductUser` performs one
database transaction:

1. Lock the exact `policy_principals` row and its `account_policy_states` row.
2. Reject a missing/ambiguous policy principal, lifecycle other than active, product
   access other than `allowed`, or required consent other than `satisfied` before creating
   a product user or mapping. Adult experiment evidence does not participate in identity
   creation.
3. Check the deleted-identity digest before provisioning.
4. Resolve an existing mapping. If absent, generate and insert a candidate `ProductUser`,
   then insert the unique principal mapping in the same transaction.
5. If a uniqueness race is lost, discard the candidate and resolve the committed winner.
   Any winner inconsistent with the locked policy principal is a mapping conflict, not a
   last-write-wins update. Mapping conflicts return `account_access_unavailable` and do
   not create or change profile, assignment, or exposure state.
6. Commit the mapping and its audit fact together.

At `READ COMMITTED`, the locked policy row plus exact-principal and mapping uniqueness make 100 concurrent first
requests converge on one `ProductUser` and one mapping. No distributed lock or advisory
lock is needed.

## `language_profile` Domain and Persistence

### Catalogue and `LanguageSet` invariants

A `LanguageOptionId` is stable across catalogue revisions. Its current support annotation
may change, but an accepted `LanguageSet` stores immutable option identities and the
catalogue version used for validation. Each set has exactly one native option, one
learning option, and one to five unique targets. Native cannot be a target; learning may
be a target and may equal native. Script-required selections use an explicit
script-qualified option. New accepted versions use options currently supported for their
roles. Reads join current catalogue support separately and never rewrite history.

### Logical tables

#### `language_profile.language_catalogue_versions`

| Field | PostgreSQL mapping | Rule |
|-------|--------------------|------|
| `catalogue_version` | `bigint` PK | Monotonic published version |
| `status` | constrained text | `draft`, `active`, or `retired`; exactly one active through owned update transaction |
| `published_at` | nullable `timestamptz` | Required for active/retired versions |
| `content_digest` | fixed `bytea` unique | Detects accidental content drift |

#### `language_profile.language_option_revisions`

| Field | PostgreSQL mapping | Rule |
|-------|--------------------|------|
| `catalogue_version`, `language_option_id` | `bigint`, `uuid` composite PK | One immutable revision per catalogue version |
| `language_subtag` | bounded text | Canonical BCP 47 language subtag |
| `script_subtag`, `region_subtag` | bounded nullable text | Explicit ISO script/region components |
| `bcp47_tag` | bounded text | Canonical tag consistent with the components |
| `direction` | constrained text | `ltr` or `rtl` |
| `native_supported`, `learning_supported`, `target_supported` | boolean | Role-specific current support in this revision |
| `requires_script_selection` | boolean | Rejects ambiguous base choices |
| `localized_name_key`, `autonym_nfc` | bounded text | Semantic localization key and NFC autonym |

Published revisions are immutable. Catalogue administration is outside this feature; the
read port exposes only published snapshots.

#### `language_profile.language_profiles`

This stable per-owner head row is created idempotently when the first profile operation is
authorized, so first-save transactions have a row to lock. First authorization also
assigns the owner's stable `AccountBindingId`.

| Field | PostgreSQL mapping | Rule |
|-------|--------------------|------|
| `product_user_id` | `uuid` PK | Owner reference; validated through `identity_access` port |
| `account_binding_id` | `uuid` NOT NULL UNIQUE | Server-generated UUIDv4; stable for the owner; never derived from `product_user_id` |
| `active_language_set_id` | nullable `uuid` unique | Null before first accepted save |
| `active_version` | `bigint` | `0` before first save, then the active version |
| `updated_at` | `timestamptz` | Commit-time server timestamp |

Head creation:

1. look up by `ProductUserId`;
2. if absent, generate a new UUIDv4 binding;
3. insert head and binding atomically;
4. uniqueness races converge to one committed row and discard the losing candidate;
5. an existing head never receives a new binding on ordinary retry.

The head pointer is the only active-status source. Historical rows do not carry a mutable
`active` flag, eliminating partial two-row active transitions.

#### `language_profile.language_sets`

| Field | PostgreSQL mapping | Rule |
|-------|--------------------|------|
| `language_set_id` | `uuid` PK | Immutable version identity |
| `product_user_id`, `version` | `uuid`, `bigint` unique pair | Versions start at 1 and increment by one |
| `native_option_id`, `learning_option_id` | `uuid` | Immutable selected roles |
| `catalogue_version` | `bigint` | Published catalogue used for acceptance |
| `normalization_rule_version` | bounded text | Reproduces semantic equality and validation |
| `accepted_operation_id` | `uuid` unique | One accepted set per operation |
| `created_at` | `timestamptz` | Server commit time |

#### `language_profile.language_set_targets`

| Field | PostgreSQL mapping | Rule |
|-------|--------------------|------|
| `language_set_id`, `target_option_id` | `uuid`, `uuid` composite PK | Makes targets an unordered unique set |

Application/domain validation enforces one-to-five targets and native exclusion inside
the same transaction as the parent insert. Database constraints and deferred invariant
checks provide defense in depth. Target input order never changes semantic equality.

#### `language_profile.profile_operations`

An operation is authorized before its `ScreenDocument` is returned. A syntactically
well-formed first submission claims it even when its terminal domain result is validation
failure or version conflict; corrections require a new operation ID.

| Field | PostgreSQL mapping | Rule |
|-------|--------------------|------|
| `operation_id` | `uuid` PK | Client-generated stable ID |
| `product_user_id` | `uuid` | Owner; composite index with operation ID for non-enumerating lookup |
| `account_binding_id` | `uuid` NOT NULL | Authoritative binding copied from the locked profile head at authorization |
| `onboarding_session_id`, `document_id`, `correlation_id` | `uuid` | Cross-module typed references copied through the authorization port |
| `authorized_at`, `expires_at` | `timestamptz` | Server-issued; expiry is exactly the configured 7-day lifetime |
| `state` | constrained text | `authorized` or `terminal`; an expired operation is never re-authorized |
| `canonical_payload_hmac`, `payload_hmac_key_id`, `hash_rule_version` | nullable fixed `bytea`, bounded text | Set atomically on first well-formed submission; key ID preserves comparison across rotation |
| `observed_version` | nullable `bigint` | Canonical request input |
| `result_kind`, `error_code` | nullable constrained text | Success/unchanged/conflict/validation logical result |
| `resulting_language_set_id`, `resulting_version`, `current_version` | nullable typed columns | Sufficient replay fields for a stable logical result |
| `result_details` | bounded nullable `jsonb` | Allowlisted typed-result fields such as field/role/limit metadata; no raw payload or selected-language values beyond the public typed result |
| `result_contract_major` | nullable small integer | Allows the supported adapter to re-encode the logical result |
| `completed_at` | nullable `timestamptz` | Server time |

No raw mutation body is retained in this table. The stored `account_binding_id` is the
only binding used for the version-1 canonical digest and is retained only on the full
operation row through expiry for digest verification and exact replay. Before expiry, an
exact HMAC match returns the recorded logical result and a different HMAC returns
`operation_identifier_reused`. At or after expiry, every owner request returns
`operation_expired`, even if a prior result exists; the old result is not replayed.
Profile payload-HMAC verification keys remain available through every operation created
under them for at least its seven-day lifetime; after expiry the server checks the
immutable expiry before any payload comparison.

#### `language_profile.operation_nonreuse_tombstones`

| Field | PostgreSQL mapping | Rule |
|-------|--------------------|------|
| `operation_id` | `uuid` PK | Prevents a purged expired ID becoming new |
| `product_user_id` | `uuid` | Owner-only check and export/deletion contribution |
| `expired_at` | `timestamptz` | Original immutable expiry |

After 90 days, a full operation row may compact to this minimum record. Compaction
atomically replaces the full row and drops copied `AccountBindingId`, digest, key ID,
normalized choices, result payload, and session/document/correlation identifiers. The
tombstone is retained while its account remains active because FR-OFF-011 forbids later
resurrection; it is removed or irreversibly de-identified under account deletion. It
carries no binding, payload, language choices, result, session, document, or external
identity. After compaction, digest verification is not performed; the operation ID still
never becomes new.

#### `language_profile.profile_outbox`

| Field | PostgreSQL mapping | Rule |
|-------|--------------------|------|
| `event_id` | `uuid` PK | Versioned module-event identity |
| `event_type`, `event_version` | constrained text, integer | Initially `FirstLanguageSetAcceptedV1` |
| `aggregate_id`, `product_user_id` | `uuid` | Language set and owner references |
| `occurred_at` | `timestamptz` | Same transaction's server time |
| `payload` | bounded `jsonb` | Versioned internal event: set, operation, session, document, correlation, version; no selected language values |
| `available_at`, `attempt_count`, `processed_at`, `last_error_code` | operational fields | Durable bounded worker state |

The first accepted `LanguageSet` and its outbox event commit atomically. Later versions do
not emit the onboarding-completion event. The outbox remains feature-local; it is not a
general event platform.

#### `language_profile.profile_audit_records`

| Field | PostgreSQL mapping | Rule |
|-------|--------------------|------|
| `audit_id` | `uuid` PK | Server generated |
| `occurred_at` | `timestamptz` | Same transaction time for a profile mutation fact |
| `category`, `outcome`, `reason` | constrained bounded text | Profile change, ownership denial, operation-ID conflict, or catalogue/invariant denial |
| `product_user_id`, `operation_id`, `correlation_id` | nullable `uuid` | Access controlled; never metric labels |
| `rule_version`, `details` | bounded text, bounded `jsonb` | Allowlisted metadata only; no selected language values or raw mutation body |

This table is part of the module's owner export/deletion contribution. The profile
transaction inserts its applicable audit fact atomically with the logical operation
result, profile/head change, and outbox event. An ownership denial discovered before an
operation transaction uses a small independent insert that cannot expose the other
owner's identifiers.

### Profile mutation transaction and public precedence

1. API authentication and active-owner authorization run first. Repository lookup is by
   `(ProductUserId, OperationId)`; another owner receives non-enumerating
   `resource_not_found`.
2. Lock `profile_operations`. Evaluate `clock_timestamp()` after lock acquisition. At or
   after `expires_at`, return `operation_expired` without replay or mutation.
3. If terminal and before expiry, compare the canonical payload HMAC built from the
   stored operation `account_binding_id` (raw 16 UUID bytes) plus normalized language
   inputs: exact returns the recorded result, changed returns
   `operation_identifier_reused`. Request bodies never supply authoritative binding.
4. For the first well-formed submission, claim the HMAC and lock the owner's
   `language_profiles` head. If the locked head binding unexpectedly diverges from the
   operation's stored binding for the same owner, fail closed with security audit and
   non-disclosing `account_access_unavailable`. Validate catalogue roles and normalized
   set semantics.
5. An invalid request or stale observed version records a terminal logical result on the
   operation and leaves the head unchanged.
6. An unchanged semantic set records `unchanged` and creates no version.
7. A changed valid set inserts immutable set and targets, advances the head by exactly
   one, records the operation result and its module-owned audit fact, and, for version 1,
   inserts the outbox event. The profile, audit, and outbox writes are one PostgreSQL
   transaction; external logs/traces remain outside the commit dependency path.

All profile writers acquire locks in operation-then-head order. `READ COMMITTED`, the
unique owner/version constraint, and the locked head make server commit order decisive.
From one base version, one distinct changed mutation advances the head and every later
contender observes a stale version.

## `onboarding` Domain and Persistence

### Semantic delivery model

The backend selects section order, allowlisted semantic component/variant types,
allowlisted declarative actions, catalogue snapshot, presentation locale/direction, and
required fallbacks whose component type, variant, and actions can be supported
independently of each section's primary. Learning-language selection falls back to
`learning_language_selector_fallback` / `default`, not another
`language_role_selector` / `guided` instance. Vue owns widget internals, focus,
animation, and accessibility. The model contains no CSS, coordinates, arbitrary URL,
script, platform view class, or unrestricted command.

A document resolution request carries a client-generated `OperationId`; the server creates
the session, document-attempt, and correlation identifiers. The composition flow first
persists a draft resolution. If capabilities have no valid required fallback, it finalizes
that attempt as `compatibility_unavailable` and returns the three server identifiers so a
safe local fallback event can be owner-validated; no profile operation is authorized and
no public `AccountBindingId` is issued. A compatible flow calls
`language_profile.AuthorizeProfileOperation`, which creates or reuses the profile head and
stable binding, persists the operation with `ProductUserId` plus copied
`AccountBindingId`, and returns the binding through the public application result.
Onboarding finalizes issued document metadata with that binding in the same state
transition that moves the resolution from `draft` to `issued`, and only then returns the
document (preferred atomic-finalization). Draft rows keep `account_binding_id` null. If
finalization fails after authorization, the retained draft (still null binding) and the
profile-operation binding let an exact retry safely finish the same resolution.
Reservation at successful authorization starts the one logical operation for FR-OFF-007;
an expired cached document cannot reserve a new one, while the already reserved operation
keeps its separate seven-day delivery/replay lifetime.

### Logical tables

#### `onboarding.onboarding_feature_configurations`

| Field | PostgreSQL mapping | Rule |
|-------|--------------------|------|
| `feature_key` | bounded text PK | Exactly `language-profile-onboarding-enabled` for this slice |
| `enabled` | boolean | Controls delivery independently from experiment activation |
| `default_behavior`, `configuration_version` | constrained/bounded text | Guided default and reproducible rule version |
| `updated_at` | `timestamptz` | Server time |

This single-purpose row is not a generalized feature-flag platform.

#### `onboarding.onboarding_sessions`

| Field | PostgreSQL mapping | Rule |
|-------|--------------------|------|
| `onboarding_session_id` | `uuid` PK | Server-generated session identity |
| `product_user_id` | `uuid` | Owner reference through application boundary |
| `correlation_id` | `uuid` | Propagates through document, events, mutation, and completion |
| `status` | constrained text | `open`, `completed`, `exited`, or `expired`; exit does not prevent later completion |
| `created_at`, `expires_at` | `timestamptz` | Server times; session supports the bounded journey only |
| `completed_at`, `last_exit_at` | nullable `timestamptz` | Product facts, not experiment outcome by themselves |

#### `onboarding.screen_document_resolutions`

| Field | PostgreSQL mapping | Rule |
|-------|--------------------|------|
| `document_id` | `uuid` PK | Server-generated attempt/document identity, including a compatibility failure |
| `onboarding_session_id`, `product_user_id`, `operation_id`, `correlation_id` | `uuid` | Owner/session/request binding; operation ID is unique to one resolution attempt |
| `account_binding_id` | nullable `uuid` | Required for `issued` from `AuthorizeProfileOperation`; null for `draft` and `compatibility_unavailable` (atomic-finalization: set only on `draft` → `issued`) |
| `capabilities_digest`, `capability_rule_version` | fixed `bytea`, bounded text | Exact retry and compatibility-decision evidence without retaining an unbounded request |
| `resolution_state`, `failure_reason` | constrained text, nullable constrained text | `draft`, `issued`, or `compatibility_unavailable`; reason required only for the latter |
| `schema_version`, `document_version` | nullable bounded text, nullable integer | Required when issued; initial schema 1 and versioned semantic contract |
| `catalogue_version` | nullable `bigint` | Snapshot delivered with an issued document |
| `presentation_locale`, `direction` | nullable bounded/constrained text | Resolved locale and `ltr`/`rtl` when issued |
| `required_component_manifest`, `document_digest` | nullable bounded `jsonb`, fixed `bytea` | Allowlist/fallback evidence and canonical issued-document digest |
| `assignment_id`, `experiment_version`, `variant` | nullable typed fields | All null for guided outside assignment |
| `created_at`, `issued_at`, `expires_at` | `timestamptz`, nullable `timestamptz`, nullable `timestamptz` | Server times; issued cache validity is at most 24 hours |
| `timing_anchor_id`, `timing_anchor_key_id`, `timing_anchor_at` | nullable typed fields | Required only for assigned experiment delivery; context is bound into opaque signed timing evidence |

An exact retry of the same operation and capabilities returns the stored logical issued
document or compatibility failure. Changed capabilities use a new operation ID; no
changed-payload reuse silently changes a prior resolution and the old ID returns
`operation_identifier_reused`. A compatibility failure never
authorizes a mutation and never receives a public binding. The database stores validation
metadata rather than relying on the browser's copy. The complete successful document is
reproducible from versioned catalogue/configuration and remains canonical only as a
TypeSpec wire value, not a persistence entity. Onboarding obtains
`AccountBindingId` only through the public `AuthorizeProfileOperation` result.

#### `onboarding.experiment_configurations`

| Field | PostgreSQL mapping | Rule |
|-------|--------------------|------|
| `experiment_id`, `experiment_version` | bounded text, integer composite PK | `language-profile-onboarding-layout`, version 1 |
| `status` | constrained text | `draft`, `active`, `stopped`, `ended` |
| `guided_weight_bps`, `compact_weight_bps` | integer | 5,000 each; total 10,000 |
| `assignment_rule_version` | bounded text | Versioned length-prefix/hash/bucket rule |
| `outcome_window`, `review_window` | `interval` | 24 hours and 90 days |
| `started_at`, `stopped_at`, `stop_reason` | nullable fields | Safety and normal-stop evidence |
| `updated_at` | `timestamptz` | Server time |

This is the only experiment modeled. The table is not a generalized experimentation
platform.

#### `onboarding.experiment_assignments`

| Field | PostgreSQL mapping | Rule |
|-------|--------------------|------|
| `assignment_id` | `uuid` PK | Internal assignment identity |
| `product_user_id`, `experiment_id`, `experiment_version` | typed unique tuple | One sticky assignment per user/version |
| `variant` | constrained text | `guided` or `compact` |
| `bucket` | integer | `0..9999` deterministic bucket |
| `assignment_rule_version`, `eligibility_policy_version` | bounded text | Reproducibility inputs |
| `assigned_at` | `timestamptz` | Server time; not an exposure |

The bucket is SHA-256 over length-prefixed `ProductUserId`, experiment ID, version, and
assignment-rule version, then mapped to 10,000 buckets. No external identity or client
time participates. Without currently confirmed adult experiment eligibility, no new row
is created and no assignment is delivered or exposed. A previously persisted sticky row
remains dormant for reproducibility and may be reused only after eligibility is confirmed
again while the same experiment version remains active.

#### `onboarding.onboarding_event_ingestions`

| Field | PostgreSQL mapping | Rule |
|-------|--------------------|------|
| `event_id` | `uuid` PK | Client stable event ID |
| `product_user_id`, `onboarding_session_id`, `document_id` | `uuid` | Authenticated ownership and association |
| `event_type`, `schema_version` | constrained text, integer | Exactly one of the seven v1 event types |
| `correlation_id` | `uuid` | Shared with document, exposure, operation, and completion |
| `platform`, `application_version` | constrained/bounded text | Required client context; bounded analytics dimensions |
| `canonical_payload_hmac`, `payload_hmac_key_id`, `hash_rule_version` | fixed `bytea`, bounded text | Exact retry/change detection across key rotation; no raw event body required |
| `occurred_at`, `received_at` | `timestamptz` | Client-reported versus server-added time |
| `operation_id`, `assignment_id`, `experiment_id`, `experiment_version` | nullable typed fields | Required only for applicable event variants |
| `payload_projection` | bounded nullable `jsonb` | Event-type allowlisted fields only, such as bounded validation/exit/result reason; never arbitrary input |
| `timing_evidence_digest`, `elapsed_milliseconds` | nullable fixed `bytea`, nullable `bigint` | Exposure validation evidence without retaining a reusable opaque token |
| `ingestion_result` | constrained text | `recorded`, `counted`, or `diagnostic_only` |
| `diagnostic_reason` | nullable constrained text | Bounded reason; required only for diagnostic-only |
| `canonical_exposure_at` | nullable `timestamptz` | Present only when a rendered-variant event is counted |
| `created_at` | `timestamptz` | Server time |

Exact event-ID retries return the stored logical ingestion result. Changed-payload reuse
returns `event_identifier_reused` without changing the first row. Client
`onboarding_completed` is retained and associated for diagnostics, but canonical
completion is the accepted-first-LanguageSet projection below. Event-payload HMAC keys
remain verifiable through the configured 90-day deduplication lifetime.

#### `onboarding.onboarding_product_facts`

| Field | PostgreSQL mapping | Rule |
|-------|--------------------|------|
| `fact_id` | `uuid` PK | Server-generated projection identity |
| `fact_type` | constrained text | start, exit, validation, fallback, sync failure, or other non-exposure product fact |
| `natural_key_digest` | fixed `bytea` | Unique with fact type; unkeyed SHA-256 over versioned, length-prefixed high-entropy typed UUID inputs |
| `product_user_id`, `event_id` | `uuid` | Owner and source event |
| `onboarding_session_id`, `document_id`, `operation_id` | nullable `uuid` | Fact-specific association |
| `occurred_at`, `received_at` | `timestamptz` | Diagnostic and server time |
| `bounded_reason` | nullable constrained text | Exit/validation/sync/fallback reason |

Natural keys are session/type for start and exit, session/document for fallback, and
operation/result for synchronization failure. Validation attempts use the source event
ID and therefore remain distinct. Every digest input includes at least one random typed
UUID, so this non-secret uniqueness digest needs no key or rotation lifecycle. This
projection cannot alter profile state.

#### `onboarding.counted_exposures`

| Field | PostgreSQL mapping | Rule |
|-------|--------------------|------|
| `counted_exposure_id` | `uuid` PK | Server-generated |
| `product_user_id`, `experiment_id`, `experiment_version` | typed unique tuple | DM-010: at most one counted exposure |
| `assignment_id`, `event_id`, `onboarding_session_id`, `document_id` | `uuid` unique where applicable | Validated source bindings |
| `variant` | constrained text | Must equal sticky assignment and rendered document |
| `canonical_exposure_at`, `received_at` | `timestamptz` | Analysis time and ingestion time |
| `timing_mode` | constrained text | `online_received` or `offline_anchored` |
| `timing_rule_version` | bounded text | Exact validation rule |

An assigned or merely delivered document creates no row. Exposure insertion and its
event-ingestion result commit together.

#### `onboarding.profile_completion_projections`

| Field | PostgreSQL mapping | Rule |
|-------|--------------------|------|
| `language_set_id` | `uuid` PK | Deduplicates `FirstLanguageSetAcceptedV1` |
| `source_event_id` | `uuid` unique | Consumed profile outbox event |
| `product_user_id`, `operation_id`, `onboarding_session_id`, `document_id` | `uuid` | Late-association fields |
| `accepted_at`, `consumed_at` | `timestamptz` | Profile commit time and worker time |

The consumer inserts this projection and marks its source handled in one onboarding
transaction. It uses `FOR UPDATE SKIP LOCKED` polling through the profile module's event
port; duplicate delivery is harmless. Profile completion remains authoritative even when
analytics delivery is delayed or unavailable.

#### `onboarding.onboarding_audit_records`

| Field | PostgreSQL mapping | Rule |
|-------|--------------------|------|
| `audit_id` | `uuid` PK | Server generated |
| `occurred_at` | `timestamptz` | Server time |
| `category`, `outcome`, `reason` | constrained bounded text | Unsafe screen fallback, event ownership denial, assignment decision, or experiment safety stop |
| `product_user_id`, `document_id`, `assignment_id`, `correlation_id` | nullable `uuid` | Access controlled; never metric labels |
| `rule_version`, `details` | bounded text, bounded `jsonb` | Allowlisted non-language metadata only |

Screen and experiment application transactions write their own applicable audit facts.
No cross-schema audit call is required, and an unavailable external telemetry exporter
cannot erase this durable evidence.

### Exposure timing validation

Every experiment-bearing document includes an opaque compact JWS timing anchor using
HS256, a dedicated key ring, and type `lewo-onboarding-time-anchor+jwt`. It binds anchor
ID/time, document/session/correlation IDs, experiment/version, assignment/variant,
document expiry, key ID, purpose, issuer, and audience. It contains no selected languages
or external identity. Keys are injected by deployment secrets; active and previous keys
remain verifiable for at least nine days (24-hour document lifetime + 7-day event retry +
one-day operational margin).

The client records `performance.now()` when it accepts the anchor. At render it reports
the original opaque anchor and a non-negative integer elapsed duration. An event is
counted only when signature, purpose, binding, assignment, variant, key, and ranges all
validate and `anchor_at + elapsed` is compatible with document and retry bounds. That
sum is the candidate. Receipt before document expiry with
`received_at - candidate` in `[-2 seconds, +30 seconds]` is `online_received` and uses
`received_at`; otherwise a candidate no more than two seconds after receipt and no more
than seven days before it is `offline_anchored` and uses the candidate. Browser restart
or lost monotonic baseline, wall-clock-only evidence, future/out-of-range values, a bad
binding, or bad signature is `diagnostic_only`; neither `occurredAt` nor `receivedAt`
substitutes for an invalid
offline time.

This evidence proves the server anchor and its binding, not that an ordinary browser is
tamper-proof. It is authorized only for this low-stakes experiment telemetry and never
for authentication, product access, consent, adult eligibility, expiry extension, or
profile ordering.

### Outcome derivation

Canonical experiment outcomes are derived, not client events and not mutable stored
flags:

- associate a completion projection to the same owner/session/operation/document lineage;
- if accepted at or after `canonicalExposureAt` and within 24 hours, the outcome is
  `completed`;
- otherwise, only after the 24-hour window has matured, the outcome is `abandoned`;
- an explicit exit may supply one bounded reason but never creates a second outcome; and
- a completion with no counted exposure is excluded from experiment calculations.

The deterministic query inputs are counted exposure, completion projection, product
facts, outcome rule version, and an explicit server analysis cutoff. A report snapshot
persists aggregate counts, cutoff, configuration digest, rule version, and confidence
interval, but it is derived evidence rather than a new generalized analytics platform.
Analysis is withheld while eligible profile outbox events remain unconsumed.

#### `onboarding.experiment_analysis_snapshots`

| Field | PostgreSQL mapping | Rule |
|-------|--------------------|------|
| `analysis_snapshot_id` | `uuid` PK | Server generated |
| `experiment_id`, `experiment_version`, `analysis_cutoff` | typed unique tuple | One immutable input snapshot at a server cutoff |
| `configuration_digest`, `input_watermark` | fixed `bytea`, bounded `jsonb` | Exact configuration and complete-consumer/backlog evidence |
| `outcome_rule_version`, `interval_algorithm_version` | bounded text | Includes versioned Newcombe-Wilson two-sided 95% interval rule |
| `guided_exposures`, `guided_completions`, `compact_exposures`, `compact_completions` | non-negative `bigint` | Sufficient primary-metric inputs |
| `guardrail_counts` | bounded `jsonb` | Fixed allowlist of sync, fallback, validation, abandonment, diagnostic, unassociated, and protection counts |
| `effect_point`, `effect_lower`, `effect_upper` | bounded numeric | Absolute completion-rate difference and interval |
| `decision`, `decision_reason` | constrained text | `compact_winner`, `inconclusive`, or `safety_stopped` with bounded reason |
| `created_at`, `expires_at` | `timestamptz` | Server time and centrally configured 90-day analytics retention |

As 24-hour windows mature, the same analysis rule can checkpoint de-identified sufficient
statistics before source rows reach their retention boundary. The final review combines
only complete checkpoints after the 90-day review cutoff and last outcome window. If a
required input cannot be safely checkpointed before retention, the run is inconclusive;
personal rows are not retained beyond policy merely to rescue the experiment.

## `api_runtime` Composition

`api_runtime` owns no domain tables. Its external-token middleware enforces one bounded
bearer token and calls the provider-neutral verifier; the Firebase adapter is replaceable
without changing a domain or wire type. After cryptographic authentication, every
protected workflow resolves and authorizes the current `ProductUser` through
`identity_access` before invoking another module.

The four v1 workflows compose ports in this order:

1. Profile read: authenticate -> resolve active owner and access/consent ->
   `language_profile.ReadLanguageProfile` (returns public `AccountBindingId`, never
   `ProductUserId`).
2. Screen resolution: authenticate -> resolve active owner and independent policy
   decisions -> read profile/onboarding status through `language_profile` -> create the
   `onboarding` session/resolution draft -> negotiate required fallbacks (finalize a typed
   compatibility failure with server IDs and no binding when impossible) -> select any
   eligible assignment -> `language_profile.AuthorizeProfileOperation` (create/reuse head
   binding; persist operation with owner + binding; return `AccountBindingId`) ->
   finalize/return the semantic document carrying that binding.
3. Profile mutation: authenticate -> active-owner check ->
   `language_profile.MutateLanguageProfile` (lookup by `ProductUserId` + `OperationId`;
   digest uses stored operation binding); analytics and telemetry are not on its commit
   dependency path.
4. Event ingestion: authenticate -> active-owner check ->
   `onboarding.IngestOnboardingEvent`; it validates all copied module references rather
   than querying foreign tables directly.

These are in-process calls, not internal HTTP. Each module commits only its own schema.
The screen-resolution workflow is safely retryable: a retained draft makes an operation
authorization created before finalization discoverable and finishable, so no cross-module
transaction coordinator is required.
Background loops use the same public ports and stop accepting work during graceful
shutdown.

## State Transitions

| Aggregate | Allowed transition | Guard and effect |
|-----------|--------------------|------------------|
| External identity mapping | absent -> mapped | Reliable access/consent, active lifecycle, no non-rebind tombstone; unique race resolves one winner |
| Product user access | active -> disabled/deletion_pending/deleted | Immediately deny all protected reads/writes; deletion workflow later removes/de-identifies owned rows |
| Profile head | absent -> version 0 head with stable `AccountBindingId` | First operation authorization creates head idempotently; uniqueness race discards loser binding; no routine rotation |
| Profile head | version 0 -> 1 -> 2 ... | Only a changed valid mutation at the locked current version; no backward transition; binding unchanged |
| Profile operation | authorized -> terminal | First well-formed canonical payload claims operation; terminal result is immutable; stored binding retained |
| Profile operation public state | authorized/terminal -> expired outcome | Server time at or after immutable expiry; never transitions back or replays |
| Screen resolution | draft -> issued/compatibility_unavailable | Required fallbacks resolve before operation authorization; `draft` and `compatibility_unavailable` keep null binding; `issued` sets binding in the same UPDATE as the state transition; failure returns server IDs and authorizes no mutation |
| Onboarding session | open -> exited | Explicit exit fact; session may still later complete |
| Onboarding session | open/exited -> completed | Accepted first LanguageSet; completion dominates experiment outcome |
| Onboarding session | open/exited -> expired | Server cleanup after bounded journey when not completed |
| Experiment configuration | draft -> active -> stopped/ended | Activation gates pass; protection regression forces stopped; no new assignment after stop/end |
| Assignment | absent -> sticky assigned | Confirmed adult eligibility and active experiment; row is immutable for version 1 |
| Event ingestion | absent -> recorded/counted/diagnostic_only | First event ID fixes payload hash and logical result; exact retry cannot change it |
| Counted exposure outcome | pending -> completed/abandoned (derived) | One completion inside 24h or mature window without completion; mutually exclusive |

## Worker and Failure Semantics

The Rust process runs small Tokio polling loops for profile outbox consumption, bounded
retention/deletion batches, and mature experiment report refreshes. PostgreSQL is the
only durable queue. Workers use short transactions, `FOR UPDATE SKIP LOCKED`, bounded
attempts/backoff, graceful shutdown, readiness lag metrics, and idempotent consumer keys.
Worker or telemetry failure never rolls back an accepted profile mutation. There is no
Kafka, Redis, `pg_cron`, generalized job framework, or separate worker deployable.

## Retention, Deletion, and Data Classification

One structured runtime configuration object is the operational source of all periods;
workers and telemetry deployment consume the same reviewed values.

| Data | Retention / deletion rule | Notes |
|------|---------------------------|-------|
| Active ProductUser, immutable LanguageSet history, and profile-head `AccountBindingId` | While account is active | Exportable; inaccessible immediately on lifecycle denial and removed/de-identified within 30 days of valid deletion instruction. The system MUST NOT intentionally reuse, recycle, or assign a previously stored `AccountBindingId` to another `ProductUser`. Each new binding is generated independently with a CSPRNG as UUIDv4. After deletion the old value is not retained solely as a permanent reuse registry. Accidental equality is bounded by UUIDv4 collision probability and is not an authorization property. Every request remains authorized by `ProductUserId`, never by `AccountBindingId`. |
| Raw external identity mapping/policy principal association | While active; deletion deadline 30 days | Raw subject never appears in logs/traces/events |
| Deleted identity non-rebind digest | 180 days | Pseudonymous, no ProductUser link; dedicated access and key policy |
| Full operation, event ingestion, product fact, assignment, exposure, completion, document metadata, analysis snapshot, outbox/dedup rows | 90 days unless still required by an active 7-day retry | Onboarding analytics/dedup retention; operation compacts to minimum nonreuse tombstone afterward |
| Operation nonreuse tombstone | While owning account is active | Minimum integrity state required by FR-OFF-011; export/deletion contribution |
| Module-owned identity, profile, and onboarding security audit | 365 days | On deletion, personal links are removed/de-identified within 30 days while bounded non-personal security facts may remain |
| Structured logs | 60 days | External sink; redacted |
| Distributed traces | 14 days | External sink; redacted |
| Screen/catalogue cache in browser | At most 24 hours | Partitioned by `(AccountBindingId, OnboardingSessionId)`; purge on terminal flow, incompatibility, or account switch |
| Pending browser mutation | Until terminal result or operation expiry, at most 7 days | One per active session; no bearer token stored |
| Pending browser exposure | 10 attempts or 7 days, whichever first | Diagnostic after exhaustion; never blocks mutation |
| PostgreSQL backups | Daily encrypted off-host, at most 90 days | Account data ages out by backup deadline; quarterly restore evidence |

Language catalogue revisions remain while referenced by canonical profile history. Timing
anchor verification keys remain at least nine days. Retention jobs delete in bounded,
observable batches and are safe to retry. Time-based compaction of a full operation to a
tombstone removes copied `account_binding_id` with the full row; retention queries MUST
NOT return binding in telemetry; active operations before expiry are not compacted. Export
queries run through each module's owner port and include profile-head mapping plus copied
bindings from still-existing full operation rows (tombstones have no binding to export);
deletion orchestration itself remains outside this slice and MUST remove profile-head and
copied full-operation bindings without leaving binding in audit/outbox/error details.

## Fixture and Test Evidence Map

The names below define stable fixture families; TypeSpec examples, Rust tests, PostgreSQL
integration data, and web end-to-end tests may share the same canonical JSON inputs where
the representation is a wire value.

| Fixture family | Model paths exercised | Required evidence |
|----------------|-----------------------|-------------------|
| `auth/jwt-trust-matrix` | Firebase adapter -> exact principal -> policy lookup | Missing, expired, invalid signature/algorithm/kid/audience/issuer/time, oversized token, signing-key outage, and valid token yield exact typed outcomes with zero unsafe DB access (FR-AUTH-001..003, RISK-001) |
| `identity/first-access-100` | policy principal/state, product user, mapping transaction | 100 concurrent requests create one user/mapping; 100 repeats resolve the same ProductUserId (AC-US1-001/002, DM-001/002) |
| `eligibility/decision-cross-product` | independent access, consent, adult decisions | Access/consent unknown or unavailable fail closed; non-confirmed adult state yields guided with zero assignment/exposure (SC-001/012, RISK-019/020) |
| `identity/lifecycle-and-conflict` | lifecycle, mapping conflict, tombstone | Disabled/deleted/conflicting mappings disclose no data; every conflict audits and returns `account_access_unavailable` without mapping details; deleted identity cannot restore retained product data for 180 days |
| `authorization/two-owner` | all owner-bound repositories | User B cannot read, submit, retry, enumerate, or receive User A profile/operation/event result (RISK-003/011) |
| `profile/role-invariants` | catalogue, normalization, set/targets, head | Empty/duplicate/>5/native-target/unsupported/script-required/RTL/region fixtures return exact result and preserve head (DM-003..008, FM-LS-001..003) |
| `profile/sequential-10000` | head and immutable versions | 10,000 changed saves make exact 1..10,000 sequence and one head; 100 unchanged saves add no row (AC-US2-001/002) |
| `profile/two-client-race-1000` | operation-then-head locking | From one base, exactly one distinct change commits and the other returns version conflict in 1,000 races (AC-US2-003) |
| `operation/replay-and-resurrection` | operation, HMAC, result, nonreuse tombstone | 100 concurrent exact retries create at most one version; changed payload conflicts; every request at/after expiry is expired; compacted IDs never become new (SC-004, RISK-010) |
| `catalogue/support-change` | immutable set plus current option revision | Current support annotation changes without rewriting stored IDs/version (AC-US2-004) |
| `screen/capability-and-forbidden` | document metadata, allowlists, fallbacks | Older/current/newer/future capability matrices choose highest mutual schema; optional unknown skips; required unsupported falls back including `learning_language_selector_fallback` / `default` independent of `language_role_selector` / `guided`; arbitrary code/URL/action never executes (SC-003, RISK-006) |
| `experiment/assignment-aa` | configuration and assignment | Fixed users remain sticky, exact 50/50 rule distribution is reproducible, and equivalent variants show no instrumentation bias (SC-005, RISK-007/008) |
| `event/idempotency-natural-keys` | ingestion and product facts | Exact event retry returns one result; changed ID payload rejects; start/exit/fallback/sync natural keys count once; validation attempts remain distinct (FR-EXP-011) |
| `exposure/render-and-time` | document, assignment, signed anchor, ingestion, exposure | Receipt/cache creates zero exposure; online, valid anchored offline, delayed, skewed, restarted, forged, mismatched, and out-of-range inputs produce expected counted/diagnostic result (AC-US3-003/004/006, RISK-016) |
| `outcome/exit-completion-window` | exposure, exit fact, completion projection | Exit retries count once; in-window completion wins; out-of-window and mature no-completion derive one abandonment; no exposure means exclusion (AC-US3-007, DM-012, RISK-018) |
| `offline/account-reconnect` | browser partition `(AccountBindingId, OnboardingSessionId)`, operation, exposure, profile | One pending mutation, token-expiry pause, account isolation on binding change, exposure-first attempt, mutation independence, 10-attempt/7-day bound (AC-US4-001..005, RISK-011/017) |
| `retention/export-delete` | every owned personal-data table | Owner export includes only that owner; configured boundaries compact/delete correctly; active data is inaccessible/deleted in 30 days and backup deadline is 90 days (RISK-012) |
| `observability/faults-and-rate` | application ports and workers | Bounded signals/redaction, exact quotas, mapping conflict alert, 5 consecutive sync failures, and >5% across 20/24h thresholds (RISK-013) |
| `a11y-localization-browser` | wire semantics plus Vue rendering | Guided/compact/fallback pass WCAG 2.2 AA, keyboard, screen-reader, RTL, NFC, plural/number, script/region, and latest-two browser matrix (RISK-015) |
| `migration/rollback-restore` | initial schema, catalogue, durable state, backups | Empty -> first save, prior client, forward/rollback compatibility, accepted-state preservation, daily backup restore within RPO/RTO (Migration Requirements) |
| `capacity/cost` | full same-origin deployment | p95 interactive <2s, p99 terminal save <2s at 25 concurrent sessions, projected 1,000-user monthly cost <= USD 100, no AI/media call (SC-007, RISK-014) |

Property tests additionally generate normalized target sets, version sequences,
assignment inputs, event orderings, and explicit server cutoffs. PostgreSQL integration
tests use the production major version. No arbitrary coverage percentage substitutes for
the named evidence above.
