# `lewo_tests` — integration suite package

**Feature**: `001-language-profile-onboarding`

This package hosts backend integration tests. It depends on `test_support` and the
workspace crates, plus the pinned JSON Schema validator. It contains **no** product
implementation.

The test packages grow as later suites land; this README documents the Phase 3 registry
and verification semantics, not an exhaustive current inventory.

## Authoritative quickstart filter registry

The registry lists **23 Rust/libtest filter prefixes** mirrored from quickstart acceptance
commands. Filenames and module paths do not determine suite membership.

### Prefix semantics

- Cargo/libtest's positional test filter uses **substring matching** against the **full
  qualified test name**.
- Substring matching alone is **not** authoritative suite membership.
- Authoritative membership is determined from the **leaf test-function component** of each
  discovered libtest name.
- For a qualified libtest name such as `module_name::auth_rejects_expired_token`, the leaf
  component is `auth_rejects_expired_token`.
- That leaf component must begin with **exactly one** applicable registered prefix.
- A registered prefix appearing only in the middle of a leaf name does **not** count.
- A registered prefix appearing in a module or other qualified path component is also a
  **collision**, because Cargo's substring filter would still execute that test.
- Rustdoc `--list` entries (`src/lib.rs - example (line N): test`) are ignored for registry
  membership; they must not satisfy prefixes or create collisions.
- Supplemental tests whose leaf names use no registered prefix (for example `runtime_`) remain
  valid workspace tests but are outside the 23 quickstart acceptance registry.
- `deploy/scripts/verify-quickstart-filters.sh` validates leaf-prefix membership and
  qualified-name collisions from one workspace `cargo test --locked --workspace -- --list`
  preflight.

### Test-author naming rule

1. Cargo/libtest substring filtering applies to the full qualified test name.
2. An authoritative test belongs to a quickstart family only when its leaf function name
   begins with exactly one registered prefix.
3. A registered prefix appearing elsewhere in the leaf name or in another qualified module
   component is a collision, because Cargo would still select the test by substring.
4. When naming a test for one family, authors must not embed any other exact registered
   prefix token, including its trailing underscore, anywhere in the qualified test name.
5. Domain terminology may still be used when it does not reproduce a foreign registered
   prefix token. For example:

```text
Allowed:
profile_postgres_catalogue_existing_semantics_new_option_id_rejected
profile_postgres_catalogue_stable_option_id_rebinding_rejected

Forbidden:
profile_postgres_catalogue_identity_id_change_rejected
profile_postgres_catalogue_stable_id_identity_change_rejected
```

6. The authoritative registered-prefix list remains the existing 23-prefix list in this
   README and in `deploy/scripts/verify-quickstart-filters.sh`.
7. Supplemental families such as `runtime_` remain outside this authoritative registry.
8. Do not add a static table of current member counts, zero-member counts, or collision
   counts. Those values change as phases land and must be obtained from the verifier.
9. Do not document a partial-green mode. `--list` remains fail-closed on both zero-member
   authoritative families and collisions.

Every future authoritative test function MUST begin its leaf name with its applicable exact
filter prefix from this list:

| Filter prefix | Purpose |
| --- | --- |
| `contract_` | Contract and dependency-probe regressions |
| `architecture_` | Module/schema architecture invariants |
| `auth_` | JWT trust and authentication |
| `identity_` | Identity mapping and lifecycle |
| `eligibility_` | Access/consent eligibility decisions |
| `rate_limit_` | Rate-limit behavior |
| `profile_domain_` | Language-profile domain rules |
| `profile_postgres_` | Profile PostgreSQL/migration behavior |
| `profile_concurrency_` | Profile concurrency and locking |
| `operation_replay_` | Operation idempotency / replay |
| `operation_resurrection_` | Operation resurrection after compaction |
| `screen_document_` | Screen document issuance |
| `offline_sync_` | Offline synchronization |
| `analytics_delivery_fault_` | Analytics delivery faults |
| `experiment_assignment_` | Experiment assignment stickiness |
| `exposure_timing_` | Exposure timing anchors |
| `onboarding_event_idempotency_` | Onboarding event idempotency |
| `experiment_analysis_` | Experiment outcome analysis |
| `observability_` | Observability / audit signals |
| `fault_injection_` | Fault-injection scenarios |
| `owner_export_` | Owner export contributions |
| `retention_` | Retention windows |
| `deletion_contribution_` | Deletion contributions |

Phase 3 creates this registry and the hardened verification script. **It does not claim
that every filter already has valid members, and `verify-quickstart-filters.sh --list` is
not currently green.**

## CI / acceptance sequence (after all suites exist)

Constitution XI / quickstart require the following sequence for CI and acceptance. Phase 3
creates the mechanism but does **not** claim complete filter coverage.

1. Execute `deploy/scripts/verify-quickstart-filters.sh --list`
2. Fail when any filter has zero valid leaf-prefix members or substring collisions
3. Execute `deploy/scripts/verify-quickstart-filters.sh --run`
4. Fail when any actual suite fails

CI runs steps 1–2 in `quickstart-filter-discovery`. The filtered suites run once, as part of
the workspace tests in `contracts-rust-web`; run step 3 locally when you need per-filter output.

Do not treat Phase 3 as a green full-registry gate. Full registry execution belongs to
later CI/acceptance tasks after every referenced suite exists.

## Retained dependency-probe regressions

### Rust regression boundary

Rust functions in `tests/contract_dependency_probes.rs` use the `contract_` prefix and
invoke the standalone Phase 2 probes:

- SQLx PostgreSQL 19.0 probe
- JWT RS256 probe
- JSON Schema Draft 2020-12 probe

They are discoverable through the Rust `contract_` registry prefix.

### Firebase boundary

The Firebase probe is also an automated regression, but it is a separate web Vitest suite:

```bash
npm ci --prefix web
npm test --prefix web -- --run tests/contract/firebase_token_probe.test.ts
```

It is:

- not a Rust test;
- not discoverable through `cargo test contract_`;
- not part of `verify-quickstart-filters.sh`;
- not yet evidence that the final combined CI/acceptance workflow invokes it.

Complete CI wiring for the Firebase regression remains assigned to the later web/CI
acceptance tasks already present in `tasks.md`.

## Non-Rust regressions

The authoritative 23-prefix registry covers **Rust/libtest suites only**.

Future web contract, component, e2e, offline, and accessibility suites use npm/Vitest/
Playwright entry points rather than Rust prefixes. The Firebase Vitest command above is the
current non-Rust regression entry point.

## Supplemental Rust regressions

Suites such as `runtime_` are implementation-phase supplemental regression families. They
are intentionally **not** part of the 23 quickstart acceptance-prefix registry because
that registry mirrors the approved quickstart commands.

### Phase 6 runtime building blocks

Supplemental coverage for Phase 6 library APIs lives in:

- `backend/crates/lewo_tests/tests/runtime_building_blocks.rs`
- `backend/crates/test_support/src/runtime_settings.rs`

The `runtime_*` suite covers Phase 6 library boundaries:

- settings loading/defaults/fail-closed validation/redaction;
- typed lazy schema-scoped pool construction;
- router shell composition and deterministic 404;
- static asset behavior and filesystem security boundaries;
- worker registry ordering/duplicate/no-start semantics;
- liveness and baseline readiness behavior.

```bash
cd backend
cargo test --locked --workspace runtime_ -- --nocapture
```

`runtime_` is a supplemental Rust regression family, intentionally outside the 23
authoritative quickstart acceptance prefixes, and must not be added to
`verify-quickstart-filters.sh`. A complete workspace test run still includes it:

```bash
cargo test --locked --workspace
```

Do not add `runtime_` to the authoritative quickstart registry.

### Phase 7 PostgreSQL migration and role acceptance

Phase 7 provider of `profile_postgres_*` tests:

- `backend/crates/lewo_tests/tests/profile_migration_smoke.rs`

Phase-local gate:

```bash
cd backend
cargo test --locked -p lewo_tests \
  --test profile_migration_smoke \
  profile_postgres_ \
  -- --nocapture
```

Coverage includes migration ledger mechanics, binary/library behavior, credential
redaction, schema and relational invariants, publication/immutability constraints,
capability-role privilege matrix, and live schema-scoped pool `search_path`.

`profile_postgres_` is an authoritative multi-phase family. Later files such as
`profile_first_save.rs`, `profile_sequential_10000.rs`, `profile_catalogue_support_change.rs`,
and `profile_migration_rollback.rs` extend the same family in later phases when those
tasks land.

### Phase 8 language catalogue bootstrap

Phase 8 provider of `profile_postgres_*` tests:

- `backend/crates/lewo_tests/tests/profile_catalogue_bootstrap.rs`

Phase-local gate:

```bash
cd backend
cargo test --locked -p lewo_tests \
  --test profile_catalogue_bootstrap \
  profile_postgres_ \
  -- --nocapture
```

Coverage includes reviewed embedded source validation and digest, domain rejection,
repository-before-import publication, idempotent reload, version/digest/stable-identity
conflicts, unsupported-option evolution with immutable history, publication rollback,
concurrent publication, publisher least privilege, importer binary, wrapper preflight,
and catalogue-aware readiness.
