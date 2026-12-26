# v1 fixture policy

Machine-readable expectations for every JSON file in this tree (except
`README.md` and `manifest.json`) live in [`manifest.json`](manifest.json):
`path`, `rootSchema`, `expected`, `rejectionLayer`, `errorOrInvariantId`, and
`rationale`. Rust (`contract_typespec_schema_validation.rs`) and web contract
tests validate fixtures against generated JSON Schema and declared application
invariants.

Fixtures are not an alternate contract source. Generated schemas and fixture
expectations must never be edited as substitutes for changing the TypeSpec
source.

## Phase 4 structural fixture baseline

Phase 4 must provide:

- a manifest entry for every JSON fixture;
- structurally valid positive fixtures;
- schema-negative fixtures;
- schema-valid application-negative fixtures;
- all `ScreenDocument` semantic component/fallback variants required by the
  current T032, including `learning_language_selector_fallback` / `default`;
- capability matrices and independent fallback tuples;
- all 27 variants of the current `ApiError` union;
- four operation-specific `account_access_unavailable` fixtures;
- no mapping details and no `retryable: true` in `account_access_unavailable`
  context;
- all seven onboarding event variants and all three ingestion outcomes;
- provider-neutral platform values `web`, `android`, and `ios`;
- known and unknown skippable extension examples;
- schema-level bounds and discriminator negatives.

Every negative fixture must identify the violated contract or application
invariant through `errorOrInvariantId`. Schema-negative fixtures must fail
generated-schema validation. Application-negative fixtures must remain
schema-valid and identify the deferred application rule responsible for their
future rejection.

For negative fixtures:

- `schema-negative` entries must not pass generated JSON Schema validation;
- `application-negative` entries must pass generated JSON Schema validation;
- application-negative fixtures are not evidence of already implemented runtime
  rejection;
- `errorOrInvariantId` is required for both negative categories.

Phase 4 verifies application-negative fixtures only for schema validity and
correct manifest classification. Phase 4 does not assert that future
application/runtime implementation already rejects these payloads.

## Deferred behavioral evidence

The following checks are required by later phases but are not conditions for
completing T032:

- exact operation replay, changed-payload operation-ID reuse, and operation
  expiry boundary — T114, T118;
- operation resurrection after compaction — T107, T115;
- ScreenDocument `accountBindingId` / `currentProfile.accountBindingId` match —
  T124, T143; the mismatch fixture is schema-valid and correctly classified as
  application-negative; runtime/domain rejection is owned by those tasks;
- exact event replay, changed-payload event-ID reuse, and event idempotency —
  T165, T168;
- timing evidence: expired, mismatched, discontinuous, and replayed — T156,
  T166;
- BCP 47 canonicalization, NFC normalization, and web normalized validation —
  T206, T240;
- HTTP endpoint rejection, ownership, and digest semantics — corresponding
  Phase 11–15 tasks.

These later tasks are not claimed complete by Phase 4 fixture coverage.
