# Early dependency gates index

**Feature**: `001-language-profile-onboarding`
**Task**: T331
**Date**: 2026-10-06
**Status**: **`indexed` — Phase 2 dependency decisions remain accepted as recorded; this index MUST NOT reopen them**

This file is the Phase 26 **reference index** for already-accepted Phase 2 dependency-gate
evidence. It binds the four gate records named by T331 and the T030 retained probe
regressions. It is not a new dependency-selection gate, not a version bump, not an
advisory-exception review, and not a production onboarding enablement switch.

T016, T018, T020, and T023 already recorded the accepted pins. T030 already retained the
probe regressions. T324 archived those four gate files as Phase 2 evidence **not
reopened**. T331 only indexes that bound evidence for the Phase 26 rollout surface
(research.md §14).

## Gate status

| Field | Value |
|-------|--------|
| Handoff / gate-record status | `indexed` |
| Phase 2 decisions reopened by this file | **no** |
| Production guided onboarding | **not controlled by this index** |
| New dependency pin, replacement, or advisory exception | **none** |
| Allowed later amendment | Only a later authorized task that explicitly re-opens a named Phase 2 gate, with a new probe run and a gate-file amendment. This index MUST NOT be that amendment |

```json
{
  "schema_version": "early-dependency-gates-index/1",
  "task": "T331",
  "handoff_status": "indexed",
  "phase2_decisions_reopened": false,
  "production_guided_onboarding": "not_controlled_by_this_index",
  "new_pin_or_replacement": false,
  "acceptance_record_ref": "artifacts/acceptance/record.md",
  "rc_image_digest_ref": "artifacts/security/image-digest.txt",
  "rc_image_digest": "sha256:10a35ca109ef0e93514c0d5780e1204f3417afd14c4e96252defbabc8daf58e3",
  "research_ref": "specs/001-language-profile-onboarding/research.md §14",
  "gates": [
    {
      "id": "sqlx-pg18",
      "record": "artifacts/rollout/sqlx-pg18-gate.md",
      "decision": "accepted",
      "selected": "sqlx =0.9.0",
      "source_tasks": ["T015", "T016"],
      "retained_probe": "backend/crates/lewo_tests/tests/contract_dependency_probes.rs",
      "retained_test": "contract_dependency_probe_sqlx_pg18_clean_bootstrap"
    },
    {
      "id": "jsonwebtoken",
      "record": "artifacts/rollout/jsonwebtoken-gate.md",
      "decision": "accepted",
      "selected": "jsonwebtoken 10.4.0",
      "source_tasks": ["T017", "T018"],
      "retained_probe": "backend/crates/lewo_tests/tests/contract_dependency_probes.rs",
      "retained_test": "contract_dependency_probe_jwt_rs256"
    },
    {
      "id": "schema-validator",
      "record": "artifacts/rollout/schema-validator-gate.md",
      "decision": "accepted",
      "selected": "jsonschema 0.48.1",
      "source_tasks": ["T019", "T020"],
      "retained_probe": "backend/crates/lewo_tests/tests/contract_dependency_probes.rs",
      "retained_test": "contract_dependency_probe_json_schema_draft2020"
    },
    {
      "id": "firebase-web-sdk",
      "record": "artifacts/rollout/firebase-web-sdk-gate.md",
      "decision": "accepted",
      "selected": "firebase 12.16.0",
      "source_tasks": ["T021", "T022", "T023"],
      "retained_probe": "web/tests/contract/firebase_token_probe.test.ts",
      "retained_test": "firebase_token_probe"
    }
  ]
}
```

## Bound Phase 2 gate records (not reopened)

Each row cites the authoritative gate file. Selected versions, `$id` policy, advisory
exception, and probe-scope limits remain those files' decisions. This index copies them
for rollout traceability only.

| Gate | Record | Decision (unchanged) | research.md §14 / origin | Original probe commands (historical; already executed) |
|------|--------|----------------------|--------------------------|--------------------------------------------------------|
| SQLx / PostgreSQL 18.4 | `artifacts/rollout/sqlx-pg18-gate.md` | **Accepted — `sqlx` =0.9.0**. Fallback 0.8.6 was not used. No SQLx offline metadata is checked in. | §14 “SQLx 0.9 / PostgreSQL 18 validation” — close before application implementation depends on SQLx macros or offline metadata | `cargo run --locked --manifest-path backend/dependency-probes/Cargo.toml --bin sqlx_pg18_prepare` then `--bin sqlx_pg18` |
| jsonwebtoken RS256/PEM | `artifacts/rollout/jsonwebtoken-gate.md` | **Accepted — `jsonwebtoken` 10.4.0** (`default-features = false`, `rust_crypto`, `use_pem`) with the documented temporary `RUSTSEC-2023-0071` exception on transitive `rsa 0.9.10` | §14 “`jsonwebtoken` maintenance/security review” — close before dependency approval | `cargo run --locked --manifest-path backend/dependency-probes/Cargo.toml --bin jwt_rs256` |
| JSON Schema Draft 2020-12 | `artifacts/rollout/schema-validator-gate.md` | **Accepted — `jsonschema` 0.48.1**. `$id` policy: exact keys + unique basename aliases under `contracts/generated/json-schema/`; remote HTTP/HTTPS retrieval rejected | §14 “Generated-schema fixture validator and public JSON Schema `$id`” — close before the first contract CI workflow; public schema host still requires a later compatibility review | `cargo run --locked --manifest-path backend/dependency-probes/Cargo.toml --bin json_schema_draft2020` |
| Firebase web SDK | `artifacts/rollout/firebase-web-sdk-gate.md` | **Accepted — `firebase` 12.16.0** (exact pin in `web/package.json` + lockfile). Persistence defaults and live credential exchange remain outside that gate | Phase 2 T021–T023 / FR-AUTH-011 (not the §14 Firebase **revocation-latency** row; that row is T329) | `npm test --prefix web -- --run tests/contract/firebase_token_probe.test.ts` |

Standalone probe workspace `backend/dependency-probes/` remains test/probe-only and is
not a production crate dependency (`sqlx-pg18-gate.md` Deviations).

## Retained probe tests (T030)

Phase 2 standalone bins stay the implementation of the probes. T030 retained them as
automated regressions; T331 only names those retained entry points.

| Gate | Retained path | Discoverable test / command | Registry |
|------|---------------|-----------------------------|----------|
| SQLx / PostgreSQL 18.4 | `backend/crates/lewo_tests/tests/contract_dependency_probes.rs` | `contract_dependency_probe_sqlx_pg18_clean_bootstrap` | Rust `contract_` prefix; `cargo test --locked --workspace contract_` |
| JWT RS256/PEM/malformed | same file | `contract_dependency_probe_jwt_rs256` | same `contract_` prefix |
| Draft 2020-12 JSON Schema + `$id` | same file | `contract_dependency_probe_json_schema_draft2020` | same `contract_` prefix |
| Firebase web token acquisition | `web/tests/contract/firebase_token_probe.test.ts` | `npm test --prefix web -- --run tests/contract/firebase_token_probe.test.ts` (also via `npm run test:contract --prefix web`) | **not** Rust `contract_`; **not** `verify-quickstart-filters.sh` |

T030 already documented that the Firebase Vitest probe is a separate automated
regression outside the Rust quickstart filter registry. This index does not move it
into that registry.

## Decisions this index MUST NOT reopen

1. **SQLx 0.9.0 / PostgreSQL 18.4** remains the accepted pin. T331 does not re-run the
   clean-bootstrap probe as a new selection gate and does not fall back to 0.8.6.
2. **jsonwebtoken 10.4.0** remains accepted, including the **temporary, narrowly scoped**
   `RUSTSEC-2023-0071` exception recorded in `jsonwebtoken-gate.md`. T331 does not treat
   raw `cargo audit` as a new fail/pass of that crate and does not broaden or close the
   exception. Ongoing production advisory enforcement remains the already-accepted T301
   policy (`deploy/scripts/dependency-advisories.sh`, `backend/deny.toml`).
3. **jsonschema 0.48.1** and the local `$id` / basename-alias publication policy remain
   as recorded. T331 does not change publication to a public schema host (research §14
   still requires a compatibility review for that later change).
4. **firebase 12.16.0** remains the accepted web SDK pin. T331 does not treat the
   retained Vitest probe as evidence of live Firebase credential exchange, staging-project
   token issuance, production JWT verification, or Firebase persistence defaults.
5. Probe binaries stay out of the production workspace graph. Production crates must not
   depend on `lewo_dependency_probes`.

Indexing these records at Phase 26 is **not** a new research §14 close. The SQLx,
jsonwebtoken, and schema-validator rows already closed in Phase 2. The remaining §14
rows (Policy Principal Provisioning Boundary, production TLS proxy and telemetry sinks,
latest-two Safari evidence, Firebase revocation latency and adult-evidence privacy) are
neighboring Phase 26 gates and are not decided here.

## Bound prior evidence

| Binding | Path / identity |
|---------|-----------------|
| T016 SQLx gate | `artifacts/rollout/sqlx-pg18-gate.md` (accepted `sqlx` =0.9.0) |
| T018 JWT gate | `artifacts/rollout/jsonwebtoken-gate.md` (accepted `jsonwebtoken` 10.4.0 + documented exception) |
| T020 schema-validator gate | `artifacts/rollout/schema-validator-gate.md` (accepted `jsonschema` 0.48.1 + `$id` policy) |
| T023 Firebase web SDK gate | `artifacts/rollout/firebase-web-sdk-gate.md` (accepted `firebase` 12.16.0) |
| T030 retained probes | `backend/crates/lewo_tests/tests/contract_dependency_probes.rs`; `web/tests/contract/firebase_token_probe.test.ts` |
| T324 acceptance record | `artifacts/acceptance/record.md` (Phase 2 retained probe gates listed as not reopened; this index left to neighboring-task authority) |
| T301 pin/exception enforcement | `deploy/scripts/dependency-advisories.sh` (existing accepted CI; not a T331 change) |
| research.md §14 | `specs/001-language-profile-onboarding/research.md` |
| T297 RC image digest | `artifacts/security/image-digest.txt` (`sha256:10a35ca109ef0e93514c0d5780e1204f3417afd14c4e96252defbabc8daf58e3`) |

## Non-claims

- T331 did **not** re-execute Phase 2 probe binaries as a new selection campaign.
- T331 did **not** change `sqlx`, `jsonwebtoken`, `jsonschema`, or `firebase` pins,
  lockfiles, `backend/deny.toml`, or probe workspace manifests.
- T331 did **not** close, reopen, or replace the T018 `RUSTSEC-2023-0071` exception.
- T331 did **not** implement registration, consent, age, admin, catalogue-admin, or a
  production Policy Principal Provisioning Boundary producer.
- This file is **not** `artifacts/rollout/rc-summary.md` and does not declare
  implementation-complete versus remaining Phase 26 gates open/closed.
- Neighboring T325 policy-principal, T326 catalogue, T327 Ansible sinks, T328 browser
  matrix, T329 Firebase privacy, T330 experiment activation, and T332 RC summary are
  out of scope except as cited evidence bindings.
- Secrets, tokens, credentials, issuer/subject values, and environment dumps are not
  recorded here.
