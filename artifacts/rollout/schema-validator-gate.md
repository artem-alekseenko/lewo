# JSON Schema Validator Dependency Gate

**Feature**: `001-language-profile-onboarding`
**Task**: T019 / T020
**Date**: 2026-12-19 (revalidated for 0.66.1; previously accepted 0.63.2 on 2026-11-29)
**Status**: **Accepted — jsonschema 0.66.1**

## Candidate

| Item | Value |
|------|-------|
| Crate | `jsonschema` |
| Version | **0.66.1** |
| Draft | 2020-12 (`Draft::Draft202012`) |
| Format validation | enabled (`should_validate_formats(true)`) |

## Exact command

```bash
cargo run --locked \
  --manifest-path backend/dependency-probes/Cargo.toml \
  --bin json_schema_draft2020
```

Optional override:

```bash
export CONTRACTS_JSON_SCHEMA_DIR=specs/001-language-profile-onboarding/contracts/generated/json-schema
```

## Local `$id` / alias publication policy

1. **Exact keys first**: every on-disk filename and every schema `$id` string is stored as an
   exact lookup key.
2. **Canonical document**: for each file, the canonical key is `$id` when present, otherwise
   the filename.
3. **Unique basename alias**: the final path segment of each exact key may be registered as a
   basename alias **only when** it maps to a single canonical document. Basename aliases are
   part of the local flat-file publication policy for TypeSpec’s repository-relative `$ref`
   style (e.g. `"$ref": "CorrelationId.json"`).
4. **Collision fail-closed**: if two distinct canonical documents claim the same basename,
   schema-store load fails with `ambiguous basename alias`.
5. **Resolution order** in the custom `Retrieve` implementation:
   - reject `http://` / `https://` (no remote fetch);
   - exact match on the URI string and `./`-trimmed form;
   - then unique basename alias only if recorded.
6. Changing publication to a public schema host later requires a compatibility review
   (research §14).

## `$defs` evidence

| Evidence | Result |
|----------|--------|
| Generated TypeSpec JSON Schema set currently emits `$defs` | **No** (`generated_defs=absent_in_typespec_output`) |
| In-memory Draft 2020-12 schema with `$defs` + `#/$defs/...` `$ref`, valid instance accepted | **pass** |
| Same schema, invalid instance rejected with deterministic error | **pass** |

`$defs` support is proven on the selected validator independently of generated output.

## Other probe cases

| Case | Result |
|------|--------|
| Local schema store load (with collision protection) | pass |
| Negative basename-alias collision test | pass |
| Draft 2020-12 validator build | pass |
| Valid fixture `account-access-unavailable.json` | pass |
| Invalid fixture rejected with deterministic error text | pass |
| `const` + relative `$ref` on error leaf schema | pass |
| String `format: uuid` (`CorrelationId`) | pass |
| No remote network schema fetching | pass |
| `oneOf` discriminated union (`OnboardingEvent`) | pass |

Overall: `json_schema_draft2020: PASS`

## Consumer conformance

This document is the single normative policy for:

- generated schema `$id` registration;
- exact-key lookup;
- `./`-trimmed lookup;
- unique basename aliases;
- ambiguous basename fail-closed behavior;
- relative `$ref` resolution;
- remote HTTP/HTTPS retrieval rejection.

The policy is implemented independently by:

- `backend/dependency-probes/src/bin/json_schema_draft2020.rs` (Phase 2 dependency gate probe; not production runtime code);
- `backend/crates/lewo_tests/tests/contract_typespec_schema_validation.rs`;
- `web/src/shared/contracts/loadSchemas.ts`.

Independent implementations are required because the consumers use different languages
and validator libraries. They must remain behaviorally aligned through conformance tests
in the probe, Rust `contract_*` schema-store tests, and web
`web/tests/contract/schema_registration.test.ts`.

Do not introduce a generalized cross-language schema-store package for this feature.

## Decision

**Selected validator: `jsonschema` 0.66.1**
**`$id` policy: exact keys + unique basename aliases under `contracts/generated/json-schema/`**

The locked `json_schema_draft2020` probe passed every case above with the 0.66.1 pin.
The previously accepted version was 0.63.2.
