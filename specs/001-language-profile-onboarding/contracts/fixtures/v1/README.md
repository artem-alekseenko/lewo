# v1 fixture policy

Machine-readable expectations for every JSON file in this tree (except
`README.md` and `manifest.json`) live in [`manifest.json`](manifest.json):
`path`, `rootSchema`, `expected`, `rejectionLayer`, `errorOrInvariantId`, and
`rationale`. Rust (`contract_typespec_schema_validation.rs`) and web contract
tests validate fixtures against generated JSON Schema and declared application
invariants.

Every positive fixture must validate against the generated v1 JSON Schema; every
negative fixture must name the violated invariant and be rejected either by
schema validation or by the application rule identified in the fixture
manifest.

At minimum, fixture coverage must include:

- all `ScreenDocument` component/fallback semantic variants, including
  `learning_language_selector_fallback` / `default` as the learning-language
  and compact guided-fallback selector, assigned and guided-without-assignment
  reasons, optional timing-anchor presence, direction, and known/unknown
  skippable text-extension tuples;
- client capability matrices proving every required section has a fallback
  whose component type, variant, and actions are independently supportable by
  the requesting client (no required section may reuse the same unsupported
  component/variant tuple as both primary and fallback);
- accepted and unchanged profile mutation outcomes plus every typed 422 and
  non-validation error code, including HTTP 409 `account_access_unavailable`
  for every protected operation and as a `SynchronizationFailureCode` on
  `synchronization_failed`;
- `account_access_unavailable` fixtures whose context contains no issuer,
  external subject, competing `ProductUser` identifiers, or other mapping
  details, and whose retry guidance is that an unchanged automatic retry does
  not resolve the conflict;
- all seven onboarding event variants and all three ingestion outcomes;
- exact operation/event replay, changed-payload reuse, expiry boundaries, stale
  versions, target-language limits, and BCP 47/NFC application validation;
- valid, expired, mismatched, discontinuous, and replayed timing evidence;
- capability downgrade, unknown optional sections, provider-neutral platform
  values, and no-compatible-document behavior with server-issued document,
  session, and correlation identifiers.

Planning examples under this directory illustrate required shapes; they are not
an alternate contract source. Generated schemas and fixture expectations must
never be edited as substitutes for changing the TypeSpec source.
