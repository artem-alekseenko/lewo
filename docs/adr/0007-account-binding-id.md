# ADR 0007: Stable Server-Issued Account Binding for Offline Partitioning

- **Old path**: `specs/001-language-profile-onboarding/adrs/0007-account-binding-id.md` (ADR 0007 of feature 001)
- **Status**: Accepted; amended by [ADR 0001 of feature 031](../../specs/031-current-state-baseline/adrs/0001-initial-schemas.md):
  the section "Schema migration fail-fast policy" no longer applies, because the initial migrations
  `backend/migrations/language_profile/2001_language_profile.sql` and `backend/migrations/onboarding/3001_onboarding.sql` create the
  binding columns with their tables. The TypeSpec source named below is now `contracts/onboarding/v1/common.tsp`. Requirement
  identifiers and task numbers below are those of feature 001.
- **Date**: 2026-07-30
- **Decision owners**: Identity, language-profile, API, and client architecture
- **Related requirements**: FR-OFF-001, FR-OFF-002, FR-OFF-003, FR-OFF-004,
  FR-OFF-006, FR-OFF-011, FR-AUTH-010, FR-SEC-005, FR-SEC-006, FR-SEC-007,
  FR-SEC-008, DM-009, FM-OWN-001, FM-OFF-003, RISK-003, RISK-011

## Context and evidence

Authenticated onboarding must support one pending offline mutation per active
session without leaking another account's cached document, catalogue, or mutation
envelope (FR-OFF-004, FM-OFF-003, RISK-011). The server already authorizes every
protected request from the authenticated `ProductUserId` after JWT verification
and identity resolution (FR-AUTH-010, FM-OWN-001, RISK-003). The public wire
contract previously exposed `ProductUserId` on `LanguageProfileView` and
`ScreenDocument`, which invited browser storage of the internal owner identifier
and blurred the offline partition key with backend authority.

No production `/api/v1` endpoint is deployed, no public SDK or external consumer
release exists, and profile/screen implementation tasks beginning at T096 remain
incomplete. Correcting the unpublished v1 baseline therefore requires no contract
major under ADR 0003 of feature 001 (TypeSpec v1 contract, not carried over to this directory).

## Decision

Introduce `AccountBindingId` as a stable, server-generated, feature-scoped
pseudonymous public partition identifier for a `ProductUser` after its
language-profile head exists.

```text
authenticated ProductUser
        │
        ├── internal authority: ProductUserId
        │
        └── public offline partition key: AccountBindingId
```

### Identifier semantics

`AccountBindingId` is an opaque public alias of the internal owner for this
feature scope only. Mandatory properties:

- created only by the server with a CSPRNG;
- clients cannot choose or change the value;
- independent of `ProductUserId` (not a copy, hash, encryption, or formatting of it);
- a `ProductUser` may have no `AccountBindingId` before a language-profile head is
  initialized;
- each `language_profile` head has exactly one `AccountBindingId`;
- after the first successful profile-operation authorization creates the head, that
  binding remains stable for the `ProductUser` while the head exists;
- one binding belongs to exactly one `ProductUser`;
- stable across onboarding sessions, login/logout, and additional external-identity
  mappings to the same `ProductUser` once the head exists;
- not created in advance in `identity_access`;
- not a bearer credential; knowledge of the binding grants no profile access;
- every protected request still performs JWT verification, identity resolution, and
  owner authorization;
- never used instead of authenticated `ProductUserId` for server authorization.

### Format

- RFC-compatible UUID variant, version 4;
- nil UUID forbidden;
- non-UUIDv4 values forbidden at server-side construction;
- PostgreSQL type: `uuid`;
- TypeSpec: `@format("uuid") scalar AccountBindingId extends string`;
- wire output: canonical lowercase hyphenated UUID text;
- canonical operation-digest representation: exact 16 UUID bytes in network/RFC order;
- clients treat the value as an opaque string and MUST NOT parse its semantics.

UUIDv4 supplies sufficient randomness for a pseudonymous partition identifier. It is
not a secret and is never the sole authorization factor. TypeSpec `@format("uuid")`
constrains structural wire shape; UUID version 4 remains an application invariant.

### Scope

Applied for:

- `LanguageProfileView`;
- `ScreenDocument`;
- IndexedDB partitioning;
- account-switch detection;
- profile-operation authorization state;
- canonical operation digest;
- owner-scoped export/deletion contribution.

Not applied as:

- experiment assignment unit;
- database owner key;
- replacement `ProductUserId` inside the backend;
- external identity or Firebase subject;
- metric label, tracing attribute, or logging correlation identifier.

## Ownership and persistence

### Data owner

`language_profile` owns the binding mapping because:

- binding is required for profile mutation and the bounded offline flow;
- `language_profile` already owns the profile head and operation authorization;
- the profile head is created on first operation authorization;
- `identity_access` need not grow a feature-specific entity;
- no cross-schema foreign key is introduced.

### Profile head

`language_profile.language_profiles` gains:

| Field | PostgreSQL mapping | Rule |
|-------|--------------------|------|
| `account_binding_id` | `uuid` NOT NULL UNIQUE | Server-generated UUIDv4; stable for the owner; never derived from `product_user_id` |

Relationship:

```text
product_user_id      UUID PRIMARY KEY
account_binding_id   UUID UNIQUE NOT NULL
```

Idempotent head creation on first successful operation authorization:

1. repository looks up the head by `ProductUserId`;
2. if absent, the server generates a new UUIDv4;
3. head and binding insert atomically;
4. uniqueness races converge to one committed row;
5. the losing candidate binding is discarded;
6. an existing head never receives a new binding on ordinary retry.

The browser MUST NOT generate the binding, and request bodies MUST NOT supply it.

### Profile operation copy

`language_profile.profile_operations` gains:

| Field | PostgreSQL mapping | Rule |
|-------|--------------------|------|
| `account_binding_id` | `uuid` NOT NULL | Authoritative binding copied from the locked profile head at operation authorization |

Copying keeps operation authorization self-contained, preserves exact-retry account
context, prevents rotation or head corruption from rebinding an old operation, feeds
the canonical digest from authorization-time state, and removes any need for a
client-supplied binding.

`account_binding_id` is stored only on the full operation row. It is required through
expiry for digest verification and exact replay. When compaction replaces the full row
with `operation_nonreuse_tombstones`, the tombstone MUST NOT retain `AccountBindingId`,
digest, key ID, normalized choices, result payload, or session/document/correlation
identifiers. The tombstone keeps only the existing minimal non-resurrection contract:
`operation_id`, the internal owner reference or approved irreversible owner
representation, and original `expired_at`. After compaction, no digest verification runs;
the operation ID still never becomes new.

### Screen resolution copy

`onboarding.screen_document_resolutions` gains:

| Field | PostgreSQL mapping | Rule |
|-------|--------------------|------|
| `account_binding_id` | nullable `uuid` | Required for `issued`; null for `draft` and `compatibility_unavailable` |

Preferred atomic-finalization model: binding is written in the same UPDATE that
transitions `draft` → `issued`. Draft rows keep `account_binding_id IS NULL`. If
finalization fails after authorization, the profile operation retains the binding so
an exact retry can finish the same resolution without storing binding on the draft.
Compatibility failure never receives a binding. Onboarding MUST NOT invent a binding
for failed capability negotiation.

On successful resolve the value arrives through the public
`language_profile.AuthorizeProfileOperation` result. Onboarding MUST NOT read
`language_profile` tables directly.

## Wire contract

TypeSpec adds `AccountBindingId` in `contracts/v1/common.tsp`. Public models replace
`productUserId: ProductUserId` with `accountBindingId: AccountBindingId` on
`LanguageProfileView` and `ScreenDocument`. `ProductUserId` is removed from the
public TypeSpec v1 source set when unused; it remains the canonical internal backend
owner ID.

`ProfileMutationRequest` does **not** carry `accountBindingId`. Mutation authorization
reads the stored operation binding after authenticating `ProductUserId`.

Cross-field application invariant
(`TS-ScreenDocument-accountBindingId-currentProfile-match`): when
`ScreenDocument.currentProfile` is present,

```text
ScreenDocument.accountBindingId
==
ScreenDocument.currentProfile.accountBindingId
```

Domain assembly (T124) accepts one authoritative `AccountBindingId`, rejects mismatch
before wire serialization, never invents binding for compatibility failure, and never
copies binding from an arbitrary profile DTO without equality check. Schema-valid
application-negative fixture
`screen-document/application-negative/account-binding-current-profile-mismatch.json`
classifies the case; runtime/domain rejection evidence belongs to T124 and its
`screen_document_*` regression task.

## Authorization boundary

### Screen resolution

```text
verified token
→ ResolveProductUser
→ AuthorizeActiveUser
→ language_profile.AuthorizeProfileOperation(ProductUserId, OperationId, session/document/correlation)
→ create/reuse profile head and AccountBindingId
→ persist profile operation with ProductUserId + AccountBindingId
→ return authorization metadata + AccountBindingId
→ onboarding finalizes ScreenDocument
→ client receives AccountBindingId
```

### Mutation

```text
verified token
→ ResolveProductUser
→ AuthorizeActiveUser
→ lookup operation by (ProductUserId, OperationId)
→ enforce operation owner and expiry
→ read stored AccountBindingId from operation
→ build canonical digest
→ replay / reuse / first-use handling
```

A different owner with the same `OperationId` receives non-enumerating
`resource_not_found`. If the stored operation binding and current profile-head binding
unexpectedly diverge for one `ProductUserId`, fail closed: do not accept the mutation,
do not rebind the operation, write a security audit, return bounded non-disclosing
`account_access_unavailable`, and never include both binding values in errors or logs.

## Canonical operation digest

Version-1 canonical operation digest input is:

```text
domain separator
digest-format version
AccountBindingId raw 16 UUID bytes
observed-version presence marker
optional observed-version u64 BE
native LanguageOptionId
learning LanguageOptionId
target count u32 BE
sorted target LanguageOptionIds
```

Binding comes only from the server-owned operation record. Excluded inputs include
`ProductUserId`, client-supplied binding, `OperationId`, JWT, Firebase subject,
screen/document timestamps, correlation ID, retry count, client time, and result
fields.

`ProductUserId` authorizes the request but is not embedded in the low-entropy mutation
HMAC input. `AccountBindingId` partitions the canonical payload context without
revealing the owner ID. HMAC remains purpose-separated keyed HMAC-SHA-256. Changing
the binding changes the digest; target ordering does not; duplicate multiplicity before
domain validation is preserved.

## Offline partitioning

IndexedDB partition key:

```text
(AccountBindingId, OnboardingSessionId)
```

Rules:

- binding comes only from a schema-valid server response;
- JWT, Firebase UID, and `ProductUserId` are never stored;
- on a new online-resolved binding: same value opens that partition; different value
  immediately closes and hides the old partition;
- partitions are never copied or merged;
- an uncertain authenticated principal never shows an old partition;
- pending mutation is not submitted until online re-resolution;
- an old binding is not proof of current authorization;
- logout closes the partition and need not delete IndexedDB;
- account deletion makes the old partition unusable server-side.

## Lifecycle and deletion

| State | Binding behavior |
|-------|------------------|
| No profile head yet | `ProductUser` has no `AccountBindingId`; binding is not pre-created in `identity_access` |
| Active head exists | Exactly one stable binding for that head; no routine rotation; login/logout and new sessions do not change it; new external-identity mapping to the same `ProductUser` does not change it |
| Disabled | Binding retained; protected access denied; new responses do not issue it; offline sync paused/denied |
| Deletion pending / deleted | Access denied immediately; no new `ScreenDocument`; old bindings authorize no requests; `language_profile` deletion contribution removes the profile-head mapping and any copied full-operation binding inside the 30-day active-storage window (delete or atomically compact/de-identify full operations); operation tombstones continue to satisfy FR-OFF-011 without retaining binding; backup deletion completes within 90 days; deliberate reuse of a previously stored binding for another `ProductUser` is forbidden |

The system MUST NOT intentionally reuse, recycle, or assign a previously stored
`AccountBindingId` to another `ProductUser`. Each new binding is generated independently
with a CSPRNG as UUIDv4. After deletion the old value is not retained solely as a
permanent reuse registry. Accidental equality is bounded by UUIDv4 collision probability
and is not treated as an authorization property. Every request remains authorized by
`ProductUserId`, never by `AccountBindingId`.

`AccountBindingId` is pseudonymous personal data. It MUST NOT appear as a metric label,
span attribute, ordinary log field, error context, or audit detail. It is allowed only
in controlled owner-scoped storage and API responses. Owner-scoped export includes the
profile-head mapping and copied bindings from still-existing full operation rows;
tombstones export no binding because none is stored there. Binding is never used for
owner lookup.

## Security and privacy invariants

- public v1 contracts expose no `ProductUserId`;
- client-supplied binding is never authorization input;
- binding is never derived from `ProductUserId`;
- server authorization always uses authenticated `ProductUserId`;
- account switch isolates offline partitions;
- binding is never a bearer credential or telemetry label.

## Dependency rationale

Shared-kernel representation is `shared_kernel::AccountBindingId` because the ID is
created and owned by `language_profile` but copied through `language_profile`,
`onboarding`, and `api_runtime`. The shared kernel already holds opaque
product-generated identifiers and admits only representation plus safe constructors.
Generation, persistence, authorization, and business rules remain in the owner module.

Future opaque newtype shape:

```rust
pub struct AccountBindingId([u8; 16]);
```

Constructors MUST distinguish trusted server-generated UUIDv4, persisted UUID bytes,
and wire formatting. Forbidden:

```rust
From<ProductUserId> for AccountBindingId
From<AccountBindingId> for ProductUserId
```

No public accessor may convert a binding into a `ProductUserId`. `Debug` MUST be
redacted. This ADR records ownership only; it creates no Rust production code.

## Alternatives considered

- **ProductUserId in the public contract**: rejected because it reveals the internal
  owner identifier unnecessarily, encourages browser storage and coupling, and conflicts
  with a server-issued partition abstraction.
- **Binding copied from ProductUserId**: rejected because it is only a renamed internal
  ID and remains recoverable as the owner key.
- **HMAC(ProductUserId)**: rejected because a non-secret partition key would require a
  retained key family, rotation can change a stable client partition, and operational
  coupling is unnecessary.
- **Per-session binding**: rejected because it cannot provide stable account-level
  offline separation across sessions.
- **Self-contained encrypted token**: rejected because key/nonce/rotation complexity is
  unnecessary, increases the risk of treating the token as authorization evidence, and
  a stored random mapping is simpler to revoke.
- **Client-generated binding**: rejected because caller-controlled values cannot define
  owner boundaries.

## Consequences

- Public profile and screen models carry a pseudonymous binding instead of the internal
  owner ID.
- Offline stores partition by `(AccountBindingId, OnboardingSessionId)`.
- Canonical digests include raw binding bytes from the operation record.
- Implementation tasks (T096+) must introduce the shared-kernel type, additive
  `language_profile` migration, operation/resolution copies, and client partition
  behavior without changing task IDs or counts in this architectural step.
- Unpublished v1 contract baseline is corrected in place; no v2 is required without an
  external consumer release.

## Risks and mitigations

- **Treating binding as authorization**: mutation and screen flows always authenticate
  `ProductUserId` first; request bodies omit binding; documentation and tests forbid
  client authority.
- **Cross-account offline disclosure**: partition close on binding change, hide until
  online re-resolution, and server owner checks with non-enumerating denial.
- **Accidental telemetry of binding**: FR-SEC-005 and observability suites forbid binding
  as metric/log/trace labels.
- **Head/operation binding divergence**: fail closed with security audit and
  `account_access_unavailable` without disclosing values.
- **Deliberate UUID reuse after deletion**: forbidden. Active mappings remain protected by
  `UNIQUE`; fresh bindings use independent CSPRNG UUIDv4 generation; authorization never
  depends on binding equality; a permanent tombstone registry of every deleted binding is
  not required. Accidental UUIDv4 collision is not an authorization property.

## Schema migration fail-fast policy

No production `/api/v1` endpoint exists, repositories that write binding columns are not
yet implemented, and legacy operation digests do not include binding. Therefore additive
schema migrations MUST fail closed on any legacy row rather than synthesize binding:

- `language_profile/2003_add_account_binding_id.sql` preconditions: zero rows in
  `language_profile.language_profiles` and `language_profile.profile_operations`. Any
  row aborts the migration with a bounded diagnostic (no user identifiers), leaves the
  schema unchanged, and MUST NOT generate bindings or backfill operation digests. After
  the precondition passes, the migration atomically adds
  `language_profiles.account_binding_id uuid NOT NULL UNIQUE` and
  `profile_operations.account_binding_id uuid NOT NULL` without a permanent
  `DEFAULT gen_random_uuid()`. Binding creation remains application/repository head
  initialization.
- `onboarding/3003_add_account_binding_id.sql` preconditions: zero rows in
  `onboarding.screen_document_resolutions`. Any row aborts because onboarding must not
  read private `language_profile` tables, an old issued resolution cannot be safely
  supplied with an authoritative binding, and the feature is unpublished so backfill is
  not required. After the precondition passes, the migration adds nullable
  `account_binding_id` plus the draft/compatibility_unavailable/issued state constraint.

Silent or synthetic backfill of existing data is forbidden. Feature seed `3004_*` follows
schema migration `3003_*`; experiment seed `3005_*` follows `3004_*`.

## Migration and reversal

No production endpoint or external consumer exists at acceptance. The change corrects
the unpublished v1 TypeSpec baseline, fixtures, and planning documents. Reversal would
require a new ADR restoring public `ProductUserId` exposure and would be a breaking
wire change for any later consumer. Physical schema and Rust type introduction remain
implementation tasks after this ADR.

## Constitutional compliance

This decision implements Principles VIII, IX, XI, XIII, and XIV: explicit data ownership,
privacy minimization for public identifiers, TypeSpec as the external contract source,
idempotent offline behavior bound to an account partition, and an ADR for the
coordinated contract and offline-boundary change. Learning-core and AI principles are
not activated.
