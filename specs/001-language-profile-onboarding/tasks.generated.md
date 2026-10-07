# Tasks: Authenticated Language Profile Onboarding

**Input**: Design documents from `/specs/001-language-profile-onboarding/`

**Prerequisites**: `plan.md`, `spec.md`, `research.md`, `data-model.md`, `contracts/`, `adrs/`, `quickstart.md`, `checklists/requirements.md`, and `.specify/memory/constitution.md`

**Tests**: Every test task traces to an invariant, acceptance criterion, failure mode, fixture family, risk, ADR, or quickstart section. Backend integration tests live under `backend/crates/lewo_tests/tests/` and every test function uses the **exact** quickstart libtest filter prefix. Filter discovery with `--list` runs only after every referenced suite exists.

**Organization**: Dependency-ordered phases. User-story labels `[US1]`–`[US5]` mark story increments. Setup, foundation, delivery, and rollout-gate phases have no story label.

**Selected foundations**:

- **Standalone dependency probes**: `backend/dependency-probes/` bins executed before gate records; Firebase candidate SDK added before its probe.
- **Exact quickstart filters**: `contract_`, `architecture_`, `auth_`, `identity_`, `eligibility_`, `rate_limit_`, `profile_domain_`, `profile_postgres_`, `profile_concurrency_`, `operation_replay_`, `operation_resurrection_`, `screen_document_`, `offline_sync_`, `analytics_delivery_fault_`, `experiment_assignment_`, `exposure_timing_`, `onboarding_event_idempotency_`, `experiment_analysis_`, `observability_`, `fault_injection_`, `owner_export_`, `retention_`, `deletion_contribution_`.
- **Guided runnable backend**: `composition/guided_application.rs` plus `bin/guided_server.rs` (exact command `cargo run -p api_runtime --bin guided_server`); online e2e depends on it. Full `composition/application.rs` extends guided composition.
- **Application-layer composition**: `resolve_onboarding_screen.rs` uses only module application ports/services; architecture tests reject cross-module `infrastructure` imports in composition.
- **Feature vs experiment bootstrap**: onboarding ledger after applied `3001`/`3002` continues `3003_add_account_binding_id.sql`, then feature seed `3004_seed_language_profile_onboarding_feature.sql` before guided readiness; experiment seed `3005_seed_language_profile_onboarding_experiment.sql` only in experiment-extension phase.
- **Profile outbox protocol**: claim/deliver/ack through language_profile and onboarding application ports; `api_runtime` workers never query private tables.
- **Catalogue bootstrap**: SQLx catalogue repository before import; `migrate` and `import_catalogue` binaries.
- **Web token boundary**: provider-neutral `auth_token_provider.ts`; no registration/sign-in UI.
- **Vue shell**: `index.html`/`main.ts`/`App.vue`/`OnboardingView.vue`; service-worker registration only after SW modules exist.
- **Retention ownership**: module-owned `cleanup_retention.rs` services; runtime worker only schedules.

**Contract rules**:

- TypeSpec under `specs/001-language-profile-onboarding/contracts/` remains canonical.
- Generated OpenAPI/JSON Schema under `contracts/generated/` are never edited manually.
- Backend and web wire models are derived from or validated against TypeSpec.
- All four protected operations support HTTP 409 `account_access_unavailable`.
- Every required screen section has an independently supportable fallback.
- Baseline learning-language fallback is `learning_language_selector_fallback` / `default`.
- Generated-artifact reproducibility checks detect changed, deleted, untracked, and nondeterministic output.

**Out of scope (no tasks)**: registration UI/workflow; consent/age collection; account-policy administration; production Policy Principal Provisioning Boundary producer; catalogue administration; generalized platforms; Redis/Kafka/Kubernetes/microservices/replicas; AI/media/billing/LearningUnit; Android/iOS UI; parent/teacher/child-account management; generalized export/deletion orchestration beyond module contributions; generalized feature-flag/experimentation administration platform.

## Format: `[ID] [P?] [Story?] Description`

- **[P]**: Parallelizable only when the task does not edit shared registration files at the same time as another task. Prefer parallel implementation files followed by a sequential registration task.
- **[Story]**: `[US1]`…`[US5]` on story-phase tasks only.
- Every task names exact path(s), cites refs, states depends, and has an observable completion condition.
- Every backend test task states the required exact quickstart test-function prefix.

### Trusted validation declaration

Tasks that need a deterministic gate beyond path-selected family checks declare it
on their task line using a closed, non-shell grammar:

```text
(validation: cargo-test:<target>[:<filter>]; tasks-generated-check; tasks-verify)
```

- `cargo-test` selects the `lewo_tests` integration target, optionally narrowed
  to an identifier-prefix filter.
- `tasks-generated-check` runs the generated-task freshness check.
- `tasks-verify` runs task structure and metadata verification.

The declaration is part of the Git-bound task definition, so its commands become
trusted validation gates. Do not put raw shell commands or prose command lists in
this marker; executor-reported commands remain descriptive evidence only.

---
## Phase 1: Repository, Crate Manifests, and Minimal Binary Skeleton

**Purpose**: Create an empty compilable workspace; do not claim runtime behavior works yet.

- [x] T001 Create directories `backend/crates/`, `backend/migrations/{identity_access,language_profile,onboarding}/`, `backend/migrations/_roles/`, `backend/bootstrap/language-catalogue/`, and `deploy/{otel,k6,scripts,cost}/`, and `backend/dependency-probes/src/bin/` (refs: plan Project Structure) (depends: none)
- [x] T002 [P] Create directories `web/src/{app/auth,features/onboarding/{domain,application,infrastructure,interface},shared/{contracts,i18n,accessibility},service-worker}/`, `web/tests/{contract,component,e2e,offline,accessibility}/`, and `web/public/` (refs: plan Project Structure) (depends: none)
- [x] T003 Create workspace root `backend/Cargo.toml` for Rust 1.97.1 edition 2024 with members `shared_kernel`, `identity_access`, `language_profile`, `onboarding`, `api_runtime`, `test_support`, and `lewo_tests`; include minimal compilable stub crates for `test_support` and `lewo_tests` (empty `lib.rs` only) so declared workspace members resolve (refs: plan Technical Context, ADR-0001) (depends: T001)
- [x] T004 Create repository-root `rust-toolchain.toml` pinning Rust `1.97.1`, the `minimal` rustup profile, and required `rustfmt` and `clippy` components; create `backend/rustfmt.toml`; and configure workspace clippy deny-warnings in `backend/Cargo.toml` (refs: research §1 Supported Toolchain and Dependency Baseline, quickstart §2) (depends: T003)
- [x] T005 Create `backend/crates/shared_kernel/Cargo.toml` and `backend/crates/shared_kernel/src/lib.rs` exporting opaque `ProductUserId` and server-time abstractions only (refs: ADR-0001, DM-002) (depends: T003)
- [x] T006 [P] Create `backend/crates/identity_access/Cargo.toml` and `backend/crates/identity_access/src/lib.rs`; `src/lib.rs` must contain inline empty module declarations equivalent to `pub mod domain {}`, `pub mod application {}`, `pub mod infrastructure {}`, and `pub mod interface {}`; Phase 1 must not create separate layer `mod.rs` files (`src/domain/mod.rs`, `src/application/mod.rs`, `src/application/ports/mod.rs`, `src/infrastructure/mod.rs`, `src/interface/mod.rs`); those remain T035 (refs: ADR-0001) (depends: T005)
- [x] T007 [P] Create `backend/crates/language_profile/Cargo.toml` and `backend/crates/language_profile/src/lib.rs`; `src/lib.rs` must contain inline empty module declarations equivalent to `pub mod domain {}`, `pub mod application {}`, `pub mod infrastructure {}`, and `pub mod interface {}`; separate layer `mod.rs` files remain T036 (refs: ADR-0001) (depends: T005)
- [x] T008 [P] Create `backend/crates/onboarding/Cargo.toml` and `backend/crates/onboarding/src/lib.rs`; `src/lib.rs` must contain inline empty module declarations equivalent to `pub mod domain {}`, `pub mod application {}`, `pub mod infrastructure {}`, and `pub mod interface {}`; separate layer `mod.rs` files remain T037 (refs: ADR-0001) (depends: T005)
- [x] T009 Create `backend/crates/api_runtime/Cargo.toml` and `backend/crates/api_runtime/src/lib.rs`; `src/lib.rs` must contain inline empty module declarations equivalent to `pub mod composition {}`, `pub mod config {}`, `pub mod http {}`, `pub mod workers {}`, and `pub mod observability {}`; Phase 1 must not create separate `src/composition/mod.rs`, `src/config/mod.rs`, `src/http/mod.rs`, `src/workers/mod.rs`, or `src/observability/mod.rs`; those remain T038 (refs: ADR-0001, ADR-0006) (depends: T006, T007, T008)
- [x] T010 Create minimal compilable entrypoint `backend/crates/api_runtime/src/main.rs` that only starts a process and exits or parks without loading config, constructing routes, starting workers, serving Vue assets, emitting telemetry, or performing graceful drain (refs: plan Project Structure) (depends: T009)
- [x] T011 [P] Create `web/package.json`, `web/tsconfig.json`, and `web/vite.config.ts` pinning Node 24.18.0 LTS, Vue 3.5.40, TypeScript 6.0.3, Vite 8.1.5, Vitest, Playwright, and axe-core, with standard quickstart scripts `typecheck`: `vue-tsc --noEmit` and `test:unit`: `vitest run` (refs: plan Technical Context, quickstart §2) (depends: T002)
- [x] T012 Write `specs/001-language-profile-onboarding/IMPLEMENTATION.md` stating implementation entry is `tasks.md` and `contracts/` remains canonical (refs: plan Design Artifact Map) (depends: T001, T002)
- [x] T013 Verify from `backend/` that `cargo check --workspace` succeeds for the empty skeletons created in this phase, including the inline module skeletons from T006–T009 (refs: plan Technical Context, Phase 1 checkpoint) (depends: T004, T010)

**Checkpoint**: All declared Rust workspace members compile; business-module and `api_runtime` namespaces are represented by inline empty module declarations in `src/lib.rs`; separate layer/module `mod.rs` files remain T035–T038; `test_support` and `lewo_tests` remain minimal compilable stubs until T025/T026; `api_runtime/src/main.rs` remains a minimal unwired process entrypoint; no claim is made that configuration, routes, pools, workers, assets, telemetry, or graceful shutdown work; the Phase 1 web result is limited to package/toolchain manifests and declared scripts; web dependency installation, lockfile evidence, minimum Vite scaffold, Firebase SDK import, typecheck, tests, and build validation remain T021–T023.

---

## Phase 2: Pre-Implementation Dependency Gates with Standalone Probes

**Purpose**: Close SQLx, JWT, JSON Schema, and Firebase web SDK gates using an independently executable probe workspace and an ordered Firebase SDK probe.

- [x] T014 Create standalone probe workspace `backend/dependency-probes/Cargo.toml` with bins `backend/dependency-probes/src/bin/sqlx_pg18_prepare.rs` (runtime-only; must not use `query!` or `query_as!`; prepares a fresh PostgreSQL 18.4 database), `backend/dependency-probes/src/bin/sqlx_pg18.rs` (compiles and runs macro-backed checks after prepare), `backend/dependency-probes/src/bin/jwt_rs256.rs`, and `backend/dependency-probes/src/bin/json_schema_draft2020.rs`; pin candidate dependency versions; expose exact commands `cargo run --locked --manifest-path backend/dependency-probes/Cargo.toml --bin sqlx_pg18_prepare`, `--bin sqlx_pg18`, `--bin jwt_rs256`, and `--bin json_schema_draft2020`; remain test/probe-only and never a production dependency (refs: research §14 dependency gates) (depends: T001, T013)
- [x] T015 Execute the two-step SQLx gate against PostgreSQL 18.4 for nullable, enum, array, transaction, locking, and migration queries after runtime prepare, then macro-backed compile/runtime checks: `cargo run --locked --manifest-path backend/dependency-probes/Cargo.toml --bin sqlx_pg18_prepare` then `cargo run --locked --manifest-path backend/dependency-probes/Cargo.toml --bin sqlx_pg18` (refs: research §14 SQLx gate) (depends: T014)
- [x] T016 Record SQLx gate decision in `artifacts/rollout/sqlx-pg18-gate.md` after the T015 probe execution (refs: research §14 SQLx gate) (depends: T015)
- [x] T017 [P] Execute `cargo run --locked --manifest-path backend/dependency-probes/Cargo.toml --bin jwt_rs256` for RS256/PEM/malformed-input validation (refs: research §14 jsonwebtoken gate, ADR-0004) (depends: T014)
- [x] T018 Record JWT dependency acceptance or approved replacement in `artifacts/rollout/jsonwebtoken-gate.md` after the T017 probe execution (refs: research §14 jsonwebtoken gate) (depends: T017)
- [x] T019 [P] Execute `cargo run --locked --manifest-path backend/dependency-probes/Cargo.toml --bin json_schema_draft2020` for Draft 2020-12 and relative `$id` validation against the committed generated JSON Schema baseline supplied as a planning prerequisite; fail if that baseline is absent, but do not regenerate or edit generated artifacts—deterministic regeneration and drift detection remain T031 (refs: research §14 schema validator, contracts/README.md) (depends: T014)
- [x] T020 Record JSON Schema validator pin and `$id` policy in `artifacts/rollout/schema-validator-gate.md` after the T019 probe execution (refs: research §14 schema validator) (depends: T019)
- [x] T021 Add the exact candidate Firebase web JS SDK version to `web/package.json` (and install so the probe can import it); align direct web devDependency pins with the approved `research.md` §1 baseline; add the minimum Vite build scaffold (`web/index.html`, `web/src/main.ts`, and `web/tsconfig.json` / `web/vite.config.ts` adjustments) required to prove the accepted Firebase SDK and web toolchain typecheck and build together—not the Vue application shell, onboarding UI, registration/sign-in UI, or production auth integration (refs: FR-AUTH-011, scope controls) (depends: T011)
- [x] T022 Create and execute Firebase token-provider boundary probe `web/tests/contract/firebase_token_probe.test.ts` against the candidate SDK from T021, validating the official SDK Auth initialization/current-user surface, `getIdToken()`, forced `getIdToken(true)` refresh, absent-session handling, bounded provider-error mapping, the future provider-neutral token-provider boundary, and that the boundary introduces no explicit persistence; use deterministic fake `User` objects where network authentication is not required; this probe is not evidence for real Firebase credential exchange, staging-project token issuance, production JWT verification, or Firebase persistence defaults (those belong to later auth and rollout tasks) (refs: FR-AUTH-011) (depends: T021)
- [x] T023 Record Firebase web SDK acceptance or replacement in `artifacts/rollout/firebase-web-sdk-gate.md` after the T022 probe execution—including the minimum Phase 2 Vite build scaffold traceability and web devDependency alignment with `research.md` §1—then commit the accepted exact version and lockfile (refs: FR-AUTH-011) (depends: T022)
- [x] T024 Encode accepted SQLx, JWT, and JSON Schema dependency versions from the Phase 2 gate decisions into the real backend workspace manifests (`backend/Cargo.toml` / crate manifests) (refs: research §14, plan Technical Context) (depends: T003, T016, T018, T020)

**Checkpoint**: Gate Markdown records results after probe execution; accepted versions are encoded into the real workspace (T024 carries the accepted `jsonwebtoken` version; T018 accepts the documented `RUSTSEC-2023-0071` exception as temporary and narrowly scoped—ongoing production advisory enforcement belongs to the already-planned dependency advisory/security task; raw `cargo audit` remains expected to report the advisory until a safe compatible resolution exists); retained regressions follow later.

---

## Phase 3: Runnable Test Package and Quickstart Filter Registry

**Purpose**: Create runnable test packages and register authoritative quickstart filters; do not claim all filters already discover tests.

- [x] T025 Expand the existing Phase 1 skeleton: `backend/crates/test_support/Cargo.toml` and `backend/crates/test_support/src/lib.rs` with PostgreSQL container helpers, fixture loaders, controllable clocks, test JWT/HMAC keys, HTTP clients, and synthetic owners (test-only) (refs: data-model Fixture Map, quickstart Prerequisites) (depends: T003, T024, T016)
- [x] T026 Expand the existing Phase 1 skeleton: runnable test package `backend/crates/lewo_tests/Cargo.toml` depending on workspace crates, `test_support`, and the pinned JSON Schema validator accepted in T020 (refs: quickstart §1–§5) (depends: T009, T025, T020, T024)
- [x] T027 Document the authoritative quickstart filter registry in `backend/crates/lewo_tests/README.md` listing exact filters `contract_`, `architecture_`, `auth_`, `identity_`, `eligibility_`, `rate_limit_`, `profile_domain_`, `profile_postgres_`, `profile_concurrency_`, `operation_replay_`, `operation_resurrection_`, `screen_document_`, `offline_sync_`, `analytics_delivery_fault_`, `experiment_assignment_`, `exposure_timing_`, `onboarding_event_idempotency_`, `experiment_analysis_`, `observability_`, `fault_injection_`, `owner_export_`, `retention_`, and `deletion_contribution_`; document that Cargo/libtest filters use substring matching but authoritative membership requires the leaf test-function name to begin with exactly one registered prefix (refs: quickstart cargo test prefixes) (depends: T026)
- [x] T028 Implement `deploy/scripts/verify-quickstart-filters.sh` containing the authoritative filter list; use one `cargo test --locked --workspace -- --list` preflight; derive authoritative membership from the leaf test-function prefix, but detect foreign registered-prefix substring collisions across the complete qualified test name, including module components; fail when a prefix has zero valid members or any qualified-name collision; and support actual native filtered-suite execution only after collision-free discovery; do not execute full-registry green as a gate until every referenced suite exists (refs: quickstart §1–§5, Constitution XI) (depends: T027)
- [x] T029 Document in `backend/crates/lewo_tests/README.md` that CI/acceptance must run `deploy/scripts/verify-quickstart-filters.sh` for every quickstart filter, fail on zero discoveries, then execute the real filtered suites—only after all suites exist (refs: Constitution XI) (depends: T028)
- [x] T030 Port or invoke the retained SQLx/JWT/JSON Schema probe checks from `backend/crates/lewo_tests/tests/contract_dependency_probes.rs` with `contract_*` functions discoverable through the Rust `contract_` registry prefix, and retain the Firebase web probe as a separate automated Vitest regression (`npm test --prefix web -- --run tests/contract/firebase_token_probe.test.ts`) outside `verify-quickstart-filters.sh` until later web/CI acceptance wiring (refs: research §14) (depends: T026, T016, T018, T020, T023)

**Checkpoint**: Filter registry and hardened `deploy/scripts/verify-quickstart-filters.sh` exist; Rust filter membership is prefix-validated rather than inferred from substring matching alone; Phase 2 Rust probes are retained under `contract_`; the Firebase regression remains a separate Vitest entry point; supplemental suites such as `runtime_` remain outside the quickstart registry; full registry execution remains deferred until every authoritative suite exists and `--list` is not currently green.

---

## Phase 4: TypeSpec Consumer and Generated-Contract Validation

**Purpose**: Executable regeneration and fixture validation; never edit generated artifacts.

**Prerequisites**: Committed TypeSpec source, contract package lockfile, and
generated baseline under
`specs/001-language-profile-onboarding/contracts/` are planning artifacts and
are not created by Phase 1 tasks. Generated artifacts remain derived from
TypeSpec and must not be edited manually.

- [x] T031 Add `scripts/contracts/verify-generated.sh` that removes `specs/001-language-profile-onboarding/contracts/generated/`, runs compiler-only `npm run check` before both generations, regenerates from the lockfile, fails on unstaged and staged `git diff --exit-code`, fails on unexpected untracked generated files, and compares a second temp project-copy by complete generated-tree relative paths and byte hash (refs: contracts/README.md, quickstart §1, ADR-0003) (depends: T001)
- [x] T032 Complete Phase 4 structural fixture baseline under `specs/001-language-profile-onboarding/contracts/fixtures/v1/` with manifest entries for every JSON fixture: `account_access_unavailable` and all four protected operation contexts; negative context-disclosure cases; all seven onboarding event variants; all three ingestion outcomes; accepted and unchanged mutation outcomes; all 27 `ApiError` variants; capability matrices and independently supportable fallbacks including `learning_language_selector_fallback`/`default`; provider-neutral platform values `web`, `android`, and `ios`; schema-negative fixtures; and schema-valid application-negative fixtures that Phase 4 only classifies without business-logic rejection (refs: contracts/fixtures/v1/README.md, FR-SCR-007..009, FM-AUTH-008) (depends: T031)
- [x] T033 Implement `backend/crates/lewo_tests/tests/contract_typespec_schema_validation.rs` with `contract_*` test functions validating manifest integrity, valid and schema-negative fixtures, schema-valid application-negative fixtures, and the accepted local schema-store publication policy against generated JSON Schema using the pinned validator; does not implement future product/application rejection rules (refs: ADR-0003, quickstart §1) (depends: T026, T020, T032)
- [x] T034 [P] Implement `web/src/shared/contracts/` modules using the validation branch of derive-or-validate: load generated JSON Schema at the web contract boundary, validate untrusted wire payloads with AJV 2020, return bounded parser results, keep generated artifacts unedited, commit OpenAPI as SDK/documentation/future-client input without TypeScript model code generation; Phase 4 web contract tests: `web/tests/contract/fixture_validation.test.ts`, `web/tests/contract/schema_registration.test.ts`, `web/tests/contract/extension_classification.test.ts` (`web/tests/contract/firebase_token_probe.test.ts` remains the retained Phase 2 regression executed by the shared `test:contract` command) (refs: ADR-0003, FR-SCR-011) (depends: T011, T023, T031, T032)

**Checkpoint**: From the repository root, `bash scripts/contracts/verify-generated.sh` passes; from `backend/`, `cargo test --locked --workspace contract_` passes; `npm run test:contract --prefix web` passes. Generated outputs are reproducible; Rust fixture validation passes; web fixture, schema-registration, and extension validation passes; generated artifacts were not edited manually. CI wiring remains deferred.

---

## Phase 5: Module Layers and Architecture Enforcement

**Purpose**: Module namespaces and architecture tests including application-layer SQL prohibition.

- [x] T035 [P] Create and expose `backend/crates/identity_access/src/{domain,application,application/ports,infrastructure,interface}/mod.rs` with no framework types in domain; `application/ports/` is reserved as the dependency-direction boundary and concrete port traits are intentionally deferred until the feature task with a real consumer, domain vocabulary, and required method contract (refs: ADR-0001) (depends: T006)
- [x] T036 [P] Create and expose `backend/crates/language_profile/src/{domain,application,application/ports,infrastructure,interface}/mod.rs` with no framework types in domain; `application/ports/` is reserved as the dependency-direction boundary and concrete port traits are intentionally deferred until the feature task with a real consumer, domain vocabulary, and required method contract (refs: ADR-0001) (depends: T007)
- [x] T037 [P] Create and expose `backend/crates/onboarding/src/{domain,application,application/ports,infrastructure,interface}/mod.rs` with no framework types in domain; `application/ports/` is reserved as the dependency-direction boundary and concrete port traits are intentionally deferred until the feature task with a real consumer, domain vocabulary, and required method contract (refs: ADR-0001) (depends: T008)
- [x] T038 Create `backend/crates/api_runtime/src/{composition,config,http,workers,observability}/mod.rs` (refs: ADR-0001, ADR-0006) (depends: T009)
- [x] T039 Implement `backend/crates/lewo_tests/tests/architecture_module_boundaries.rs` with `architecture_*` tests using the shared test-only source-policy engine `backend/crates/test_support/src/architecture.rs` (production crates must not depend on `test_support`; integration suites apply the policy to the real repository; synthetic tests validate scanner edge cases; the helper is not a production architecture framework) proving required module-layer namespaces exist, all five `api_runtime` namespaces exist, domain source is free from Axum, SQLx/PostgreSQL drivers, Firebase SDK types, OpenTelemetry SDK types, and Serde wire-model derives/imports, domain modules do not import another module's infrastructure/interface adapters, and comments/strings do not create false positives (refs: Constitution V, ADR-0001) (depends: T026, T035, T036, T037)
- [x] T040 Implement `backend/crates/lewo_tests/tests/architecture_schema_sql_boundaries.rs` with `architecture_*` tests using the shared test-only source-policy engine `backend/crates/test_support/src/architecture.rs` (production crates must not depend on `test_support`; integration suites apply the policy to the real repository; synthetic tests validate scanner edge cases; the helper is not a production architecture framework) verifying source-level architecture: (1) every discovered `*/application/**` source is free from SQLx/PostgreSQL driver imports, SQLx query/migration macros, embedded SQL, and included SQL files; (2) a business-module source cannot reference another business module's private schema-qualified tables; (3) `api_runtime/src/composition/**` cannot import another module's private `infrastructure` namespace; schema-scoped runtime pools are implemented and tested by T042 and its Phase 6 tests; PostgreSQL capability roles and cross-schema privilege denial are implemented and tested by T050/T053 and the Phase 7 PostgreSQL suite (refs: ADR-0001, ADR-0002) (depends: T026, T035, T036, T037)

**Checkpoint**: From `backend/`, `cargo test --locked --workspace architecture_ -- --nocapture` passes. The suite proves module and runtime namespaces exist, domain framework/wire independence, no SQL/SQLx in application layers, source-level module schema ownership, and no private module-infrastructure imports from runtime composition. It does not itself prove effective SQLx connection `search_path`, PostgreSQL GRANT/ROLE isolation, or runtime database authentication; those are Phase 6/7 evidence.

---

## Phase 6: Runtime Building Blocks (Config, Pools, Router Shell)

**Purpose**: Implement runtime components as library modules; do not claim the binary is fully wired yet.

- [x] T041 Implement structured configuration loading in `backend/crates/api_runtime/src/config/settings.rs` for request/response and collection limits, retention and retry horizons, rate-limit configuration, Firebase project/issuer/certificate trust configuration, exact trusted reverse-proxy peer configuration, purpose-separated key-material paths, catalogue activation/readiness requirements (`LEWO_CATALOGUE_ACTIVATION_REQUIRED` only; no runtime publication source path—the embedded reviewed catalogue remains Phase 8 import scope), three module-specific database role URLs and pool tuning, static-asset root configuration, and fail-closed loading with secret-redacted diagnostics; T041 configures only the trusted immediate proxy peer and does not parse or trust `Forwarded` or `X-Forwarded-For` request headers—trusted-proxy `Forwarded` parsing remains T139 (refs: ADR-0006, FR-SEC-002, CL-001/CL-002) (depends: T038, T016)
- [x] T042 Implement schema-scoped SQLx pools in `backend/crates/api_runtime/src/config/database.rs` using the SQLx version decided in T015: distinct typed pools for `identity_access`, `language_profile`, and `onboarding`; fixed compile-time owning-schema metadata; construction from the corresponding role-specific settings; an `after_connect` hook using reviewed constant SQL `SET search_path TO <owning_schema>, pg_catalog`; lazy pool construction usable by library-level tests; and redacted diagnostics that do not expose connection credentials; Phase 6 verifies typed/lazy construction, fixed schema metadata, and reviewed `after_connect` configuration but does not by itself prove the effective `search_path` of a live PostgreSQL session, GRANT/ROLE isolation, or cross-schema denial—live PostgreSQL migration/role evidence belongs to the Phase 7 `profile_postgres_*` suite through T053 and the reviewed role migrations (refs: ADR-0002, plan Storage) (depends: T041, T016)
- [x] T043 Implement Axum router shell in `backend/crates/api_runtime/src/http/router.rs` capable of composing middleware and route modules once registered, with deterministic unmatched-route behavior and without registering business routes, auth, CORS, rate limiting, or body limits (refs: plan External Contracts) (depends: T038)
- [x] T044 Implement static Vue asset service module in `backend/crates/api_runtime/src/http/static_assets.rs` as a library service unwired from `main.rs` (refs: ADR-0006, plan Delivery) (depends: T043)
- [x] T045 [P] Implement worker registry module skeleton in `backend/crates/api_runtime/src/workers/mod.rs` that records ordered worker descriptors, rejects duplicate registrations, starts no background task, and does not implement worker lifecycle or queues, without starting workers from `main.rs` yet (refs: ADR-0006) (depends: T038)
- [x] T046 [P] Implement liveness/readiness module skeleton in `backend/crates/api_runtime/src/http/health.rs` providing a minimal `/live` route, an injectable readiness state/handle, a fail-closed default readiness reason indicating dependencies are not configured, and bounded health responses that do not falsely claim PostgreSQL, Firebase, migration, or catalogue state; active-catalogue readiness extension remains T064 and full readiness for validated config, PostgreSQL, migrations, Firebase signing keys, catalogue, and purpose-separated key material remains T275 (refs: ADR-0006) (depends: T043)

**Checkpoint**: From `backend/`, `cargo check --locked --workspace` and `cargo test --locked --workspace runtime_ -- --nocapture` pass. Configuration, pools, router shell, static assets, worker registry, and health modules compile as library APIs; the supplemental `runtime_*` suite passes; `main.rs` remains unwired and does not load runtime settings, connect pools, serve HTTP, serve Vue assets, start workers, or initialize full readiness. Full binary composition remains deferred to guided/full composition tasks; live PostgreSQL role/privilege evidence remains Phase 7.

---

## Phase 7: PostgreSQL Migrations, Roles, and Migration Runner Binary

**Purpose**: Reviewed schemas plus an executable migration runner for Compose one-shot use.

- [x] T047 Author `backend/migrations/identity_access/` migrations for `policy_principals`, `account_policy_states`, `product_users`, `external_identity_mappings`, `deleted_identity_tombstones`, and `identity_audit_records` (refs: data-model identity_access, ADR-0002) (depends: T016, T035)
- [x] T048 [P] Author `backend/migrations/language_profile/` migrations for catalogue versions/options, profile head, language sets/targets, operations/tombstones, audits, and outbox (refs: data-model language_profile, ADR-0002) (depends: T016, T036)
- [x] T049 [P] Author `backend/migrations/onboarding/` migrations for sessions, document attempts, feature/experiment config, assignments, events, product facts, exposures, completions, analysis snapshots, and audits (refs: data-model onboarding, ADR-0002) (depends: T016, T037)
- [x] T050 Author `backend/migrations/_roles/4001_schema_roles.sql` as the globally unique Phase 7 version-band entry (`4001`) after `1xxx` identity_access, `2xxx` language_profile, and `3xxx` onboarding migrations, creating the three NOLOGIN capability roles `lewo_identity_access`, `lewo_language_profile`, and `lewo_onboarding`; granting each capability only the required privileges on its owning schema and explicitly reviewed tables/columns; revoking cross-schema access; preventing runtime capability roles from writing `public._sqlx_migrations`; revoking database temporary-object capability where required; and leaving deployment/test LOGIN role creation and membership assignment to deployment/test setup (does not create production LOGIN credentials) (refs: ADR-0002, quickstart §2) (depends: T047, T048, T049)
- [x] T051 Implement migration runner library in `backend/crates/api_runtime/src/composition/migrate.rs` that compile-time embeds the four reviewed migration directories, combines them into one globally ordered SQLx migration ledger, rejects duplicate migration versions, uses migration locking, preserves SQLx checksum enforcement, and returns credential-redacted errors (does not discover migrations from the runtime filesystem) (refs: ADR-0002, ADR-0006) (depends: T042, T050)
- [x] T052 Create executable migration binary `backend/crates/api_runtime/src/bin/migrate.rs` and register `[[bin]] name="migrate"` in `backend/crates/api_runtime/Cargo.toml`; the binary accepts the dedicated migration-owner connection URL through `LEWO_DATABASE_MIGRATION_URL`, invokes only the reviewed migration library, does not load ordinary runtime settings, does not start HTTP, workers, static assets, or full application composition, and reports deterministic first-run versus no-op rerun outcomes without exposing credentials (Compose one-shot wiring remains T285) (refs: ADR-0006, quickstart §2) (depends: T051)
- [x] T053 Implement `backend/crates/lewo_tests/tests/profile_migration_smoke.rs` as the Phase 7 PostgreSQL migration and role acceptance suite using `profile_postgres_*` test functions on PostgreSQL 18.4 through the migrate binary/library; covering fresh migration application, idempotent rerun, globally ordered migration versions, SQLx checksum mismatch rejection, duplicate-version rejection, transaction rollback through the test-only migration harness, migrate binary first-run/no-op behavior, credential-redacted binary/library/debug failures, expected schema/table inventory, reviewed relational and publication invariants, capability-role table/column privilege restrictions, cross-schema DML denial, temporary-object denial where required, and effective schema-scoped pool `search_path` on a live PostgreSQL connection (does not cover catalogue import, profile mutations, concurrency, rollback rehearsal, or seed migrations — those remain later tasks) (refs: Migration Requirements, quickstart §2) (depends: T026, T052)

**Checkpoint**: From `backend/`, the Phase 7 gate passes when:

```bash
cargo test --locked -p lewo_tests \
  --test profile_migration_smoke \
  profile_postgres_ \
  -- --nocapture
```

This exact test target proves reviewed migrations apply on PostgreSQL 18.4, rerun is idempotent, the migrate library/binary use the globally ordered ledger, schema and constraint invariants hold, capability roles enforce least privilege and deny cross-schema DML, the Phase 6 schema-scoped pool establishes the expected live `search_path`, and credential material is not exposed by migration errors. It does not prove catalogue import/bootstrap, feature or experiment seed data, Compose one-shot execution, production LOGIN-role provisioning, backup/restore, or migration rollback rehearsal — those remain later tasks.

---

## Phase 8: Language Catalogue Bootstrap (Repository Before Import)

**Purpose**: Dependency-correct catalogue bootstrap with executable import binary.

- [x] T054 Define catalogue bootstrap schema in `backend/bootstrap/language-catalogue/schema.json` and digest rules in `backend/bootstrap/language-catalogue/README.md` (refs: spec Assumptions versioned catalogue) (depends: T001)
- [x] T055 Author approved catalogue source `backend/bootstrap/language-catalogue/v1.json` with stable option IDs, role support, BCP 47 tags, script/region/direction, and NFC text (refs: FR-LS-009..012, FR-A11Y-006..008) (depends: T054)
- [x] T056 Implement catalogue domain validation in `backend/crates/language_profile/src/domain/catalogue.rs` (refs: FR-LS-009..012, FR-A11Y-007) (depends: T036, T055)
- [x] T057 Define catalogue repository port in `backend/crates/language_profile/src/application/ports/catalogue_repository.rs` (refs: data-model language_catalogue_versions, ADR-0001) (depends: T036)
- [x] T058 Implement SQLx catalogue repository in `backend/crates/language_profile/src/infrastructure/repositories/catalogue_repository.rs` and the globally ordered reviewed migration `backend/migrations/_roles/4002_catalogue_publisher_role.sql` creating the NOLOGIN `lewo_catalogue_publisher` capability with only the catalogue read/insert and reviewed publication-state update privileges required by the SQLx adapter, denying cross-schema access, migration-ledger writes, ownership, CREATE, and TEMPORARY, while leaving LOGIN-role creation, CONNECT grants, and credentials to deployment/test setup (refs: ADR-0002) (depends: T048, T042, T057, T056)
- [x] T059 Register catalogue repository in `backend/crates/language_profile/src/infrastructure/repositories/mod.rs` (refs: ADR-0001) (depends: T058)
- [x] T060 Implement catalogue import application service in `backend/crates/language_profile/src/application/import_catalogue.rs` publishing exactly one active catalogue version through the catalogue repository port (refs: data-model language_catalogue_versions) (depends: T058, T056)
- [x] T061 Create executable catalogue import binary `backend/crates/api_runtime/src/bin/import_catalogue.rs` and register `[[bin]] name="import_catalogue"` in `backend/crates/api_runtime/Cargo.toml`; the binary loads only `LEWO_DATABASE_CATALOGUE_PUBLISH_URL`, uses the compile-time embedded reviewed source through the module-owned catalogue interface, performs no runtime source-path lookup, starts no migrations, HTTP server, workers, Firebase, static assets, or generic application composition, and emits credential-safe bounded results (refs: ADR-0006, quickstart §2) (depends: T060, T052)
- [x] T062 Wire Compose-facing wrapper `deploy/scripts/import-catalogue.sh` that accepts absolute executable override paths only, verifies both migrate and import binaries are regular executable files before execution, executes migrate first, stops if migrate fails, replaces itself with the importer only after successful migration, and quotes paths without evaluating shell content (refs: ADR-0006) (depends: T061)
- [x] T063 Implement `backend/crates/lewo_tests/tests/profile_catalogue_bootstrap.rs` as the Phase 8 catalogue bootstrap acceptance provider for the authoritative `profile_postgres_*` family, covering at a bounded level reviewed schema/source and digest, domain rejection cases, initial publication, exact reload, version/digest/stable-identity conflicts, unsupported-option evolution with immutable history, publication rollback, concurrent publication, publisher least privilege and live search path, importer binary, wrapper sequencing and executable preflight, and catalogue readiness and digest-drift failure (refs: AC-US2-004 catalogue-layer evidence, FR-LS-012) (depends: T026, T058, T061, T053). Phase 8 provides catalogue-layer evidence for AC-US2-004: unsupported catalogue evolution must not rewrite published catalogue history. Full evidence through the profile mutation/read path is provided by T117 in Phase 12.
- [x] T064 Extend readiness checks in `backend/crates/api_runtime/src/http/health.rs` with a catalogue-aware health-router constructor that preserves an existing not-ready reason, validates the complete active snapshot through the module-owned public facade, maps missing, unavailable, incomplete, or corrupt catalogue state to one bounded `language_catalogue_unavailable` reason, and remains unwired from `main.rs`; T141 wires catalogue-aware guided readiness and T275 completes full readiness (refs: spec Assumptions catalogue required, ADR-0006) (depends: T058, T046)

**Checkpoint**:

Requires a running Docker-compatible container runtime.
PostgreSQL 18.4 is started through Testcontainers.

```bash
cd backend
cargo test --locked -p lewo_tests \
  --test profile_catalogue_bootstrap \
  profile_postgres_ \
  -- --nocapture
```

Phase 8 provides catalogue-layer evidence for AC-US2-004:
unsupported catalogue evolution must not rewrite published catalogue history.

Full evidence through the profile mutation/read path is provided by T117
in Phase 12.

The phase-local suite proves reviewed embedded source validation and deterministic digest,
repository-before-import publication, exactly one valid active catalogue, idempotent exact
reload, conflict and rollback behavior, least-privileged publisher capability,
migrate-before-import wrapper behavior, importer binary operation, and catalogue-aware
readiness behavior.

It does not prove guided server wiring, full application readiness, Compose one-shot
execution, Phase 12 current-support annotations and mutation behavior, or production
rollout approval. Those remain later tasks.

---

## Phase 9: Firebase Verification and Auth Middleware

**Purpose**: Authenticate Firebase ID tokens and attach bearer middleware.

- [x] T065 Define `ExternalTokenVerifier` in `backend/crates/identity_access/src/application/ports/external_token_verifier.rs` (refs: FR-AUTH-001..003, FR-AUTH-011, ADR-0004) (depends: T035, T018)
- [x] T066 Implement Firebase RS256 verifier `backend/crates/identity_access/src/infrastructure/firebase/jwt_verifier.rs` using the JWT dependency accepted in T017 (refs: FR-AUTH-002, ADR-0004, RISK-001) (depends: T065, T018)
- [x] T067 Implement certificate cache `backend/crates/identity_access/src/infrastructure/firebase/certificate_cache.rs` with single-flight, jitter, freshness bounds, and `authentication_unavailable` fail-closed behavior (refs: FR-AUTH-003, ADR-0004) (depends: T066)
- [x] T068 Register Firebase infrastructure modules in `backend/crates/identity_access/src/infrastructure/mod.rs` (refs: ADR-0001) (depends: T067)
- [x] T069 Implement bearer middleware `backend/crates/api_runtime/src/http/auth_middleware.rs` enforcing one bearer credential and the 16 KiB JWT size limit (refs: FR-AUTH-001, FR-SEC-002) (depends: T066, T043)
- [x] T070 Implement `backend/crates/lewo_tests/tests/auth_jwt_trust_matrix.rs` with `auth_*` test functions for fixture family `auth/jwt-trust-matrix` (refs: FM-AUTH-001..003, RISK-001, quickstart §3) (depends: T026, T067, T025)

**Checkpoint**: JWT trust-matrix suite with `auth_*` functions passes.

---

## Phase 10: Identity Persistence Adapters, Digest Crypto, and Policy-Principal Port

**Purpose**: Application repository ports and SQLx persistence adapters for policy principals, ProductUser mapping, deleted-identity tombstones, and append-only identity audit records; deleted-identity digest crypto and tombstone protection; the `ProvisionPolicyPrincipal` application port/service; and narrow Phase 10 acceptance test seams. Identity audit application policy and use-case wiring remain Phase 11 (T085–T089); Phase 10 does not implement full audit behavior in application flows.

- [x] T071 Implement deleted-identity digest in `backend/crates/identity_access/src/infrastructure/crypto/deleted_identity_digest.rs` with versioned length-prefixed issuer/subject encoding, HMAC-SHA-256, stored key ID, verification against active and retained keys for the complete 180-day non-rebinding horizon, and no raw subject leakage (refs: FR-AUTH-009, ADR-0002, CL-001) (depends: T035, T041)
- [x] T072 [P] Define narrow `PolicyRepository` port in `backend/crates/identity_access/src/application/ports/policy_repository.rs` and implement SQLx adapter in `backend/crates/identity_access/src/infrastructure/repositories/policy_repository.rs` for `policy_principals` and `account_policy_states` with atomic create/update, exact replay, explicit policy-version/decision-time conflict semantics, lifecycle transition validation, and credential-safe repository errors (refs: data-model policy_principals/account_policy_states, ADR-0002) (depends: T047, T042, T035)
- [x] T073 [P] Define `MappingRepository` port in `backend/crates/identity_access/src/application/ports/mapping_repository.rs` and implement SQLx ProductUser/external-identity mapping adapter in `backend/crates/identity_access/src/infrastructure/repositories/mapping_repository.rs` with atomic candidate creation, concurrency-loser rollback, convergence to one authoritative winner, and no orphan ProductUser rows (refs: FR-AUTH-005, FR-AUTH-006, DM-001/002, ADR-0002) (depends: T047, T042)
- [x] T074 [P] Define `TombstoneRepository` port in `backend/crates/identity_access/src/application/ports/tombstone_repository.rs` and implement SQLx tombstone adapter in `backend/crates/identity_access/src/infrastructure/repositories/tombstone_repository.rs` using the deleted-identity digest with active and retained digest candidates, readiness validation as an initialization gate, request-time unknown-key fail-closed guard, consistent read-only snapshot for guard and identity lookup, complete 180-day boundary semantics, idempotent retry, atomic expired-row re-arm changing only `blocked_until`, and least-privilege role support via migration `4003_identity_tombstone_rearm_privilege.sql` (Phase 7 role smoke evidence in `profile_migration_smoke.rs`) (refs: FR-AUTH-009, ADR-0002, CL-001) (depends: T047, T042, T071)
- [x] T075 [P] Define identity audit port in `backend/crates/identity_access/src/application/ports/identity_audit.rs`; does not include audit application policy, provisioning audit calls, mapping-conflict audit orchestration, or production flow wiring (deferred to Phase 11, primarily T085–T089) (refs: FR-SEC-004, ADR-0001) (depends: T035)
- [x] T076 [P] Implement append-only SQLx identity audit repository in `backend/crates/identity_access/src/infrastructure/repositories/identity_audit_repository.rs`; does not include audit application policy, provisioning audit calls, mapping-conflict audit orchestration, or production flow wiring (deferred to Phase 11, primarily T085–T089) (refs: FR-SEC-004, data-model identity_audit_records) (depends: T047, T042, T075)
- [x] T077 Register identity repositories and crypto modules in `backend/crates/identity_access/src/infrastructure/crypto/mod.rs`, `backend/crates/identity_access/src/infrastructure/repositories/mod.rs`, and `backend/crates/identity_access/src/infrastructure/mod.rs`; add narrow feature-gated `phase10-test-support` seam in `backend/crates/identity_access/src/phase10_test_support.rs` and `backend/crates/identity_access/Cargo.toml` preserving a private production infrastructure boundary without exposing concrete SQLx adapters as a general production API (refs: ADR-0001) (depends: T072, T073, T074, T076, T071)
- [x] T078 Define `ProvisionPolicyPrincipal` port in `backend/crates/identity_access/src/application/ports/provision_policy_principal.rs` and implement `PolicyPrincipalProvisioner` application service in `backend/crates/identity_access/src/application/provision_policy_principal.rs` writing only through `PolicyRepository`, validating missing/stale/ambiguous/conflicting evidence, with no automatic provisioning from Firebase identity and the external production producer remaining out of scope (refs: plan External Dependencies, ADR-0001) (depends: T072, T077)
- [x] T079 [P] Add synthetic policy-principal fixtures under `backend/crates/lewo_tests/fixtures/policy_principals/` for allowed+satisfied, denied, unsatisfied consent, unknown/unavailable access/consent, disabled/deleted, and adult-eligibility states (refs: quickstart Prerequisites, eligibility/decision-cross-product) (depends: T078)
- [x] T080 Implement `backend/crates/lewo_tests/tests/identity_policy_principal_port.rs` with leaf functions named `identity_*`, executed by the exact quickstart/Cargo filter `identity_`, proving exact persistence of valid policy states; missing/stale/ambiguous/conflicting evidence fails closed; exact replay and version/decision-time rules; explicit lifecycle transition matrix; deleted-to-active reactivation rejection; atomic principal/state writes; redacted errors; schema-scoped identity capability; a bare verified Firebase identity does not create policy/access/consent/ProductUser/mapping state; mapping concurrency converges to one authoritative winner without orphans; and the identity audit adapter remains append-only (refs: FR-AUTH-005, FR-AUTH-006, FR-AUTH-007, FR-AUTH-008, FR-SEC-004, RISK-019, quickstart §3) (depends: T026, T078, T070, T079)
- [x] T081 Document in `backend/crates/identity_access/src/application/ports/provision_policy_principal.rs` that the production Policy Principal Provisioning Boundary producer remains outside this feature (refs: plan External Dependencies, research §14) (depends: T078)
- [x] T082 Implement `backend/crates/lewo_tests/tests/security_deleted_identity_digest.rs` with leaf functions named `identity_*`, executed by the exact quickstart/Cargo filter `identity_`, proving deterministic purpose-separated HMAC digest; versioned length-prefixed binding; key ID bound to purpose, encoding version, and secret material; wrong-material/same-ID rejection; active/retained key rotation; wrong purpose, unknown key, expired retained key, and binding mismatch; complete 180-day boundary; readiness coverage failure; post-readiness unknown-key TOCTOU regression; request-time fail-closed guard; retained-key post-readiness lookup; ordinary retry and rotated retry; expired-row re-arm; concurrent re-arm; narrow privilege behavior; corrupt persisted key/digest binding; redacted debug/error paths; and read-only repeated lookup (refs: FR-AUTH-009, CL-001, quickstart §3) (depends: T026, T071, T074)

**Checkpoint**: Authoritative suites pass under the exact `identity_` filter: policy-principal provisioning fails closed and never infers access or consent from a bare Firebase identity; policy/lifecycle persistence remains atomic and conflict safe; ProductUser mapping concurrency converges without orphan rows; identity audit persistence is append-only; and deleted-identity digest/tombstone protection remains fail closed across key rotation, post-readiness key changes, atomic re-arm, and the complete 180-day non-rebinding horizon. Audit application policy and flow wiring remain Phase 11.

---
## Phase 11: ProductUser Resolution, Lifecycle Authorization, and Identity Audit Wiring

**Purpose**: US1 identity use cases with audits integrated into the actual flows.

- [x] T083 [P] [US1] Implement identity domain types in `backend/crates/identity_access/src/domain/{product_user,external_identity,eligibility,mapping_conflict}.rs` (refs: FR-AUTH-004..008, DM-001/002) (depends: T035)
- [x] T084 [US1] Register identity domain modules in `backend/crates/identity_access/src/domain/mod.rs` (refs: ADR-0001) (depends: T083)
- [x] T085 [US1] Implement identity audit application policy in `backend/crates/identity_access/src/application/audit_policy.rs` covering mapping conflict, denied/unknown access and consent, lifecycle denial, deletion instruction, and policy provisioning changes (refs: FR-SEC-004/005, FR-OBS-004) (depends: T075, T084)
- [x] T086 [US1] Implement mapping-conflict security alert emitter in `backend/crates/identity_access/src/application/mapping_conflict_alert.rs` writing through the identity audit port without exposing mapping details (refs: FR-SEC-004, FR-OBS-004, FM-AUTH-008) (depends: T076, T085)
- [x] T087 [US1] Implement `ResolveProductUser` in `backend/crates/identity_access/src/application/resolve_product_user.rs` using policy/mapping/tombstone repositories and audit policy (no direct SQL), returning `account_access_unavailable` on conflict (refs: FR-AUTH-005..008, data-model Identity resolution) (depends: T072, T073, T074, T085, T086)
- [x] T088 [US1] Implement `AuthorizeActiveUser` in `backend/crates/identity_access/src/application/authorize_active_user.rs` returning `account_disabled`/`account_deleted` and recording lifecycle denials through the audit policy (refs: FR-AUTH-008, FM-AUTH-006/007) (depends: T072, T087, T085)
- [x] T089 [US1] Wire identity audit calls into `provision_policy_principal.rs` for policy provisioning changes (refs: FR-SEC-004) (depends: T078, T085)
- [x] T090 [US1] Map identity errors to TypeSpec envelopes in `backend/crates/api_runtime/src/http/error_map.rs` including HTTP 409 `account_access_unavailable` for every protected operation union (refs: contracts/v1/errors.tsp, FR-AUTH-003) (depends: T087, T069)
- [x] T091 [P] [US1] Implement `backend/crates/lewo_tests/tests/identity_first_access_100.rs` with `identity_*` test functions for AC-US1-001/002 (refs: AC-US1-001, AC-US1-002, RISK-002) (depends: T026, T087, T025)
- [x] T092 [P] [US1] Implement `backend/crates/lewo_tests/tests/eligibility_decision_cross_product.rs` with `eligibility_*` test functions for fail-closed access/consent and guided-without-assignment adult states (refs: AC-US1-004/005, RISK-019/020, FM-DEPENDENCY-001, FM-EXP-006) (depends: T026, T087, T079)
- [x] T093 [P] [US1] Implement `backend/crates/lewo_tests/tests/identity_lifecycle_and_conflict.rs` with `identity_*` test functions asserting HTTP 409 `account_access_unavailable`, audit/alert emission from wired use cases, and non-resolution by unchanged automatic retry (refs: FM-AUTH-008, FR-OBS-004, RISK-012) (depends: T026, T087, T086, T088)

**Checkpoint**: Identity suites asserting audits depend on wired use cases.

---

## Phase 12: LanguageSet Domain, Profile Digests, Mutation, Compaction, and Profile Audit Wiring

**Purpose**: US1/US2 profile mutation with operation digests and compaction before resurrection tests.

- [x] T094 [P] [US1] Implement LanguageSet domain in `backend/crates/language_profile/src/domain/language_set.rs` (catalogue domain already exists from bootstrap) (refs: FR-LS-001, FR-LS-007..012, DM-003..008, RISK-004) (depends: T036, T056)
- [x] T095 [US1] Register language_profile domain modules in `backend/crates/language_profile/src/domain/mod.rs` (refs: ADR-0001) (depends: T094, T056)
- [x] T096 [US1] Define `shared_kernel::AccountBindingId` opaque UUIDv4 newtype and implement profile-operation digest in `backend/crates/language_profile/src/infrastructure/crypto/operation_digest.rs` with canonical normalized payload serialization (domain separator, digest-format version, raw 16-byte server-resolved `AccountBindingId`, observed-version marker/optional u64 BE, native/learning option IDs, target count, sorted targets), versioned length-prefixing, HMAC-SHA-256, stored digest-version and key ID, and verification for the complete operation lifetime and replay window (refs: FR-OFF-002/003/004/011, ADR-0005, ADR-0007) (depends: T036, T041)
- [x] T097 [US1] Author reviewed additive `language_profile` migration `backend/migrations/language_profile/2003_add_account_binding_id.sql` (next free `2xxx` after ledger `2001`/`2002`) with fail-fast empty-table preconditions on `language_profile.language_profiles` and `language_profile.profile_operations` before any schema change (repositories T097/T098 not yet implemented; production endpoint absent; legacy operation digests omit binding; synthetic backfill would alter canonical replay identity; binding cannot be derived from `ProductUserId`); on any legacy row the migration MUST error, leave schema unchanged, emit a bounded diagnostic without user identifiers, and MUST NOT generate bindings or backfill operation digests; after preconditions pass, atomically add `language_profiles.account_binding_id uuid NOT NULL UNIQUE` and `profile_operations.account_binding_id uuid NOT NULL` without a permanent `DEFAULT gen_random_uuid()` (binding is created by application/repository head initialization; one stable binding per profile head; not derived from `ProductUserId`; create-or-read race converges to committed winner; loser candidate discarded; existing binding never rotates on retry; operation copy retained only on the full operation row for digest/replay until compaction); require migration regressions: (1) clean reviewed ledger → migration succeeds, (2) legacy `language_profiles` row → fail with schema unchanged, (3) legacy `profile_operations` row → fail with schema unchanged, (4) migration-runner rerun creates no drift; implement SQLx profile head and immutable LanguageSet repository in `backend/crates/language_profile/src/infrastructure/repositories/profile_repository.rs` with idempotent create-or-read head semantics matching those column rules (refs: FR-LS-002..004, FR-OFF-004, ADR-0002, ADR-0007) (depends: T048, T042, T094, T096)
- [x] T098 [P] [US1] Implement SQLx operation authorization/result/tombstone repository in `backend/crates/language_profile/src/infrastructure/repositories/operation_repository.rs` using the operation digest and persisting the copied authoritative `account_binding_id` from the locked profile head so exact retry retains the original account context; repository MUST NOT accept client-supplied binding as authority; uses the T097 schema columns (refs: FR-OFF-002/004/011, ADR-0002, ADR-0007) (depends: T048, T042, T096, T097)
- [x] T099 [P] [US1] Define profile audit port in `backend/crates/language_profile/src/application/ports/profile_audit.rs` (refs: FR-SEC-004, ADR-0001) (depends: T036)
- [x] T100 [P] [US1] Implement SQLx profile audit and outbox repositories in `backend/crates/language_profile/src/infrastructure/repositories/{profile_audit_repository,outbox_repository}.rs` (refs: FR-SEC-004, ADR-0002) (depends: T048, T042, T099)
- [x] T101 [US1] Register language_profile repositories and crypto in `backend/crates/language_profile/src/infrastructure/{repositories/mod.rs,mod.rs}` (catalogue already registered) (refs: ADR-0001) (depends: T059, T097, T098, T100, T096)
- [x] T102 [US1] Implement profile audit application policy in `backend/crates/language_profile/src/application/audit_policy.rs` covering operation authorization, accepted/unchanged/rejected/expired/reused/version-conflict mutations, compaction, and export/deletion actions (refs: FR-SEC-004/005) (depends: T099)
- [x] T103 [US1] Implement `AuthorizeProfileOperation` in `backend/crates/language_profile/src/application/authorize_profile_operation.rs` creating or reading the profile head, returning `AccountBindingId`, persisting the operation with owner/`AccountBindingId`/session/document/correlation, and recording authorization audits through the audit policy (refs: FR-OFF-002/004, ADR-0005, ADR-0007) (depends: T098, T102, T097)
- [x] T104 [US1] Define and implement `ReadLanguageProfile` in `backend/crates/language_profile/src/application/read_language_profile.rs` with port definitions as needed, returning the active immutable profile plus current catalogue support annotations and public `AccountBindingId` without exposing `ProductUserId` or SQLx rows (refs: FR-LS-002, ADR-0001, ADR-0007) (depends: T097, T058)
- [x] T105 [US1] Define and implement `ReadCatalogue` in `backend/crates/language_profile/src/application/read_catalogue.rs` with port definitions as needed, returning the active published catalogue snapshot without exposing SQLx rows (refs: FR-LS-009..012, ADR-0001) (depends: T058)
- [x] T106 [US1] Implement `MutateLanguageProfile` in `backend/crates/language_profile/src/application/mutate_language_profile.rs` with operation→head lock order, operation digest verification using the stored operation `AccountBindingId` (request body MUST NOT contain binding), public result precedence, fail-closed audited integrity handling when head/operation bindings diverge, and mutation-outcome audits (refs: FR-LS-002..006, FR-OFF-003/004/005/008/011, FM-OFF-001/002/005, FM-LS-004, ADR-0007) (depends: T097, T098, T100, T103, T096, T102)
- [x] T107 [US4] Implement operation compaction application service `backend/crates/language_profile/src/application/compact_operations.rs` that atomically and idempotently replaces eligible full operation records with the minimal active-account integrity record in `operation_nonreuse_tombstones`, drops copied `AccountBindingId` (binding MUST NOT transfer into the tombstone), drops digest/key ID/normalized choices/result payload/session-document-correlation identifiers, preserves owner and original expiry, ensures the operation ID can never become new, performs no digest verification after compaction, participates in export and deletion, uses server time, and records compaction audits without binding in audit details (refs: CL-001, FR-OFF-011, FR-SEC-005, ADR-0007, data-model Retention) (depends: T098, T102)
- [x] T108 [US1] Expose `GET /api/v1/language-profile` and `POST /api/v1/language-profile/mutations` in `backend/crates/api_runtime/src/http/routes/language_profile.rs` calling `ReadLanguageProfile` and `MutateLanguageProfile` application services only, with TypeSpec-aligned bodies and 409 `account_access_unavailable` (mutation body size limit applied later) (refs: contracts/v1/service.tsp, FR-AUTH-010) (depends: T106, T104, T090, T069)
- [x] T109 [US1] Register language_profile routes in `backend/crates/api_runtime/src/http/routes/mod.rs` (refs: ADR-0001) (depends: T108)
- [x] T110 [P] [US1] Implement `backend/crates/lewo_tests/tests/profile_role_invariants.rs` with `profile_domain_*` test functions for fixture family `profile/role-invariants` (refs: DM-003..008, RISK-004) (depends: T026, T094)
- [x] T111 [P] [US1] Implement `backend/crates/lewo_tests/tests/profile_first_save.rs` with `profile_postgres_*` test functions for AC-US1-003/005 proving first authorization generates one stable `AccountBindingId`, exact retries retain it, and public responses contain no `ProductUserId` (refs: FR-LS-002, FR-OFF-004, AC-US1-003, ADR-0007) (depends: T026, T108, T092)
- [x] T112 [P] [US2] Implement `backend/crates/lewo_tests/tests/profile_sequential_10000.rs` with `profile_postgres_*` test functions for AC-US2-001/002 (refs: AC-US2-001/002, quickstart §5) (depends: T026, T108)
- [x] T113 [P] [US2] Implement `backend/crates/lewo_tests/tests/profile_two_client_race_1000.rs` with `profile_concurrency_*` test functions (`cargo test --workspace profile_concurrency_ -- --test-threads=1`) for AC-US2-003 (refs: AC-US2-003, RISK-004) (depends: T026, T108)
- [x] T114 [P] [US4] Implement `backend/crates/lewo_tests/tests/operation_replay.rs` with `operation_replay_*` test functions for exact replay of the same canonical payload (including stored binding), changed-payload reuse of the same OperationId, binding-change altering digest, operation expiry boundary, and AC-US4-002 (refs: AC-US4-002, FR-OFF-003/004, FM-OFF-002, FM-OFF-005, SC-004, quickstart §5, ADR-0007) (depends: T026, T108)
- [x] T115 [P] [US4] Implement `backend/crates/lewo_tests/tests/operation_resurrection.rs` with `operation_resurrection_*` test functions for AC-US4-003 and RISK-010 proving: tombstone contains no `AccountBindingId`; tombstone contains no digest/key ID; knowledge of the old binding cannot resurrect the operation; same or different owner receives the approved expired/non-enumerating outcome; compaction retry remains idempotent and does not restore removed fields; depending on compaction behavior from `compact_operations.rs` (refs: AC-US4-003, RISK-010, FR-OFF-011, ADR-0007, quickstart §5) (depends: T026, T108, T107)
- [x] T116 [P] [US1] Implement `backend/crates/lewo_tests/tests/identity_authorization_two_owner.rs` with `identity_*` test functions returning non-enumerating `resource_not_found`, proving two owners receive different bindings, public responses contain no `ProductUserId`, and wrong-owner access remains non-enumerating (refs: FR-AUTH-010, FR-OFF-004, FM-OWN-001, RISK-003, ADR-0007) (depends: T026, T108)
- [x] T117 [P] [US2] Implement `backend/crates/lewo_tests/tests/profile_catalogue_support_change.rs` with `profile_postgres_*` test functions proving stored versions remain immutable when support annotations change (refs: AC-US2-004, FR-LS-012) (depends: T026, T058, T097)
- [x] T118 [P] [US1] Implement `backend/crates/lewo_tests/tests/operation_digest_crypto.rs` with `operation_replay_*` test functions for rotation, expired-key, wrong-purpose, wrong-key-ID, retention-horizon, and binding-byte inclusion cases for the profile-operation key family only (refs: FR-OFF-002/004/011, ADR-0005, ADR-0007) (depends: T026, T096, T098)

**Checkpoint**: Mutation, compaction, and resurrection suites with `profile_*`/`operation_*` prefixes pass.

---
## Phase 13: Guided Baseline Screen Workflow (No Experiment Extension)

**Purpose**: Dependency-complete guided ScreenDocument delivery with feature enablement, application-layer reads/resolution, and a runnable guided backend—without assignment, timing anchors, or exposure.

- [x] T119 [US3] Author reviewed additive onboarding migration `backend/migrations/onboarding/3003_add_account_binding_id.sql` (next free after ledger `3001`/`3002`) with fail-fast empty-table precondition on `onboarding.screen_document_resolutions` before any schema change (onboarding must not read private `language_profile` tables; an old issued resolution cannot safely receive an authoritative binding; feature unpublished so backfill is not required); on any legacy row the migration MUST fail closed, leave schema unchanged, and emit a bounded diagnostic without user identifiers; after the precondition passes, add nullable `account_binding_id uuid` with state constraint `draft`/`compatibility_unavailable` ⇒ `account_binding_id IS NULL`, `issued` ⇒ `account_binding_id IS NOT NULL` (preferred atomic-finalization: binding set in the same UPDATE that transitions `draft` → `issued`; never set on compatibility failure); require migration/repository regressions: (1) empty table → migration succeeds, (2) legacy draft row → fail with schema unchanged, (3) legacy issued row → fail with schema unchanged, (4) repository cannot persist an invalid state/binding combination; implement SQLx onboarding session and document-attempt repository in `backend/crates/onboarding/src/infrastructure/repositories/session_document_repository.rs` enforcing that model (refs: data-model onboarding sessions/documents, ADR-0002, ADR-0007) (validation: cargo-test:profile_migration_smoke; cargo-test:session_document_repository_t119; tasks-generated-check; tasks-verify) (depends: T049, T042, T037, T096)
- [x] T120 [US3] Define feature-configuration repository port in `backend/crates/onboarding/src/application/ports/feature_configuration_repository.rs` (refs: FR-EXP-001, ADR-0005, ADR-0001) (depends: T037)
- [x] T121 [US3] Implement SQLx feature-configuration repository in `backend/crates/onboarding/src/infrastructure/repositories/feature_configuration_repository.rs` separate from experiment configuration (refs: FR-EXP-001, ADR-0002) (depends: T049, T042, T120)
- [x] T122 [US3] Author reviewed onboarding-owned seed migration `backend/migrations/onboarding/3004_seed_language_profile_onboarding_feature.sql` creating or updating only feature key `language-profile-onboarding-enabled`, reviewed enabled state, guided default behavior, and configuration version; idempotent or fail-safe on conflicting unexpected state; preserve matching reviewed configuration; reject or expose drift rather than silently overwriting incompatible configuration; must follow schema migration `3003_add_account_binding_id.sql` in the reviewed ledger order `3001`/`3002`/`3003`/`3004`/`3005` (refs: FR-EXP-001, ADR-0005, ADR-0002, ADR-0007) (depends: T049, T121, T119)
- [x] T123 [P] [US3] Implement `backend/crates/lewo_tests/tests/screen_document_feature_configuration.rs` with `screen_document_*` test functions covering enabled, disabled, missing, and malformed feature configuration after the feature seed migration is applied via the migrate binary (refs: FR-EXP-001, quickstart §6) (depends: T026, T122, T052)
- [x] T124 [P] [US3] Implement ScreenDocument domain assembly in `backend/crates/onboarding/src/domain/screen_document.rs` with allowlists only, accepting one authoritative `AccountBindingId` for issued documents, enforcing `TS-ScreenDocument-accountBindingId-currentProfile-match` so top-level document binding and `currentProfile.accountBindingId` match when `currentProfile` is present, rejecting mismatch before wire serialization, never inventing a binding for compatibility failures, and never copying binding from an arbitrary profile DTO without equality check (refs: FR-SCR-001..005, ADR-0003, ADR-0007, TS-ScreenDocument-accountBindingId-currentProfile-match) (depends: T037, T094, T096)
- [x] T125 [US3] Register onboarding domain, session repository, and feature-configuration modules in `backend/crates/onboarding/src/{domain,infrastructure/repositories}/mod.rs` (refs: ADR-0001) (depends: T119, T121, T124)
- [x] T126 [P] [US3] Define onboarding audit port in `backend/crates/onboarding/src/application/ports/onboarding_audit.rs` (refs: FR-SEC-004, ADR-0001) (depends: T037)
- [x] T127 [P] [US3] Implement SQLx onboarding audit repository in `backend/crates/onboarding/src/infrastructure/repositories/onboarding_audit_repository.rs` (refs: FR-SEC-004/005) (depends: T049, T042, T126)
- [x] T128 [US3] Implement onboarding audit application policy in `backend/crates/onboarding/src/application/audit_policy.rs` covering compatibility failure, assignment and guided fallback, timing-evidence rejection, event reuse, experiment stop, and retention/deletion actions (refs: FR-SEC-004/005) (depends: T126)
- [x] T129 [US3] Implement capability negotiation in `backend/crates/onboarding/src/application/negotiate_screen_document.rs` selecting highest mutual schema and independently supportable fallbacks including `learning_language_selector_fallback`/`default` (refs: FR-SCR-006..009, contracts/v1/screen-document.tsp) (depends: T124, T128)
- [x] T130 [US3] Implement `create_or_resume_screen_resolution` in `backend/crates/onboarding/src/application/create_or_resume_screen_resolution.rs` owning resolution-state transitions through onboarding repository ports (refs: FR-SCR-001, ADR-0001) (depends: T119, T125)
- [x] T131 [US3] Implement `finalize_screen_resolution` in `backend/crates/onboarding/src/application/finalize_screen_resolution.rs` (refs: FR-SCR-001, ADR-0001) (depends: T130)
- [x] T132 [US3] Implement `record_compatibility_failure` in `backend/crates/onboarding/src/application/record_compatibility_failure.rs` recording compatibility-failure audits (refs: FM-SCR-001..003, FR-SEC-004) (depends: T130, T128)
- [x] T133 [US3] Implement guided baseline composition workflow `backend/crates/api_runtime/src/composition/resolve_onboarding_screen.rs` depending only on public application services/ports from `identity_access`, `language_profile` (`ReadLanguageProfile`, `ReadCatalogue`, `AuthorizeProfileOperation`), and `onboarding` (`create_or_resume_screen_resolution`, `negotiate_screen_document`, `finalize_screen_resolution`, `record_compatibility_failure`, feature-configuration), enforcing feature enablement independently of experiment activation, passing `AccountBindingId` only through the public authorization/application result into issued documents, issuing no binding on compatibility failure, with no assignment, no timing anchor, no exposure, and no imports of another module's `infrastructure` or SQLx row types (refs: data-model Semantic delivery, ADR-0001, ADR-0007, FR-SCR-001..009, FR-SEC-002, FR-EXP-001) (depends: T087, T088, T104, T105, T103, T129, T130, T131, T132, T122, T090)
- [x] T134 [US3] Expose `POST /api/v1/onboarding/screen-documents:resolve` in `backend/crates/api_runtime/src/http/routes/onboarding_screens.rs` calling the guided baseline composition workflow with 406 compatibility IDs and 409 conflict unions (refs: contracts/v1/service.tsp, FM-SCR-001..003) (depends: T133, T043)
- [x] T135 [US3] Register onboarding screen routes in `backend/crates/api_runtime/src/http/routes/mod.rs` (refs: ADR-0001) (depends: T134, T109)
- [x] T136 [US3] Enforce 64 KiB profile mutation body limit before deserialization in `backend/crates/api_runtime/src/http/routes/language_profile.rs` (refs: FR-SEC-002) (depends: T108)
- [x] T137 [US3] Enforce ScreenDocument serialized response limit (256 KiB) and JWT header/bearer size limit (16 KiB) for guided routes (refs: FR-SEC-002, FR-AUTH-001) (depends: T134, T069)
- [x] T138 [US3] Implement decode/collection limits in `backend/crates/api_runtime/src/http/decode_limits.rs` (refs: FR-SEC-002) (depends: T043)
- [x] T139 [US3] Implement trusted-proxy Forwarded parsing in `backend/crates/api_runtime/src/http/trusted_proxy.rs` accepting one trusted hop and rejecting `X-Forwarded-For` for abuse scope (refs: FR-SEC-003, ADR-0004) (depends: T041, T043)
- [x] T140 [US3] Implement guided-route GCRA rate limiters in `backend/crates/api_runtime/src/http/rate_limit.rs` for profile and screen-resolve routes plus pre-auth scope, and register them with decode limits and trusted-proxy middleware in the router (refs: FR-SEC-003, CL-002, ADR-0004) (depends: T138, T139, T108, T134, T069)
- [x] T141 [US3] Implement guided runtime composition `backend/crates/api_runtime/src/composition/guided_application.rs` wiring validated config, schema-scoped pools, auth middleware, identity/access/consent resolution, profile read/mutation routes, guided ScreenDocument resolution, active catalogue, the static Vue asset service module, liveness and guided-MVP readiness (including feature seed `language-profile-onboarding-enabled` + active catalogue checks), guided-route input bounds/rate limits/trusted-proxy controls, and graceful startup/shutdown—without experiment delivery, event ingestion, workers, retention, or full observability (refs: ADR-0006, plan Delivery, FR-EXP-001, FR-SEC-002/003) (depends: T041, T042, T043, T044, T069, T109, T135, T133, T064, T122, T136, T137, T140)
- [x] T142 [US3] Create guided executable binary `backend/crates/api_runtime/src/bin/guided_server.rs` (register `[[bin]] name="guided_server"`) that runs `composition/guided_application.rs`; exact local command `cargo run -p api_runtime --bin guided_server` (refs: ADR-0006, quickstart §4) (depends: T141)
- [x] T143 [P] [US3] Implement `backend/crates/lewo_tests/tests/screen_document_capability_and_forbidden.rs` with `screen_document_*` test functions against the guided screen endpoint for older/current/newer/future matrices and independent fallbacks, plus AccountBindingId cross-field regressions: application-negative mismatch fixture `account-binding-current-profile-mismatch.json` is rejected by the application/domain layer; matching positive fixture is accepted; document without `currentProfile` is accepted; serialized response never contains two different bindings; failure never discloses both values (refs: AC-US3-001, RISK-006, ADR-0007, TS-ScreenDocument-accountBindingId-currentProfile-match, quickstart §6) (depends: T026, T134, T142, T124)
- [x] T144 [P] [US3] Implement `backend/crates/lewo_tests/tests/screen_document_safe_fallback.rs` with `screen_document_*` test functions proving forbidden actions never execute and 406 returns document/session/correlation IDs without mutation authorization (refs: FM-SCR-003, FR-SCR-009) (depends: T026, T134)
- [x] T145 [P] [US3] Implement `backend/crates/lewo_tests/tests/screen_document_oversized.rs` with `screen_document_*` test functions proving the server refuses to issue a ScreenDocument over 256 KiB (refs: FR-SEC-002, FM-SEC-001) (depends: T026, T134)
- [x] T146 [P] Implement `backend/crates/lewo_tests/tests/architecture_composition_boundaries.rs` with `architecture_*` test functions rejecting `api_runtime` composition imports of another module's `infrastructure` namespace or SQLx row types (refs: ADR-0001) (depends: T026, T133, T039)

**Checkpoint**: Guided resolve endpoint, guided server, and `screen_document_*` suites pass without experiment dependencies.

---
## Phase 14: Experiment Extension: Assignment, Timing Anchors, and Extended Composition

**Purpose**: Bootstrap experiment configuration and extend screen composition with sticky assignment and timing anchors after guided baseline exists.

- [x] T147 [P] [US3] Define experiment-configuration repository port in `backend/crates/onboarding/src/application/ports/experiment_configuration_repository.rs` separate from feature configuration (refs: FR-EXP-002, ADR-0005) (depends: T037)
- [x] T148 [US3] Implement SQLx experiment-configuration repository in `backend/crates/onboarding/src/infrastructure/repositories/experiment_config_repository.rs` (refs: FR-EXP-002, ADR-0002) (depends: T049, T042, T147)
- [x] T149 [US3] Author reviewed onboarding-owned seed migration `backend/migrations/onboarding/3005_seed_language_profile_onboarding_experiment.sql` creating or updating only experiment ID `language-profile-onboarding-layout`, version `1`, guided weight `5000`, compact weight `5000`, assignment-rule version, and initial non-active status; idempotent or fail-safe on conflicting unexpected state; preserve matching reviewed configuration; reject or expose drift rather than silently overwriting incompatible configuration; must follow reviewed feature seed `3004_seed_language_profile_onboarding_feature.sql` in ledger order `3001`/`3002`/`3003`/`3004`/`3005`; not a guided-MVP dependency (refs: FR-EXP-002..004, ADR-0005, ADR-0002, ADR-0007) (depends: T049, T148, T122)
- [x] T150 [P] [US3] Implement SQLx sticky-assignment repository in `backend/crates/onboarding/src/infrastructure/repositories/assignment_repository.rs` (refs: FR-EXP-004, DM-010) (depends: T049, T042)
- [x] T151 [US3] Register experiment repositories in `backend/crates/onboarding/src/infrastructure/repositories/mod.rs` (refs: ADR-0001) (depends: T125, T148, T150, T127)
- [x] T152 [US3] Implement sticky assignment service in `backend/crates/onboarding/src/application/assign_experiment.rs` with SHA-256 rule and guided_without_assignment for non-confirmed adult eligibility, recording assignment and guided-fallback audits (refs: FR-EXP-004/005, RISK-007/009/020) (depends: T148, T150, T087, T128)
- [x] T153 [US3] Implement timing-anchor infrastructure in `backend/crates/onboarding/src/infrastructure/crypto/timing_anchor.rs` supporting both issuance and verification of algorithm, type, issuer, audience, purpose, key ID, document/user/session/correlation/assignment/variant/expiry bindings, current and retained keys, online/offline timing bounds, and key rotation; issue HS256 anchors only for assigned delivery (refs: FR-EXP-016, ADR-0005, RISK-016) (depends: T041, T152)
- [x] T154 [US3] Extend composition workflow `backend/crates/api_runtime/src/composition/resolve_onboarding_screen.rs` to evaluate experiment activation independently from feature enablement, obtain or reuse sticky assignment, issue the assigned variant, issue a timing anchor only for assigned delivery, force guided delivery after stop/protection state, and preserve exact retry behavior—still using only module application ports (refs: FR-EXP-001..006/015, ADR-0005) (depends: T133, T152, T153, T149)
- [x] T155 [P] [US3] Implement `backend/crates/lewo_tests/tests/experiment_assignment_and_timing.rs` with `experiment_assignment_*` test functions proving assigned documents include assignment+bound anchor, feature-enabled/experiment-inactive delivers guided without assignment, feature-disabled/experiment-active delivers no onboarding, stopped experiments deliver guided without new assignments, and missing/malformed experiment configuration fail-safes to guided with audit (refs: AC-US3-002/003/005, FR-EXP-001/006/015, RISK-007) (depends: T026, T134, T154, T122, T149)
- [x] T156 [P] [US3] Implement `backend/crates/lewo_tests/tests/experiment_assignment_timing_anchor_crypto.rs` with `experiment_assignment_*` test functions for rotation, expired-key, wrong-purpose, wrong-key-ID, binding-mismatch, and online/offline bound cases for the timing-anchor key family only (refs: FR-EXP-016, RISK-016) (depends: T026, T153)

**Checkpoint**: Assignment/timing-anchor suites pass; guided baseline remains independently usable without experiment config.

---

## Phase 15: Onboarding Event Ingestion, Event Digest, and Exposure Classification

**Purpose**: US3 event API with purpose-separated event digests and counted vs diagnostic_only exposure.

- [x] T157 [US3] Implement event digest in `backend/crates/onboarding/src/infrastructure/crypto/event_digest.rs` with canonical event serialization, HMAC-SHA-256, key ID/version persistence, exact retry versus changed-payload detection, and verification through the complete event-deduplication period (refs: FR-EXP-010/011, ADR-0002) (depends: T037, T041)
- [x] T158 [US3] Implement SQLx event ingestion and replay repository in `backend/crates/onboarding/src/infrastructure/repositories/event_repository.rs` using the event digest (refs: FR-EXP-010/011, ADR-0002) (depends: T049, T042, T157)
- [x] T159 [P] [US3] Implement SQLx product-fact and counted-exposure repositories in `backend/crates/onboarding/src/infrastructure/repositories/{product_fact_repository,exposure_repository}.rs` (refs: FR-EXP-008, DM-010) (depends: T049, T042)
- [x] T160 [US3] Register event/exposure repositories and event digest in `backend/crates/onboarding/src/infrastructure/{repositories/mod.rs,mod.rs}` (refs: ADR-0001) (depends: T151, T158, T159, T157, T153)
- [x] T161 [US3] Implement event ingestion service `backend/crates/onboarding/src/application/ingest_onboarding_event.rs` for all seven TypeSpec variants, verifying timing anchors and event digests, and recording event-reuse audits (refs: FR-EXP-009..011, contracts/v1/events.tsp) (depends: T158, T159, T153, T157, T128)
- [x] T162 [US3] Implement exposure classification `backend/crates/onboarding/src/application/classify_exposure.rs` for online, anchored offline, and diagnostic-only reasons using timing-anchor verification (refs: FR-EXP-007/008/016, FM-EXP-001/002/004, RISK-016) (depends: T161, T153)
- [x] T163 [US3] Expose `POST /api/v1/onboarding/events` in `backend/crates/api_runtime/src/http/routes/onboarding_events.rs` with TypeSpec-aligned bodies and 409 `account_access_unavailable` | `event_identifier_reused` (event body size limit applied later) (refs: contracts/v1/service.tsp) (depends: T162, T090, T069, T043)
- [x] T164 [US3] Register onboarding event routes in `backend/crates/api_runtime/src/http/routes/mod.rs` (refs: ADR-0001) (depends: T163, T135)
- [x] T165 [P] [US3] Implement `backend/crates/lewo_tests/tests/onboarding_event_idempotency.rs` with `onboarding_event_idempotency_*` test functions (refs: FR-EXP-011, AC-US3-004/007, quickstart §8) (depends: T026, T163)
- [x] T166 [P] [US3] Implement `backend/crates/lewo_tests/tests/exposure_timing.rs` with `exposure_timing_*` test functions for the online/offline/skew/forged/out-of-range matrix (refs: AC-US3-006, quickstart §8, RISK-016) (depends: T026, T163)
- [x] T167 [P] [US3] Implement `backend/crates/lewo_tests/tests/contract_synchronization_failure_codes.rs` with `contract_*` test functions asserting `account_access_unavailable` is a valid `SynchronizationFailureCode` (refs: contracts/v1/events.tsp, FM-AUTH-008) (depends: T026, T033, T163)
- [x] T168 [P] [US3] Implement `backend/crates/lewo_tests/tests/onboarding_event_digest_crypto.rs` with `onboarding_event_idempotency_*` test functions for rotation, expired-key, wrong-purpose, wrong-key-ID, and changed-payload detection for the event key family only (refs: FR-EXP-010/011) (depends: T026, T157, T158)

**Checkpoint**: Exposure timing and event idempotency suites with exact quickstart prefixes pass.

---

## Phase 16: Profile Outbox Protocol, Completion Projection, and Experiment Decision Lifecycle

**Purpose**: Cross-module profile-outbox claim/deliver/ack through application ports; analysis worker; no private-table access from api_runtime.

- [x] T169 [US3] Emit `FirstLanguageSetAcceptedV1` in the same transaction as first accepted LanguageSet via `backend/crates/language_profile/src/application/mutate_language_profile.rs` outbox append (refs: ADR-0001, ADR-0002, RISK-017) (depends: T106, T100)
- [x] T170 [US3] Implement public language_profile outbox application surface in `backend/crates/language_profile/src/application/profile_outbox.rs` with bounded operations to claim available `FirstLanguageSetAcceptedV1` events, return a versioned event envelope, acknowledge successful delivery, release or record bounded failure for retry, and expose eligible backlog/watermark information—SQL and `FOR UPDATE SKIP LOCKED` remain in language_profile infrastructure (refs: ADR-0001, ADR-0002, RISK-017) (depends: T169, T100)
- [x] T171 [P] [US3] Implement SQLx completion-projection and analysis-snapshot repositories in `backend/crates/onboarding/src/infrastructure/repositories/{completion_repository,analysis_snapshot_repository}.rs` (refs: data-model experiment_analysis_snapshots, DM-012) (depends: T049, T042)
- [x] T172 [US3] Register completion/analysis repositories in `backend/crates/onboarding/src/infrastructure/repositories/mod.rs` (refs: ADR-0001) (depends: T160, T171)
- [x] T173 [US3] Implement onboarding delivery port/service `backend/crates/onboarding/src/application/deliver_profile_event.rs` that accepts the versioned event through its public application port, idempotently creates the completion projection, and returns a bounded delivery result (refs: FR-EXP-017, DM-012, ADR-0001) (depends: T170, T171, T161)
- [x] T174 [US3] Implement outcome derivation `backend/crates/onboarding/src/application/derive_experiment_outcomes.rs` enforcing completion/abandonment exclusivity and exit-not-independent-outcome (refs: FR-EXP-017, FM-EXP-005, RISK-018, CL-003) (depends: T173)
- [x] T175 [US3] Implement experiment decision engine `backend/crates/onboarding/src/application/decide_experiment.rs` producing immutable analysis snapshots with server cutoff, outbox-backlog watermark, versioned Newcombe–Wilson 95% interval, ≥100 exposures/variant, ≥5pp uplift, lower bound >0, guardrails, and decisions `compact_winner` | `inconclusive` | `safety_stopped` (refs: FR-EXP-013..015, CL-003, ADR-0005, RISK-008) (depends: T174, T171)
- [x] T176 [US3] Implement `ReadExperimentReport` port and service in `backend/crates/onboarding/src/application/{ports/read_experiment_report.rs,read_experiment_report.rs}` returning persisted decision inputs, algorithm version, interval, guardrails, and result (refs: data-model Ownership ReadExperimentReport) (depends: T175)
- [x] T177 [US3] Implement immediate stop of new experimental delivery after confirmed protection regression in `backend/crates/onboarding/src/application/stop_experiment_delivery.rs`, forcing guided without new assignments and recording experiment-stop audits (refs: FR-EXP-014/015, FM-EXP-003) (depends: T148, T152, T128, T154)
- [x] T178 [US3] Implement outbox worker loop `backend/crates/api_runtime/src/workers/outbox_worker.rs` that orchestrates (1) claim through language_profile `profile_outbox`, (2) deliver through onboarding `deliver_profile_event`, (3) acknowledge success or release/fail for retry, (4) emit bounded backlog and retry signals—and MUST NOT query either module's private tables directly (refs: ADR-0006, FR-OBS-002, ADR-0001) (depends: T170, T173, T045)
- [x] T179 [US3] Register outbox worker in `backend/crates/api_runtime/src/workers/mod.rs` (refs: ADR-0001) (depends: T178)
- [x] T180 [US3] Implement experiment-analysis worker `backend/crates/api_runtime/src/workers/experiment_analysis_worker.rs` that waits for mature outcome windows, verifies the outbox/backlog watermark, invokes `decide_experiment`, persists one immutable result per cutoff, invokes experiment delivery stop when the decision is `safety_stopped`, and remains idempotent on restart (refs: FR-EXP-013..015, ADR-0006) (depends: T175, T177, T170, T045)
- [x] T181 [US3] Register experiment-analysis worker in `backend/crates/api_runtime/src/workers/mod.rs` after the outbox worker (refs: ADR-0001) (depends: T179, T180)
- [x] T182 [P] [US3] Implement `backend/crates/lewo_tests/tests/experiment_analysis_outcomes.rs` with `experiment_analysis_*` test functions covering completion/abandonment exclusivity and exit-not-independent-outcome (refs: AC-US3-007, RISK-018, quickstart §8) (depends: T026, T174)
- [x] T183 [P] [US3] Implement `backend/crates/lewo_tests/tests/experiment_analysis_decisions.rs` with `experiment_analysis_*` test functions covering compact winner, insufficient sample, uplift below threshold, interval crossing zero, each guardrail failure, protection regression, incomplete windows, pending outbox backlog, no counted exposure, and repeated analysis at the same cutoff (refs: FR-EXP-013..015, CL-003, RISK-008, quickstart §8) (depends: T026, T175, T177, T180)
- [x] T184 [P] [US3] Implement `backend/crates/lewo_tests/tests/offline_sync_outbox_protocol.rs` with `offline_sync_*` test functions for duplicate delivery, crash after onboarding projection before acknowledgement, acknowledgement retry, poison event and bounded retry, backlog watermark, and completion association during delayed delivery (refs: FR-EXP-017, RISK-017, quickstart §7) (depends: T026, T178, T173, T170)
- [x] T185 [P] [US4] Implement `backend/crates/lewo_tests/tests/analytics_delivery_fault.rs` with `analytics_delivery_fault_*` test functions proving valid profile mutation succeeds when the outbox worker/exposure ingestion is unavailable (refs: AC-US4-005, FR-OFF-010, FM-OFF-006, RISK-017, quickstart §8) (depends: T026, T108, T163, T178)

**Checkpoint**: Outbox protocol, experiment analysis, and analytics-fault suites with exact quickstart prefixes pass.

---

## Phase 17: Authenticated Web Token Provider Boundary

**Purpose**: Provider-neutral ID-token access without registration/sign-in UI.

- [x] T186 [US1] Define provider-neutral port `web/src/app/auth/auth_token_provider.ts` exposing getValidIdToken, refresh, and provider-neutral error types (refs: FR-AUTH-001/011, scope controls) (depends: T023, T034)
- [x] T187 [US1] Implement Firebase adapter `web/src/app/auth/firebase_auth_token_provider.ts` reading the current Firebase session, obtaining a valid ID token, supporting forced token refresh, and exposing provider-neutral errors through the T186 port without registration, login, consent, age, or account-administration UI; once the production adapter exists, update the retained Phase 2 probe `web/tests/contract/firebase_token_probe.test.ts` so it stops maintaining a parallel inline production-equivalent implementation of token acquisition/error mapping and instead imports and exercises the real Firebase adapter or a narrow production-owned test seam used by that adapter—retained coverage must continue to prove ordinary `getIdToken()`, forced `getIdToken(true)` refresh, absent-session handling, bounded provider-error mapping, and no explicit token persistence using deterministic fake Firebase `User` objects where live Firebase credential exchange is not required (refs: FR-AUTH-011, artifacts/rollout/firebase-web-sdk-gate.md) (depends: T186, T023)
- [x] T188 [P] [US1] Implement deterministic fake adapter `web/src/app/auth/fake_auth_token_provider.ts` for unit, contract, and e2e tests (refs: quickstart §3–§4 test isolation) (depends: T186)
- [x] T189 [US1] Implement authenticated HTTP client `web/src/shared/contracts/api_client.ts` attaching exactly one bearer token from the auth port and never persisting tokens in IndexedDB or the service worker (refs: FR-AUTH-001, FR-OFF-006, ADR-0005) (depends: T186, T034)

**Checkpoint**: Fake and Firebase adapters satisfy resolve/mutation/event/reconnect clients.

---

## Phase 18: Vue Application Shell, Renderer, Resolve Client, and Submit Orchestration

**Purpose**: Runnable Vue application composing onboarding; resolve client before submit; e2e depends on root composition.

- [x] T190 [US3] Create Vue application shell files `web/index.html`, `web/src/main.ts`, and `web/src/App.vue` (refs: plan Delivery, ADR-0006) (depends: T011)
- [x] T191 [US1] Implement runtime environment validation in `web/src/app/env.ts` failing fast on missing required public configuration (refs: FR-AUTH-011, ADR-0006) (depends: T190)
- [x] T192 [US1] Implement Firebase app/auth initialization without sign-in UI in `web/src/app/firebase_init.ts` (refs: FR-AUTH-011, scope controls) (depends: T191, T023)
- [x] T193 [US1] Implement dependency injection selecting the production Firebase token provider or deterministic test adapter in `web/src/app/di.ts` (refs: FR-AUTH-011, quickstart §3–§4) (depends: T187, T188, T192)
- [x] T194 [US3] Configure Vite dev/preview settings used by Playwright in `web/vite.config.ts` and `web/playwright.config.ts` base URL wiring (refs: plan Technical Context, quickstart §4) (depends: T011, T190)
- [x] T195 [US3] Implement renderer registry and unknown/forbidden component handling in `web/src/features/onboarding/interface/renderer/registry.ts` (refs: FR-SCR-004/005, FM-SCR-001..003) (depends: T134, T034)
- [x] T196 [P] [US3] Implement role-explanation and text-notice fallback components in `web/src/features/onboarding/interface/components/{role_explanation,text_notice_fallback}.vue` (refs: FR-SCR-003, contracts screen-document) (depends: T195)
- [x] T197 [P] [US3] Implement native/learning/target selectors and baseline fallbacks including `learning_language_selector_fallback` in `web/src/features/onboarding/interface/components/{native_language_selector_fallback,learning_language_selector_fallback,target_language_selector_fallback,language_role_selector}.vue` (refs: FR-SCR-007..009, contracts learning_language_selector_fallback) (depends: T195)
- [x] T198 [US3] Implement guided fallback composition in `web/src/features/onboarding/interface/components/guided_language_profile_selection_fallback.vue` (refs: FR-SCR-009) (depends: T195, T197)
- [x] T199 [US3] Implement compact selector component in `web/src/features/onboarding/interface/components/compact_language_profile_selector.vue` (refs: FR-EXP-003) (depends: T195, T197)
- [x] T200 [P] [US3] Implement confirmation and submission components in `web/src/features/onboarding/interface/components/{language_profile_confirmation,language_profile_submission,profile_summary_fallback,submission_fallback}.vue` (refs: FR-SCR-003, contracts screen-document) (depends: T195)
- [x] T201 [P] [US3] Implement progress and validation-summary components in `web/src/features/onboarding/interface/components/{progress_indicator,validation_summary}.vue` (refs: FR-SCR-003, contracts optional sections) (depends: T195)
- [x] T202 [US3] Register guided-baseline onboarding components in the renderer registry index without introducing a router or global state library (refs: FR-SCR-004, plan UI) (depends: T196, T197, T198, T200, T201)
- [x] T203 [US3] Register the compact selector component in the renderer registry index (refs: FR-EXP-003, FR-SCR-004) (depends: T202, T199)
- [x] T204 [US3] Implement semantic action dispatch in `web/src/features/onboarding/application/action_dispatch.ts` limited to allowlisted actions (refs: FR-SCR-004/005) (depends: T195)
- [x] T205 [P] [US1] Implement language-profile form domain state in `web/src/features/onboarding/domain/language_profile_form.ts` (refs: FR-LS-001, FR-SCR-003) (depends: T034)
- [x] T206 [US1] Implement normalized local validation in `web/src/features/onboarding/domain/language_profile_validation.ts` (refs: FR-LS-007..010, FM-LS-001..003) (depends: T205)
- [x] T207 [US1] Implement OperationId lifecycle helper in `web/src/features/onboarding/application/operation_id.ts` creating the ID before document resolve (refs: FR-OFF-002, ADR-0005) (depends: T189)
- [x] T208 [US3] Implement screen resolve client in `web/src/features/onboarding/application/resolve_screen.ts` using capabilities reporting and the authenticated API client (refs: FR-SCR-006, contracts ClientCapabilities) (depends: T189, T134, T195)
- [x] T209 [US1] Implement profile API client in `web/src/features/onboarding/infrastructure/profile_api.ts` depending on `api_client.ts` (refs: contracts profile ops, FR-AUTH-010) (depends: T189, T108)
- [x] T210 [US1] Implement mutation result/error mapping in `web/src/features/onboarding/application/mutation_result_map.ts` (refs: contracts errors, FR-OFF-003/005) (depends: T209)
- [x] T211 [US1] Implement submit orchestration in `web/src/features/onboarding/application/submit_profile_mutation.ts` composing provider-neutral API client, OperationId lifecycle, screen resolve client, form validation, profile mutation client, and result/error mapping (refs: FR-OFF-002, FR-LS-002, AC-US1-003) (depends: T206, T207, T208, T209, T210)
- [x] T212 [US3] Implement event emitters in `web/src/features/onboarding/application/events.ts` for all seven event variants via the authenticated API client (refs: FR-EXP-009/010) (depends: T189, T163)
- [x] T213 [US3] Implement exposure gate in `web/src/features/onboarding/application/exposure_gate.ts` requiring visible, accessibility-tree, and operable evidence before `experiment_variant_rendered` (refs: FR-EXP-007, RISK-007) (depends: T212)
- [x] T214 [US3] Implement onboarding application controller/state machine in `web/src/features/onboarding/application/onboarding_controller.ts` with observable states resolving, rendering, editing, submitting, completed, compatibility fallback, authentication paused, reconnect required, and terminal failure; guided baseline path MUST NOT require assignment, timing anchors, events, or exposure (refs: FR-SCR-001..009, FR-OFF-006, AC-US1-003) (depends: T208, T211, T204)
- [x] T215 [US3] Implement top-level onboarding view `web/src/features/onboarding/interface/OnboardingView.vue` composing resolve client, renderer, form state, actions, and submit orchestration through the controller for the guided baseline path (refs: FR-SCR-001..009, plan UI) (depends: T214, T202, T193)
- [x] T216 [US3] Compose `OnboardingView` into `web/src/App.vue` and boot the application from `web/src/main.ts` without importing or invoking any service-worker module (refs: plan Delivery, ADR-0006) (depends: T215, T190)
- [x] T217 [US3] Extend onboarding controller and `OnboardingView.vue` to compose event emitters and the exposure gate for experiment-capable documents after the guided baseline path works (refs: FR-EXP-007/009/010, RISK-007) (depends: T214, T215, T212, T213)
- [x] T218 [P] [US5] Add presentation styles with logical CSS properties in `web/src/features/onboarding/interface/styles/onboarding.css` sufficient for WCAG layout without introducing a new styling architecture (refs: FR-A11Y-001/008/009) (depends: T195)
- [x] T219 [P] [US3] Implement component-level contract tests in `web/tests/contract/screen_components.test.ts` (refs: ADR-0003, AC-US3-001) (depends: T202, T203)
- [x] T220 [P] [US3] Implement `web/tests/component/screen_fallbacks.test.ts` proving unsupported required sections use declared fallbacks and forbidden actions never execute (refs: AC-US3-001, FM-SCR-002/003) (depends: T195, T197)
- [x] T221 [P] [US3] Implement `web/tests/component/onboarding_root_flow.test.ts` covering controller states for loading/error/reconnect/fixed-safe-fallback against the composed root view (refs: AC-US1-003, FR-SCR-009) (depends: T215, T214)
- [x] T222 [US1] Implement Playwright online onboarding e2e `web/tests/e2e/onboarding-online.spec.ts` creating LanguageSet v1 through the composed Vue application against the guided backend started with exact command `cargo run -p api_runtime --bin guided_server`, using the fake auth token provider (refs: AC-US1-003, quickstart §4) (depends: T216, T211, T208, T188, T111, T194, T142, T122)
- [x] T223 [P] [US3] Implement `web/tests/contract/oversized_screen_document.test.ts` proving the client invokes fixed safe local fallback when an invalid oversized ScreenDocument is encountered (refs: FR-SEC-002, FM-SCR-003) (depends: T195, T034)
- [x] T224 [US3] Verify `npm run build` succeeds for the guided Vue application (without service-worker registration) and record the build command in `web/package.json` (refs: plan Delivery) (depends: T216, T011)

**Checkpoint**: Online guided first-save e2e against the composed App passes.

---

## Phase 19: Account-Partitioned Offline Store and Service Worker

**Purpose**: US4 bounded offline recovery with SW registration from the application entrypoint.

- [x] T225 [US4] Implement IndexedDB partition store in `web/src/features/onboarding/infrastructure/offline_store.ts` keyed by `(AccountBindingId, OnboardingSessionId)`, holding document/catalogue, one pending mutation, timing anchor, and events—never JWTs, Firebase UID, or `ProductUserId` (refs: FR-OFF-001/004/009, ADR-0005, ADR-0007) (depends: T211)
- [x] T226 [US4] Implement reconnect orchestrator in `web/src/features/onboarding/application/reconnect.ts` pausing while the token provider has no valid token, attempting exposure first, then mutation, with 10-attempt/7-day exposure bound (refs: FR-OFF-006/010, AC-US4-005) (depends: T225, T189, T213)
- [x] T227 [US4] Implement account-switch cleanup in `web/src/features/onboarding/application/account_guard.ts` closing and hiding old `(AccountBindingId, OnboardingSessionId)` partitions immediately when online re-resolution returns a different binding or the principal is uncertain (refs: FR-OFF-004, AC-US4-004, RISK-011, ADR-0007) (depends: T225)
- [x] T228 [US4] Wire reconnect and authentication-paused states into `onboarding_controller.ts` (refs: FR-OFF-006, AC-US4-001) (depends: T214, T226)
- [x] T229 [US4] Implement service worker `web/src/service-worker/sw.ts` caching only hashed static shell assets (refs: ADR-0005, FR-OFF-001) (depends: T011, T224)
- [x] T230 [US4] Implement service-worker registration module `web/src/app/register_service_worker.ts` (refs: ADR-0005) (depends: T229)
- [x] T231 [US4] Update `web/src/main.ts` to register the service worker via `register_service_worker.ts` only after that module exists (refs: ADR-0005) (depends: T230, T216)
- [x] T232 [US4] Verify `npm run build` succeeds after service-worker registration is wired into `web/src/main.ts` (refs: plan Delivery, ADR-0005) (depends: T231, T224)
- [x] T233 [P] [US4] Implement `web/tests/offline/service_worker_cache.test.ts` proving only hashed shell assets are cached and authenticated APIs/tokens are never cached (refs: ADR-0005, FR-OFF-001) (depends: T229, T231)
- [x] T234 [P] [US4] Implement offline e2e `web/tests/e2e/offline.spec.ts` for queue/retry/expiry/token-pause/account-switch against the composed Vue application with `offline_sync_*`-aligned client behavior evidence for exact `(AccountBindingId, OnboardingSessionId)` partition isolation (refs: AC-US4-001..004, quickstart §7, RISK-010/011, ADR-0007) (depends: T228, T227, T188, T216, T231)
- [x] T235 [P] [US4] Implement `web/tests/offline/reconnect_ordering.test.ts` for exposure-outage non-blocking mutation (refs: AC-US4-005, RISK-017) (depends: T226)

**Checkpoint**: Offline e2e and reconnect ordering suites pass; SW caches only hashed shell assets.

---

## Phase 20: Accessibility, Localization, and Browser/AT Procedure Preparation

**Purpose**: US5 automated a11y/locale plus browser/AT procedure templates only; execution waits for the RC image.

- [x] T236 [P] [US5] Implement i18n catalogs in `web/src/shared/i18n/` consuming ScreenDocument message IDs with plural/number formatting (refs: FR-A11Y-006/007/010, ADR-0003) (depends: T195)
- [x] T237 [US5] Implement focus management in `web/src/features/onboarding/interface/focus.ts` (refs: FR-A11Y-002..005) (depends: T195)
- [x] T238 [US5] Implement RTL logical reading/focus behavior in `web/src/features/onboarding/interface/rtl.ts` coordinated with `onboarding.css` (refs: FR-A11Y-008/009) (depends: T218, T236)
- [x] T239 [P] [US5] Implement `web/tests/accessibility/onboarding_a11y.test.ts` for guided/compact/fallback WCAG 2.2 AA automated checks (refs: FR-A11Y-001, AC-US5-001/002, RISK-015) (depends: T237, T196, T198, T199, T203)
- [x] T240 [P] [US5] Implement localization/RTL/NFC/script/region e2e `web/tests/e2e/localization.spec.ts` against the composed Vue application (refs: AC-US5-003/004, FR-LS-011, quickstart §9) (depends: T238, T222)
- [x] T241 [US5] Configure automated Playwright projects in `web/playwright.config.ts` for Chromium, Firefox, and WebKit as supporting automation only (refs: FR-A11Y-011, CL-002) (depends: T194)
- [x] T242 [P] [US5] Prepare real Chrome and Edge latest-two-major evidence procedure and result schema in `artifacts/browser/chrome-edge-procedure.md` (execution records are produced only after the RC image exists) (refs: FR-A11Y-011, CL-002, RISK-015) (depends: T241)
- [x] T243 [P] [US5] Prepare Firefox latest-two-major evidence procedure and result schema in `artifacts/browser/firefox-procedure.md` (execution records are produced only after the RC image exists) (refs: FR-A11Y-011, CL-002) (depends: T241)
- [x] T244 [P] [US5] Prepare real Safari latest-two-major evidence procedure and result schema on macOS or an approved provider in `artifacts/browser/safari-procedure.md`, stating Playwright WebKit is supporting only (execution after RC image) (refs: FR-A11Y-011, research §14 Safari gate) (depends: T241)
- [x] T245 [P] [US5] Prepare assistive-technology evidence procedure and result schema in `artifacts/browser/assistive-technology-procedure.md` requiring exact browser, version, OS, and AT names (execution after RC image) (refs: FR-A11Y-002..005, AC-US5-002, quickstart §9) (depends: T239)

**Checkpoint**: Automated a11y/locale suites pass; browser/AT procedure schemas exist without claiming execution evidence.

---

## Phase 21: Event-Route Limits Extension and Rate-Limit Verification

**Purpose**: Extend guided security controls to event routes after all four protected routes exist; verify with `rate_limit_*` suites.

- [x] T246 [P] Document reverse-proxy request/connection bounds as external Ansible configuration requirements in `deploy/PROXY_BOUNDS.md` without implementing the proxy in this repository (refs: ADR-0004, ADR-0006, research §14 TLS proxy) (depends: T001)
- [x] T247 Enforce 16 KiB event request body limit before deserialization in `backend/crates/api_runtime/src/http/routes/onboarding_events.rs` and extend rate limiters from guided routes to all four protected routes (refs: FR-SEC-002/003) (depends: T163, T140)
- [x] T248 Register the extended four-route rate-limit and input-limit middleware set in `backend/crates/api_runtime/src/http/router.rs` used by full composition (refs: ADR-0001, FR-SEC-002/003) (depends: T247, T140, T164)
- [x] T249 [P] Implement `backend/crates/lewo_tests/tests/rate_limit_and_input_limits.rs` with `rate_limit_*` test functions depending on event limit, mutation limit, ScreenDocument response limit, JWT header limit, decode/collection limits, trusted-proxy parser, rate limiter, and middleware/router registration (refs: FM-SEC-001/002, quickstart §3) (depends: T026, T136, T137, T138, T139, T140, T247, T248)

**Checkpoint**: Rate and input-limit suites with `rate_limit_*` prefixes pass for every protected route.

---

## Phase 22: Export/Deletion Adapters, Module Retention Ownership, Observability, and Final Runtime Composition

**Purpose**: Infrastructure-owned SQL for export/deletion; module-owned cleanup; full composition extends guided composition.

- [x] T250 [P] Implement identity_access export application service in `backend/crates/identity_access/src/application/export_contribution.rs` defining owner-scoped ports only (no SQLx) (refs: FR-SEC-006, RISK-012, ADR-0001) (depends: T072, T073, T074, T076)
- [x] T251 [P] Implement identity_access export SQLx repository in `backend/crates/identity_access/src/infrastructure/repositories/export_repository.rs` (refs: FR-SEC-006, ADR-0002) (depends: T250, T042)
- [x] T252 [P] Implement identity_access deletion application service in `backend/crates/identity_access/src/application/deletion_contribution.rs` including immediate access denial hooks and idempotent cleanup/de-identification behavior (no SQLx) (refs: FR-SEC-007, CL-001, ADR-0001) (depends: T072, T073, T074, T076, T085)
- [x] T253 [P] Implement identity_access deletion SQLx repository in `backend/crates/identity_access/src/infrastructure/repositories/deletion_repository.rs` including irreversible de-identification, tombstone retention, and audit-link cleanup (refs: FR-SEC-007, CL-001, ADR-0002) (depends: T252, T071, T042)
- [x] T254 [P] Implement language_profile export application service in `backend/crates/language_profile/src/application/export_contribution.rs` including owner-scoped profile-head `AccountBindingId` mapping and copied bindings from still-existing full `profile_operations` rows as personal data; tombstones contribute no binding because none is stored; binding is never used for owner lookup and MUST NOT appear in export audit details (no SQLx) (refs: FR-SEC-006, ADR-0001, ADR-0007) (depends: T097, T098, T100, T107)
- [x] T255 [P] Implement language_profile export SQLx repository in `backend/crates/language_profile/src/infrastructure/repositories/export_repository.rs` reading profile-head mapping and full-operation copied `account_binding_id` for the authorized owner only; excluding tombstone binding fields (none exist); never using binding for owner lookup; never logging binding in export audit details (refs: FR-SEC-006, ADR-0002, ADR-0007) (depends: T254, T042)
- [x] T256 [P] Implement language_profile deletion application service in `backend/crates/language_profile/src/application/deletion_contribution.rs` that deletes the profile head and its `AccountBindingId` mapping, deletes or atomically compact/de-identifies full operations so copied `profile_operations.account_binding_id` does not survive the owner deletion deadline, leaves operation tombstones without binding, and ensures cleanup leaves no binding in audit/outbox/error details; deliberate reuse of a previously stored binding for another ProductUser is forbidden and no permanent deleted-binding registry is introduced (no SQLx) (refs: FR-SEC-007, FR-OFF-011, ADR-0001, ADR-0007, CL-001) (depends: T097, T098, T100, T102)
- [x] T257 [P] Implement language_profile deletion SQLx repository in `backend/crates/language_profile/src/infrastructure/repositories/deletion_repository.rs` clearing `language_profiles.account_binding_id` with the profile head, clearing or compacting full-row `profile_operations.account_binding_id`, retaining only binding-free `operation_nonreuse_tombstones` as required, and never logging binding in deletion audit details (refs: FR-SEC-007, ADR-0002, ADR-0007, CL-001, profile_operations.account_binding_id, language_profiles.account_binding_id, operation_nonreuse_tombstones) (depends: T256, T042)
- [x] T258 [P] Implement onboarding export application service in `backend/crates/onboarding/src/application/export_contribution.rs` including copied `AccountBindingId` resolution records only in owner-scoped export; never log binding in export audit details (no SQLx) (refs: FR-SEC-006, ADR-0001, ADR-0007) (depends: T119, T158, T159, T171)
- [x] T259 [P] Implement onboarding export SQLx repository in `backend/crates/onboarding/src/infrastructure/repositories/export_repository.rs` reading copied `screen_document_resolutions.account_binding_id` as part of the resolution contribution and never using it for owner lookup instead of `ProductUserId`; never log binding in export audit details (refs: FR-SEC-006, ADR-0002, ADR-0007) (depends: T258, T042)
- [x] T260 [P] Implement onboarding deletion application service in `backend/crates/onboarding/src/application/deletion_contribution.rs` recording retention/deletion audits and deleting or de-identifying copied resolution `AccountBindingId` together with screen-document resolution per CL-001; never log binding in deletion audit details (no SQLx) (refs: FR-SEC-007, ADR-0001, ADR-0007, CL-001) (depends: T119, T158, T159, T171, T128)
- [x] T261 [P] Implement onboarding deletion SQLx repository in `backend/crates/onboarding/src/infrastructure/repositories/deletion_repository.rs` clearing `screen_document_resolutions.account_binding_id` together with owner-owned resolution records; never log binding in deletion audit details (refs: FR-SEC-007, ADR-0002, ADR-0007, CL-001) (depends: T260, T042)
- [x] T262 Register export/deletion repositories in each module's `infrastructure/repositories/mod.rs` (refs: ADR-0001) (depends: T251, T253, T255, T257, T259, T261, T077, T101, T172)
- [x] T263 [P] Implement identity_access infrastructure retention adapter `backend/crates/identity_access/src/infrastructure/repositories/retention_repository.rs` with the time-based queries required by identity cleanup; deletion repositories remain account-deletion only (refs: CL-001, ADR-0002) (depends: T253, T042)
- [x] T264 [P] Implement language_profile infrastructure retention adapter `backend/crates/language_profile/src/infrastructure/repositories/retention_repository.rs` with the time-based queries required by profile cleanup including full-operation → tombstone compaction that removes copied `account_binding_id` with the full row; retention queries MUST NOT return binding in telemetry; active operations before expiry MUST NOT compact; after compaction eligibility binding disappears with the full row; deletion repositories remain account-deletion only (refs: CL-001, ADR-0002, ADR-0007, FR-OFF-011) (depends: T257, T042)
- [x] T265 [P] Implement onboarding infrastructure retention adapter `backend/crates/onboarding/src/infrastructure/repositories/retention_repository.rs` with the time-based queries required by onboarding cleanup; deletion repositories remain account-deletion only (refs: CL-001, ADR-0002) (depends: T261, T042)
- [x] T266 Register retention repositories in each module's `infrastructure/repositories/mod.rs` (refs: ADR-0001) (depends: T263, T264, T265, T262)
- [x] T267 Implement identity_access cleanup application service `backend/crates/identity_access/src/application/cleanup_retention.rs` owning identity cleanup rules through the retention repository port (refs: CL-001, FR-SEC-007, ADR-0001) (depends: T263, T266, T074)
- [x] T268 Implement language_profile cleanup application service `backend/crates/language_profile/src/application/cleanup_retention.rs` that invokes operation compaction and profile-owned audit cleanup through declared ports including the retention repository (refs: CL-001, FR-OFF-011, ADR-0001) (depends: T107, T264, T266, T102)
- [x] T269 Implement onboarding cleanup application service `backend/crates/onboarding/src/application/cleanup_retention.rs` depending on repositories for sessions/documents, assignments/configuration, events, product facts, exposures, completion projections, analysis snapshots, onboarding audits, and the retention repository (refs: CL-001, FR-SEC-007, ADR-0001) (depends: T265, T266, T119, T148, T150, T158, T159, T171, T127)
- [x] T270 Implement retention scheduler worker in `backend/crates/api_runtime/src/workers/retention_worker.rs` that only schedules and observes bounded cleanup batches by calling module-owned cleanup services (refs: CL-001, FR-SEC-007, data-model Retention, ADR-0001) (depends: T267, T268, T269, T045)
- [x] T271 Register retention worker in `backend/crates/api_runtime/src/workers/mod.rs` after outbox and experiment-analysis workers (refs: ADR-0001) (depends: T270, T181)
- [x] T272 Implement JSON tracing and OTLP setup in `backend/crates/api_runtime/src/observability/telemetry.rs` (refs: FR-OBS-001, ADR-0006) (depends: T038, T041)
- [x] T273 Instrument bounded metrics/logs/traces across HTTP routes, auth/policy decisions, profile outcomes, fallback/compatibility, assignment/exposure, sync failures, outbox/retention workers, experiment decisions, and graceful shutdown in `backend/crates/api_runtime/src/observability/signals.rs` (refs: FR-OBS-002/003, ADR-0006) (depends: T272, T108, T134, T163, T178, T175)
- [x] T274 [P] Implement `backend/crates/lewo_tests/tests/observability_metric_label_prohibition.rs` with `observability_*` test functions rejecting user, subject, operation, event, session, assignment, correlation, and trace IDs as metric labels (refs: FR-OBS-003, RISK-013) (depends: T026, T273)
- [x] T275 Expand readiness in `backend/crates/api_runtime/src/http/health.rs` to require validated config, PostgreSQL connectivity, expected migration version, usable Firebase signing keys, active catalogue, and required purpose-separated signing/digest key material (policy-principal producer availability is not a network readiness dependency) (refs: ADR-0006, quickstart §2) (depends: T064, T067, T042, T071, T096, T157, T153, T273, T122)
- [x] T276 Implement graceful shutdown and drain in `backend/crates/api_runtime/src/composition/lifecycle.rs` (refs: ADR-0006) (depends: T045, T043, T272)
- [x] T277 Implement final application composition in `backend/crates/api_runtime/src/composition/application.rs` by extending `guided_application.rs` with experiment delivery, event ingestion, workers (outbox, experiment-analysis, retention), full observability, and full readiness—without duplicating guided route construction (refs: ADR-0006, plan Delivery) (depends: T141, T154, T164, T181, T271, T273, T275, T276, T248)
- [x] T278 Update binary entrypoint `backend/crates/api_runtime/src/main.rs` to run only through `composition/application.rs` (refs: ADR-0006, plan Delivery) (depends: T277, T010)
- [x] T279 [P] Implement `backend/crates/lewo_tests/tests/owner_export.rs` with `owner_export_*` test functions for fixture family export contributions and cross-owner isolation (refs: FR-SEC-006, RISK-012, quickstart §11) (depends: T026, T251, T255, T259)
- [x] T280 [P] Implement `backend/crates/lewo_tests/tests/deletion_contribution.rs` with `deletion_contribution_*` test functions for owner-scoped deletion and de-identification (refs: FR-SEC-007, RISK-012, quickstart §11) (depends: T026, T253, T257, T261)
- [x] T281 [P] Implement `backend/crates/lewo_tests/tests/retention_cleanup.rs` with `retention_*` test functions depending on all module cleanup services, retention adapters, and the retention scheduler (refs: CL-001, RISK-012, quickstart §11) (depends: T026, T267, T263, T268, T264, T269, T265, T270)
- [x] T282 [P] Implement `backend/crates/lewo_tests/tests/fault_injection.rs` with `fault_injection_*` test functions for mapping-conflict alert, five consecutive sync failures, and >5%/20/24h fallback threshold hooks (refs: FR-OBS-004, RISK-013, quickstart §10) (depends: T026, T086, T273, T249)
- [x] T283 Extend architecture tests in `architecture_schema_sql_boundaries.rs` and `architecture_composition_boundaries.rs` after all module adapters, cleanup services, and final composition sources exist: rerun the existing application SQL/SQLx policy across every application directory introduced by later phases; rerun the existing private-infrastructure composition policy across guided and final composition; verify no excluded directories or late-created files escaped discovery; retain the T146 SQLx row-type boundary; add tests only for newly discovered bypass patterns or late source surfaces; do not reimplement the T040/T146 scanner or create a competing policy engine (refs: ADR-0001, ADR-0002) (depends: T040, T146, T250, T252, T254, T256, T258, T260)

**Checkpoint**: Export/deletion/retention suites with exact quickstart prefixes pass; `main.rs` runs full composition extending guided.

---
## Phase 23: Container, Compose, Collector, Recovery Tooling, and Separated Capacity Evidence

**Purpose**: Delivery tooling with Compose depending on real migrate/import binaries and configuration bootstrap; separated latency, cost, and zero-AI evidence.

- [x] T284 Author multi-stage non-root `deploy/Containerfile` building web assets via successful Vue production build and the `api_runtime` binary for same-origin serving (refs: ADR-0006, Constitution XII) (depends: T278, T011, T044, T232)
- [x] T285 Author `deploy/compose.yaml` with app, PostgreSQL 18.4, local OTLP collector, migrate one-shot invoking the `migrate` binary, catalogue-import one-shot invoking the `import_catalogue` binary, applying reviewed onboarding seed migrations for feature and experiment configuration through the migrate binary (refs: ADR-0006, quickstart §2) (depends: T284, T052, T061, T062, T050, T122, T149)
- [x] T286 [P] Author local OpenTelemetry Collector config `deploy/otel/otel-collector.yaml` (refs: ADR-0006, FR-OBS-001) (depends: T272)
- [x] T287 Author local smoke script `deploy/scripts/smoke-local.sh` checking `/live`, `/ready`, non-root user, migrate-before-app, catalogue bootstrap order, and onboarding feature seed migration presence (refs: quickstart §2) (depends: T285, T275)
- [x] T288 Author Compose recovery profile and restore-test script `deploy/scripts/restore-test.sh` plus `deploy/compose.recovery.yaml` (refs: Migration Requirements, quickstart §11) (depends: T285)
- [x] T289 Implement backup/restore integration test `backend/crates/lewo_tests/tests/capacity_backup_restore.rs` with `retention_*` test function `retention_backup_restore_rpo_rto_hooks` that executes exact command `deploy/scripts/restore-test.sh` against an isolated database and asserts RPO≤24h and RTO≤4h measurement hooks (refs: quickstart §11, fixture migration/rollback-restore) (depends: T026, T288)
- [x] T290 [P] Author migration rollback test tooling `deploy/scripts/migration-rollback-rehearsal.sh` and `backend/crates/lewo_tests/tests/profile_migration_rollback.rs` with `profile_postgres_*` test functions preserving accepted versions/operations/assignments/exposures (refs: FR-SCR-010, Migration Requirements) (depends: T026, T053, T285)
- [x] T291 [P] Author k6 scenario file `deploy/k6/onboarding_capacity.js` for 25 concurrent onboarding sessions (refs: SC-007, FR-COST-002, quickstart §10) (depends: T285)
- [x] T292 Author Compose load profile / wrapper `deploy/scripts/run-k6.sh` invoking the k6 scenario against the local topology (refs: quickstart §10) (depends: T291, T285)
- [x] T293 [P] Author capacity result parser `deploy/scripts/parse-k6-thresholds.py` failing only when measured load/latency thresholds are exceeded (p95 interactive ≥2s or p99 save ≥2s); it MUST NOT decide monthly cost or AI/media absence (refs: SC-007, FR-COST-002, RISK-014) (depends: T291)
- [x] T294 [P] Author versioned cost-input file `deploy/cost/feature-cost-inputs.yaml` accounting for VPS, PostgreSQL storage, off-host backups, DNS/TLS where applicable, telemetry sinks, and browser-provider cost where applicable (refs: FR-COST-001, RISK-014) (depends: T001)
- [x] T295 Author cost validator `deploy/scripts/validate-feature-cost.py` that fails when the approved total in `deploy/cost/feature-cost-inputs.yaml` exceeds USD 100/month (refs: FR-COST-001, RISK-014) (depends: T294)
- [x] T296 Author zero-AI/media evidence checker `deploy/scripts/verify-zero-ai-media.py` verifying no AI/media dependency or provider configuration was added, no AI/media request metric or recorded invocation exists in the capacity run, and the cost report records zero paid per-request AI/media operations (refs: FR-COST-001, scope controls) (depends: T292, T295)
- [x] T297 Build the non-root application image, record the immutable image digest in `artifacts/security/image-digest.txt`, and run local/staging smoke validation via `deploy/scripts/smoke-local.sh` (refs: ADR-0006, quickstart §2) (validation: docker-compose-build-app; record-image-digest; smoke-local-up) (profile: container-smoke-v1) (depends: T284, T287)

**Checkpoint**: Compose bring-up, recovery profile, k6 scenario, cost validator, and zero-AI checks are invocable; immutable image digest can be recorded.

---
## Phase 24: CI Workflow and Security Scanning

**Purpose**: Create the CI workflow and explicitly wire every claimed scan; suite-filter discovery runs only after all suites exist.

- [x] T298 Create CI workflow `.github/workflows/ci.yml` running deterministic TypeSpec regeneration via `scripts/contracts/verify-generated.sh`, fixture schema validation, Rust fmt/clippy/tests, architecture tests, web typecheck/unit/contract tests, and generated-file drift/untracked-output checks—without yet claiming SBOM/secret/image scans or full filter discovery (refs: Constitution II/XI/XII, contracts/README.md, quickstart §1–§2) (depends: T031, T033, T034, T039, T040, T011)
- [x] T299 [P] Add SBOM generation step/script `deploy/scripts/generate-sbom.sh` producing application image and dependency SBOMs under `artifacts/security/sbom/` (refs: ADR-0006, FR-SEC-005) (depends: T284)
- [x] T300 Wire SBOM generation into `.github/workflows/ci.yml` (refs: FR-SEC-005, ADR-0006) (depends: T298, T299)
- [x] T301 Add Rust and JavaScript dependency advisory/license checks in `deploy/scripts/dependency-advisories.sh` and wire them into `.github/workflows/ci.yml`; define and enforce a reviewed production Rust advisory policy through `backend/deny.toml` or an explicitly documented equivalent; keep the accepted `RUSTSEC-2023-0071` exception temporary, narrowly scoped to the approved package/version, consistent with `artifacts/rollout/jsonwebtoken-gate.md`, visible in CI, invalid when its package/version no longer matches, and removable after a compatible safe resolution; raw `cargo audit` success must not be the only criterion while the reviewed exception remains active; verify approved direct gated versions for `sqlx`, `jsonwebtoken`, and `jsonschema` against Phase 2 gate evidence, the probe workspace manifest/lockfile, and the production workspace manifest/lockfile, failing on unexplained direct-version drift, missing entries, gate-record disagreement, or an advisory exception that no longer matches its intended package/version without requiring complete lockfile equality; and verify the accepted direct Firebase SDK version against its gate evidence, web manifest, and web lockfile (refs: research §14, FR-SEC-005) (depends: T298, T016, T018, T023)
- [x] T302 [P] Add repository and image secret scanning in `deploy/scripts/secret-scan.sh` failing on detected secrets according to documented policy in `deploy/SECURITY_SCAN_POLICY.md` (refs: FR-SEC-005, ADR-0006) (depends: T284)
- [x] T303 Wire repository/image secret scanning into `.github/workflows/ci.yml` (refs: FR-SEC-005) (depends: T298, T302)
- [x] T304 Add final-image vulnerability scan in `deploy/scripts/image-vuln-scan.sh` recording the immutable image digest and failing per severity/exception policy in `deploy/SECURITY_SCAN_POLICY.md` (refs: ADR-0006, quickstart Acceptance Record) (depends: T284, T299)
- [x] T305 Wire final-image vulnerability scanning and immutable image-digest recording into `.github/workflows/ci.yml` (refs: ADR-0006, FR-SEC-005) (depends: T298, T304, T297)
- [x] T306 Wire `deploy/scripts/verify-quickstart-filters.sh` into `.github/workflows/ci.yml`: invoke the utility once with `--list` so its single `cargo test --locked --workspace -- --list` preflight validates leaf-prefix membership for every authoritative filter and fails on zero members, substring collisions, or ambiguous multi-prefix membership; only after collision-free discovery invoke the utility with `--run` to execute the real filtered suites, and fail CI on any discovery or suite failure without reimplementing per-filter discovery in workflow YAML—depending on every suite that supplies a quickstart filter (refs: quickstart §1–§11, Constitution XI) (depends: T298, T028, T033, T039, T070, T080, T091, T092, T110, T111, T112, T113, T114, T115, T143, T155, T165, T166, T183, T184, T185, T249, T274, T279, T280, T281, T282)

**Checkpoint**: CI workflow invokes regeneration, tests, advisories, SBOM, secret scan, image vuln scan, digest recording, and post-suite filter discovery.

---

## Phase 25: Cross-Story Acceptance Evidence Execution

**Purpose**: Run evidence that is executable in the autonomous development environment, then record explicit handoffs for release evidence that requires external interactive platforms. External handoffs remain closed rollout gates and are never treated as passing execution evidence.

- [x] T307 Execute `deploy/scripts/verify-quickstart-filters.sh --list` once, capture the complete discovery output in `artifacts/tests/quickstart-filter-discovery.txt`, fail on zero members, substring collisions, or ambiguous multi-prefix membership, then execute `deploy/scripts/verify-quickstart-filters.sh --run` only after discovery succeeds and capture the resulting authoritative suite execution evidence as already intended by the acceptance phase (refs: quickstart §1–§11, Constitution XI) (depends: T306)
- [x] T308 [P] Execute the full Phase 4 evidence gate from the repository root, recording each command, stdout/stderr, and exit status in a single report at `artifacts/contracts/phase4-report.txt`: `bash scripts/contracts/verify-generated.sh`; `(cd backend && cargo test --locked --workspace contract_ -- --nocapture)`; `npm run test:contract --prefix web` (refs: quickstart §1, ADR-0003) (depends: T031, T033, T034)
- [x] T309 [P] Execute `cargo test --workspace architecture_` and store evidence in `artifacts/architecture/report.txt` (refs: ADR-0001, quickstart §2) (depends: T039, T040, T283, T146)
- [x] T310 [P] Execute identity/eligibility/profile/operation suites from quickstart §3–§5 using exact filters `identity_`, `eligibility_`, `profile_domain_`, `profile_postgres_`, `profile_concurrency_`, `operation_replay_`, and `operation_resurrection_`; store logs under `artifacts/integration/` (refs: AC-US1/US2/US4, data-model Fixture Map) (depends: T091, T092, T093, T110, T111, T112, T113, T114, T115)
- [x] T311 [P] Execute screen/experiment/exposure/event/analysis suites from quickstart §6/§8 using exact filters `screen_document_`, `experiment_assignment_`, `exposure_timing_`, `onboarding_event_idempotency_`, `experiment_analysis_`, and `analytics_delivery_fault_`; store under `artifacts/experiment/` (refs: AC-US3-001..007) (depends: T143, T155, T165, T166, T182, T183, T185)
- [x] T312 [P] Execute web online/offline/a11y/localization suites from quickstart §4/§7/§9 and store under `artifacts/web/` (refs: AC-US4, AC-US5, RISK-015) (depends: T222, T234, T239, T240)
- [x] T313 [P] Execute `rate_limit_`, `observability_`, and `fault_injection_` suites from quickstart §3/§10 and store under `artifacts/security/` (refs: RISK-001/013, FM-AUTH-008) (depends: T070, T249, T274, T282)
- [x] T314 [P] Execute `owner_export_`, `retention_`, and `deletion_contribution_` suites from quickstart §11 and store under `artifacts/privacy/` (refs: RISK-012, quickstart §11) (depends: T279, T280, T281)
- [x] T315 Execute backup/restore harness and store RPO/RTO evidence in `artifacts/recovery/restore-report.md` (refs: quickstart §11) (depends: T289)
- [x] T316 [P] Execute migration rollback rehearsal and store evidence in `artifacts/recovery/rollback-report.md` (refs: FR-SCR-010, Migration Requirements) (depends: T290)
- [x] T317 Execute `deploy/scripts/run-k6.sh` and `deploy/scripts/parse-k6-thresholds.py`; store latency evidence in `artifacts/capacity/latency-report.md` (refs: SC-007, FR-COST-002, RISK-014, quickstart §10) (depends: T292, T293)
- [x] T318 Execute `deploy/scripts/validate-feature-cost.py` and store cost evidence in `artifacts/capacity/cost-report.md` (refs: FR-COST-001, RISK-014) (depends: T295)
- [x] T319 Execute `deploy/scripts/verify-zero-ai-media.py` and store zero-AI/media evidence in `artifacts/capacity/zero-ai-media-report.md` (refs: FR-COST-001, scope controls) (depends: T296, T317)
- [x] T320 [US5] Execute and record Chrome and Edge latest-two-major real-browser results against the RC image digest in `artifacts/browser/chrome-edge-execution.md` with exact browser/version, OS/version, build/image digest, fixture version, date, pass/fail, and linked defects or approved exceptions (refs: FR-A11Y-011, CL-002, RISK-015) (depends: T242, T297, T222, T232)
- [x] T321 [US5] Execute and record Firefox latest-two-major real-browser results against the RC image digest in `artifacts/browser/firefox-execution.md` with the same required execution fields (refs: FR-A11Y-011, CL-002) (depends: T243, T297, T222)
- [x] T322 [US5] Record the real-Safari external execution handoff in `artifacts/rollout/safari-manual-gate.md`, binding the required latest-two-stable Safari.app cells to the T297 RC digest, `artifacts/browser/safari-procedure.md`, the execution-record schema, required operator inputs, and an explicit `pending`/closed status until genuine macOS or approved-provider evidence exists; MUST NOT execute or synthesize Safari evidence in the autonomous campaign and MUST NOT treat Playwright WebKit as a substitute (refs: FR-A11Y-011, research §14 Safari gate) (depends: T244, T297, T222)
- [x] T323 [US5] Record the external assistive-technology execution handoff in `artifacts/rollout/assistive-technology-manual-gate.md`, binding all required Windows/macOS screen-reader cells to the T297 RC digest, `artifacts/browser/assistive-technology-procedure.md`, the execution-record schema, required human-operator inputs, and an explicit `pending`/closed status until genuine interactive evidence exists; MUST NOT execute or synthesize AT evidence in the autonomous campaign (refs: FR-A11Y-002..005, AC-US5-002, quickstart §9) (depends: T245, T239, T297)
- [x] T324 Write acceptance record `artifacts/acceptance/record.md` linking all completed artifact directories, combining the separate latency, cost, and zero-AI reports, and listing the Safari and assistive-technology handoffs as unresolved external rollout gates rather than passing acceptance evidence (refs: quickstart Acceptance Record) (depends: T307, T308, T309, T310, T311, T312, T313, T314, T315, T316, T317, T318, T319, T320, T321, T322, T323)

**Checkpoint**: Acceptance record links stored autonomous evidence and identifies external Safari/AT evidence as closed manual release gates until genuine execution records are supplied.

---
## Phase 26: External Rollout Gates and Release Evidence

**Purpose**: Production gates distinct from code completion; browser rollout remains closed while required external Safari or assistive-technology execution records are pending.

- [x] T325 Record Policy Principal Provisioning Boundary gate status in `artifacts/rollout/policy-principal-gate.md` requiring the external producer to call the identity_access port only; keep synthetic fixtures for non-prod; block production guided onboarding until access/consent evidence is reliable (refs: plan External Dependencies, research §14, FR-AUTH-007) (depends: T081, T324)
- [x] T326 [P] Record the approved active catalogue rollout gate in `artifacts/rollout/catalogue-gate.md`, confirming before guided onboarding is enabled that: exactly one valid active catalogue exists; its catalogue version and content digest match the reviewed release source; the approved product language-option matrix covers the required native, learning, and target roles, reviewed script/region variants, and required LTR/RTL metadata; catalogue-aware readiness is included in the release evidence; and any mismatch keeps the rollout gate closed (refs: spec Assumptions catalogue required) (depends: T063, T324)
- [x] T327 [P] Record production TLS proxy and telemetry sink acceptance in `artifacts/rollout/ansible-sinks-gate.md` against retention, alerts, redaction, and cost ceiling (refs: research §14, ADR-0006) (depends: T246, T272, T324)
- [x] T328 Record the browser evidence gate status in `artifacts/rollout/browser-matrix-gate.md`: verify the available Chrome, Edge, and Firefox execution records against the RC digest; reference the Safari and assistive-technology manual handoffs; keep the production gate explicitly closed until genuine external records satisfy their validators; keep Playwright WebKit supporting-only and MUST NOT accept procedures, handoffs, or placeholders as passing evidence (refs: FR-A11Y-011, CL-002, RISK-015) (depends: T320, T321, T322, T323, T324)
- [x] T329 [P] Record Firebase revocation-latency and adult-evidence privacy acceptance in `artifacts/rollout/firebase-privacy-gate.md` (refs: ADR-0004, research §14, FR-SEC-008) (depends: T067, T092, T324)
- [x] T330 Record experiment activation gate in `artifacts/rollout/experiment-activation-gate.md` requiring contract/security/a11y/localization/instrumentation/protection evidence plus confirmed-adult reliability; failed experiment gate must not block ordinary guided onboarding (refs: FR-EXP-013..015, CL-003/004, RISK-020) (depends: T324, T325, T183)
- [x] T331 [P] Reference Phase 2 gate evidence from `artifacts/rollout/{sqlx-pg18,jsonwebtoken,schema-validator,firebase-web-sdk}-gate.md` and the retained probe tests in `artifacts/rollout/early-dependency-gates-index.md` without reopening those decisions (refs: research §14) (depends: T016, T018, T020, T023, T030, T324)
- [x] T332 Publish release-candidate summary `artifacts/rollout/rc-summary.md` stating implementation complete versus gates open/closed and confirming no registration/consent/age/admin/catalogue-admin/production policy-principal producer was implemented (refs: Scope controls, quickstart Acceptance Record) (depends: T325, T326, T327, T328, T329, T330, T331)

**Checkpoint**: RC summary states code-complete vs gates open/closed; no out-of-scope producer implemented.

---
## Dependencies and Execution Order

### Phase dependencies

```text
P1 → P2 → P3 → P4
P1 → P5 → P6 → P7 → P8
P2(JWT/probes) → P9 → P10 → P11 → P12 → P13 (guided + feature bootstrap + guided_server)
P13 → P14 (experiment bootstrap/extension) → P15 → P16 (outbox protocol + analysis worker)
P2(Firebase web) → P17 → P18 (Vue shell; npm build before SW) → P19 (SW registration) → P20 (procedures only)
P12+P13 guided routes → P21 → P22 (full composition extends guided) → P23 (RC image) → P24 → P25 → P26
P23 RC image + smoke → P25 local browser execution + external Safari/AT handoffs → P26 browser gate status
All quickstart suites → P24 filter-discovery wiring → P25 filter-discovery execution
```

### Guided MVP (dependency-complete)

Phases **1–13** including feature-configuration bootstrap, application-layer read/resolution services, guided ScreenDocument resolution, **runnable guided backend** (`guided_application.rs` + `guided_server` via `cargo run -p api_runtime --bin guided_server`) and feature seed migration, and guided-route security controls; Phase **17** token provider; guided subset of Phase **18** (Vue shell, resolve-before-submit, controller/view without event/exposure/SW wiring, guided `npm run build`, online e2e against guided server). Identity/profile audits wired into use cases. Excluded: experiment extension (P14), events/exposure (P15), outbox/analysis (P16), service worker (P19), offline, retention/full composition, and post-image browser evidence. No MVP task depends on an omitted phase.

### User story order

1. **US1**: Phases 11–12 + token provider + guided Vue/online path + guided server.
2. **US2**: Profile change/race/catalogue-immutability tests in Phase 12.
3. **US3**: Phases 13–16 + renderer/events (experiment after guided).
4. **US4**: Compaction/resurrection in Phase 12; offline Phase 19; analytics-fault suite.
5. **US5**: Phase 20 procedures + Phase 25 locally executable browser evidence and explicit external Safari/AT release handoffs.

### Parallel examples

```text
# After identity repositories exist (before shared mod.rs registration):
parallel repository implementation files, then sequential registration

# After guided endpoint + guided_server:
screen_document_* suites in parallel

# After experiment extension:
experiment_assignment_* suites
```

---
## Traceability and Completeness

### Quickstart Cargo filter → test-function prefix mapping

| Quickstart filter | Required test-function prefix / suites |
|-------------------|----------------------------------------|
| `contract_` | `contract_*` — TypeSpec/schema/probe/sync-failure contract suites |
| `architecture_` | `architecture_*` — module, schema/SQL, and composition boundary suites |
| `auth_` | `auth_*` — JWT trust-matrix suite |
| `identity_` | `identity_*` — policy-principal, first-access, lifecycle/conflict, two-owner, digest suites |
| `eligibility_` | `eligibility_*` — access/consent cross-product suite |
| `rate_limit_` | `rate_limit_*` — rate and input-limit suite |
| `profile_domain_` | `profile_domain_*` — role/domain invariant suite |
| `profile_postgres_` | `profile_postgres_*` — migration, catalogue bootstrap, first-save, sequential, support-change, rollback suites |
| `profile_concurrency_` | `profile_concurrency_*` — two-client race suite |
| `operation_replay_` | `operation_replay_*` — operation replay and operation-digest crypto suites |
| `operation_resurrection_` | `operation_resurrection_*` — operation resurrection suite (after compaction) |
| `screen_document_` | `screen_document_*` — capability/fallback/oversized/feature-configuration suites |
| `offline_sync_` | `offline_sync_*` — outbox claim/deliver/ack protocol suite |
| `analytics_delivery_fault_` | `analytics_delivery_fault_*` — mutation success while worker unavailable suite |
| `experiment_assignment_` | `experiment_assignment_*` — assignment/timing and experiment-config fail-safe suites |
| `exposure_timing_` | `exposure_timing_*` — online/offline/skew/forged/out-of-range exposure suite |
| `onboarding_event_idempotency_` | `onboarding_event_idempotency_*` — event idempotency and event-digest crypto suites |
| `experiment_analysis_` | `experiment_analysis_*` — outcome exclusivity and analysis decision suites |
| `observability_` | `observability_*` — metric-label prohibition suite |
| `fault_injection_` | `fault_injection_*` — mapping-conflict/sync-failure/fallback-threshold suite |
| `owner_export_` | `owner_export_*` — owner export contribution suite |
| `retention_` | `retention_*` — module cleanup/retention suite |
| `deletion_contribution_` | `deletion_contribution_*` — owner deletion contribution suite |

### Functional requirements → tasks

| Requirement family | Primary tasks |
|--------------------|---------------|
| FR-AUTH-001..011 | identity/auth phases through guided server; web token provider |
| FR-LS-001..012 | catalogue bootstrap; `ReadLanguageProfile`/`ReadCatalogue`; mutation/compaction |
| FR-SCR-001..011 | resolution services; guided composition; `screen_document_*` suites; Vue renderer |
| FR-EXP-001..017 | feature bootstrap (P13); experiment bootstrap/extension (P14); events; outbox protocol; analysis worker |
| FR-OFF-001..011 | operation digest with `AccountBindingId`; profile/operation binding persistence; screen-resolution copied binding; IndexedDB partition by `(AccountBindingId, OnboardingSessionId)`; SW after guided build (ADR-0007) |
| FR-SEC-001..009 | guided-route limits; export/deletion adapters; CI scan wiring |
| FR-OBS-001..004 | telemetry; `observability_*` / `fault_injection_*` |
| FR-COST-001..002 | separated latency/cost/zero-AI evidence |
| FR-A11Y-001..011 | a11y/locale; procedures in P20; locally executable browser evidence plus external Safari/AT handoffs in P25; closed-until-proven browser rollout gate in P26 |

### Early gates (probe code + evidence Markdown)

| Gate | Probe path | Evidence | Retained as |
|------|------------|----------|-------------|
| SQLx / PostgreSQL 18 | `cargo run --locked --manifest-path backend/dependency-probes/Cargo.toml --bin sqlx_pg18_prepare`<br>`cargo run --locked --manifest-path backend/dependency-probes/Cargo.toml --bin sqlx_pg18` | sqlx-pg18-gate.md | `contract_dependency_probes.rs` |
| JWT RS256/PEM/malformed | `cargo run --locked --manifest-path backend/dependency-probes/Cargo.toml --bin jwt_rs256` | jsonwebtoken-gate.md | `contract_dependency_probes.rs` |
| Draft 2020-12 JSON Schema + `$id` | `cargo run --locked --manifest-path backend/dependency-probes/Cargo.toml --bin json_schema_draft2020` | schema-validator-gate.md | `contract_dependency_probes.rs` |
| Firebase web token acquisition | candidate Firebase SDK pin/install in `web/package.json`; retained probe `web/tests/contract/firebase_token_probe.test.ts`; `npm test --prefix web -- --run tests/contract/firebase_token_probe.test.ts` (via `npm run test:contract --prefix web` after Phase 4 wiring) | firebase-web-sdk-gate.md | retained web contract probe (not Rust `contract_dependency_probes.rs`) |

### External rollout gates (not code completion)

Final rollout phase. The autonomous campaign records Safari/AT operator handoffs but never claims external interactive execution. The browser gate remains closed until genuine post-RC-image execution records exist; procedures, handoffs, and placeholders are not passing evidence. Production Policy Principal Provisioning Boundary **producer** remains out of scope.

### Unmapped items

None. All FR families, RISK-001..020 (**no RISK-005** in the authoritative current specification), AC-US1..US5, ADR-0001..0006, and quickstart validation areas map to tasks. Every authoritative quickstart Cargo filter maps to at least one explicitly named test-function prefix.

### Scope confirmation

No task introduces registration UI, consent/age collection, account-policy admin UI, catalogue administration, production provisioning producer, Android/iOS apps, AI/media, LearningUnits, Redis/Kafka/Kubernetes/microservices, generalized platforms, or a generalized feature-flag/experimentation administration platform.

### Format and graph validation

All 332 tasks use `- [ ]`, sequential IDs T001–T332, optional `[P]`, story labels only where applicable, exact paths, refs, and depends. Dependency edges are backward-only; topological sort visits every task (acyclic).

---
## Task Count Summary

| Phase | Tasks | Count |
|-------|-------|------:|
| 1 Repository, Crate Manifests, and Minimal Binary Skeleton | T001–T013 | 13 |
| 2 Pre-Implementation Dependency Gates with Standalone Probes | T014–T024 | 11 |
| 3 Runnable Test Package and Quickstart Filter Registry | T025–T030 | 6 |
| 4 TypeSpec Consumer and Generated-Contract Validation | T031–T034 | 4 |
| 5 Module Layers and Architecture Enforcement | T035–T040 | 6 |
| 6 Runtime Building Blocks (Config, Pools, Router Shell) | T041–T046 | 6 |
| 7 PostgreSQL Migrations, Roles, and Migration Runner Binary | T047–T053 | 7 |
| 8 Language Catalogue Bootstrap (Repository Before Import) | T054–T064 | 11 |
| 9 Firebase Verification and Auth Middleware | T065–T070 | 6 |
| 10 Identity Persistence Adapters, Digest Crypto, and Policy-Principal Port | T071–T082 | 12 |
| 11 ProductUser Resolution, Lifecycle Authorization, and Identity Audit Wiring | T083–T093 | 11 |
| 12 LanguageSet Domain, Profile Digests, Mutation, Compaction, and Profile Audit Wiring | T094–T118 | 25 |
| 13 Guided Baseline Screen Workflow (No Experiment Extension) | T119–T146 | 28 |
| 14 Experiment Extension: Assignment, Timing Anchors, and Extended Composition | T147–T156 | 10 |
| 15 Onboarding Event Ingestion, Event Digest, and Exposure Classification | T157–T168 | 12 |
| 16 Profile Outbox Protocol, Completion Projection, and Experiment Decision Lifecycle | T169–T185 | 17 |
| 17 Authenticated Web Token Provider Boundary | T186–T189 | 4 |
| 18 Vue Application Shell, Renderer, Resolve Client, and Submit Orchestration | T190–T224 | 35 |
| 19 Account-Partitioned Offline Store and Service Worker | T225–T235 | 11 |
| 20 Accessibility, Localization, and Browser/AT Procedure Preparation | T236–T245 | 10 |
| 21 Event-Route Limits Extension and Rate-Limit Verification | T246–T249 | 4 |
| 22 Export/Deletion Adapters, Module Retention Ownership, Observability, and Final Runtime Composition | T250–T283 | 34 |
| 23 Container, Compose, Collector, Recovery Tooling, and Separated Capacity Evidence | T284–T297 | 14 |
| 24 CI Workflow and Security Scanning | T298–T306 | 9 |
| 25 Cross-Story Acceptance Evidence Execution | T307–T324 | 18 |
| 26 External Rollout Gates and Release Evidence | T325–T332 | 8 |
| **Total** | **T001–T332** | **332** |

**By user story (story-labeled tasks only)**: US1 44 · US2 3 · US3 89 · US4 15 · US5 15

**`[P]` tasks**: 122

**Test discovery/filtering strategy**: exact quickstart leaf-function prefixes; `deploy/scripts/verify-quickstart-filters.sh --list` performs one `cargo test --locked --workspace -- --list` preflight, fails on zero valid members, substring collisions, or ambiguous multi-prefix membership, and `--run` executes the real filtered suites only after collision-free discovery.

**Guided backend**: `backend/crates/api_runtime/src/composition/guided_application.rs` + `backend/crates/api_runtime/src/bin/guided_server.rs` via `cargo run -p api_runtime --bin guided_server`.

**Migration / catalogue-import executables**: `backend/crates/api_runtime/src/bin/migrate.rs`, `backend/crates/api_runtime/src/bin/import_catalogue.rs`.
