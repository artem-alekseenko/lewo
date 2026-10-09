# Tasks: Registration and Account Policy

Feature: 004 only. IDs below are local to this file and do not reopen feature 001 tasks.
Sources: spec.md, plan.md, research.md, data-model.md, ADR-0001 and contracts/main.tsp.

## Phase 1: Setup

- [x] T001 Generate pinned TypeSpec/OpenAPI and compatibility fixtures in specs/004-registration-account-policy/contracts/ (refs: FR-010, Constitution II). Read specs/004-registration-account-policy/implementation-handoff.md and this feature's normative sources; finish and verify any existing scaffold within this task's scope. (depends: none)
- [x] T002 Add account_policy crate and architecture ownership inventories in backend/Cargo.toml and backend/crates/test_support/src/architecture.rs (refs: FR-008). Read specs/004-registration-account-policy/implementation-handoff.md and this feature's normative sources; finish and verify any existing scaffold within this task's scope. (depends: T001)

## Phase 2: Foundations

- [x] T003 Implement pure time/evidence/access rules with boundary matrix in backend/crates/account_policy/src/domain/mod.rs (refs: FR-003..007, DM-001..005, SC-001). Read specs/004-registration-account-policy/implementation-handoff.md and this feature's normative sources; finish and verify any existing scaffold within this task's scope. (depends: T002)
- [x] T004 Add append-only business/evidence/decision schema and runtime/admin/migration privileges in backend/migrations/account_policy/5001_account_policy.sql (refs: FR-005..009, FM-005). Read specs/004-registration-account-policy/implementation-handoff.md and this feature's normative sources; finish and verify any existing scaffold within this task's scope. (depends: T003)
- [x] T005 Add versioned keyed principal digest and redaction in backend/crates/account_policy/src/infrastructure/digest.rs (refs: FR-009,016, SC-004). Read specs/004-registration-account-policy/implementation-handoff.md and this feature's normative sources; finish and verify any existing scaffold within this task's scope. (depends: T004)
- [x] T006 Allowlist verified email boolean without email disclosure in backend/crates/identity_access/src/application/ports/external_token_verifier.rs and Firebase verifier (refs: FR-002). Read specs/004-registration-account-policy/implementation-handoff.md and this feature's normative sources; finish and verify any existing scaffold within this task's scope. (depends: T005)

## Phase 3: US1 — Registration policy and entry

Goal: eligible only with verified email and current required evidence. Independent test AC-US1.

- [x] T007 [US1] Implement own-schema repositories and serialized durable exact-retry producer in backend/crates/account_policy/src/infrastructure/repository.rs and src/application/mod.rs (refs: FR-003,004,007,008; FM-005,006). Read specs/004-registration-account-policy/implementation-handoff.md and this feature's normative sources; finish and verify any existing scaffold within this task's scope. (depends: T006)
- [x] T008 [US1] Expose module runtime and provision port facade in backend/crates/account_policy/src/interface/mod.rs and backend/crates/identity_access/src/interface/identity_runtime.rs (refs: FR-008; ADR-0001). Read specs/004-registration-account-policy/implementation-handoff.md and this feature's normative sources; finish and verify any existing scaffold within this task's scope. (depends: T007)
- [x] T009 [US1] Wire fourth runtime pool/config/health and reviewed migrations in backend/crates/api_runtime/src/config/ and src/composition/migrate.rs (refs: FR-008,012,015). Read specs/004-registration-account-policy/implementation-handoff.md and this feature's normative sources; finish and verify any existing scaffold within this task's scope. (depends: T008)
- [x] T010 [US1] Implement verified-principal policy HTTP routes, bounded errors/no-store/body/rate controls and product-request refresh in backend/crates/api_runtime/src/http/routes/account_policy.rs and src/composition/guided_application.rs (refs: FR-002,010,016; FM-001,003,008). Read specs/004-registration-account-policy/implementation-handoff.md and this feature's normative sources; finish and verify any existing scaffold within this task's scope. (depends: T009)
- [x] T011 [US1] Build memory-only policy client and gate before mounting onboarding in web/src/features/account/ and web/src/App.vue (refs: FR-003,004,011,013; AC-US1). Read specs/004-registration-account-policy/implementation-handoff.md and this feature's normative sources; finish and verify any existing scaffold within this task's scope. (depends: T010)
- [x] T012 [US1] Test verified/unverified/bare token, exact/current/outdated/withdrawn versions, optional independence, empty registry and schema fixtures in backend/crates/account_policy/tests/ and web/tests/ (refs: SC-001; FR-002..004,010,012). Read specs/004-registration-account-policy/implementation-handoff.md and this feature's normative sources; finish and verify any existing scaffold within this task's scope. (depends: T011)

## Phase 4: US2 — Policy administration and recovery

Goal: audited policy changes and bounded effective authorization. Independent test AC-US2.

- [x] T013 [US2] Implement audited beta/grant/revoke/status application and noninteractive CLI in backend/crates/account_policy/src/application/admin.rs and backend/crates/api_runtime/src/bin/account_policy_admin.rs (refs: FR-005,006,009). Read specs/004-registration-account-policy/implementation-handoff.md and this feature's normative sources; finish and verify any existing scaffold within this task's scope. (depends: T012)
- [x] T014 [US2] Implement owner export/deletion/retention contributions in backend/crates/account_policy/src/application/rights.rs and src/interface/mod.rs (refs: FR-016, threat-privacy.md). Read specs/004-registration-account-policy/implementation-handoff.md and this feature's normative sources; finish and verify any existing scaffold within this task's scope. (depends: T013)
- [x] T015 [US2] Add runtime/admin/migration role isolation, foreign SQL denial, restore/rights and CLI redaction tests in backend/crates/account_policy/tests/ (refs: FR-008,009,014,016; SC-004). Read specs/004-registration-account-policy/implementation-handoff.md and this feature's normative sources; finish and verify any existing scaffold within this task's scope. (depends: T014)
- [x] T016 [US2] Test 100 concurrent syncs, every crash boundary, exact replay, stale/conflict and ≤300s propagation in backend/crates/account_policy/tests/ (refs: FR-006,007; AC-US2, SC-002,003). Read specs/004-registration-account-policy/implementation-handoff.md and this feature's normative sources; finish and verify any existing scaffold within this task's scope. (depends: T015)
- [x] T017 [US2] Add bounded telemetry and alert integration in backend/crates/account_policy/src/interface/mod.rs and backend/crates/api_runtime/src/observability/ (refs: FR-016; spec Observability). Read specs/004-registration-account-policy/implementation-handoff.md and this feature's normative sources; finish and verify any existing scaffold within this task's scope. (depends: T016)

## Phase 5: US3 — Auth recovery and linking

Goal: keyboard-operable authentication without sensitive offline storage. Independent test AC-US3.

- [x] T018 [US3] Configure in-memory Firebase initialization and provider-neutral auth operations in web/src/app/firebase_init.ts and web/src/app/auth/ (refs: FR-001,011; research Web). Read specs/004-registration-account-policy/implementation-handoff.md and this feature's normative sources; finish and verify any existing scaffold within this task's scope. (depends: T017)
- [x] T019 [US3] Implement Google/password registration/sign-in, verification/resend/reset/logout and explicit ownership-first linking in web/src/features/account/ (refs: FR-001,002,013; FM-007). Read specs/004-registration-account-policy/implementation-handoff.md and this feature's normative sources; finish and verify any existing scaffold within this task's scope. (depends: T018)
- [x] T020 [US3] Test provider collision/linking, cancellation/errors, logout/account race and offline redaction in web/tests/ (refs: FR-001,011,014; SC-004). Read specs/004-registration-account-policy/implementation-handoff.md and this feature's normative sources; finish and verify any existing scaffold within this task's scope. (depends: T019)
- [ ] T021 [US3] Validate keyboard/focus/errors/optional controls/locale and Chromium/Firefox flows in web/tests/e2e/ (refs: FR-013, AC-US3; modern-web-guidance). Read specs/004-registration-account-policy/implementation-handoff.md and this feature's normative sources; finish and verify any existing scaffold within this task's scope. (depends: T020)

## Phase 6: Cross-story validation

- [ ] T022 Package admin binary and runtime-only DB capability in deploy/Containerfile, deploy/compose.yaml and deploy/postgres/grant-local-logins.sh (refs: FR-008,009,015; plan Delivery). Read specs/004-registration-account-policy/implementation-handoff.md and this feature's normative sources; finish and verify any existing scaffold within this task's scope. (depends: T021)
- [ ] T023 Add reproducible contract/architecture/security CI checks in .github/workflows/ and contracts tooling (refs: FR-014; Constitution Delivery). Read specs/004-registration-account-policy/implementation-handoff.md and this feature's normative sources; finish and verify any existing scaffold within this task's scope. (depends: T022)
- [ ] T024 Run backend/web/architecture suites, migration replay/restore, redaction and 25-session 5min capacity/fault checks; record commands/results in specs/004-registration-account-policy/validation.md (refs: FR-014, SC-001..005). Read specs/004-registration-account-policy/implementation-handoff.md and this feature's normative sources; finish and verify any existing scaffold within this task's scope. (depends: T023)
- [ ] T025 Validate quickstart and convergence, document closed production gates/new immutable RC/owner inputs in specs/004-registration-account-policy/validation.md (refs: FR-012,015; spec Assumptions). Read specs/004-registration-account-policy/implementation-handoff.md and this feature's normative sources; finish and verify any existing scaffold within this task's scope. (depends: T024)

## Dependencies and execution

T001 precedes consumers. T002–T006 form foundations. T007→T008→T009→T010→T011→T012.
US2 relies on foundations/producer; US3 relies on contract and frontend gate. T022–T025
follow story checks. Tests/security/a11y are part of each story checkpoint, never deferred
as optional polish. Same-file tasks run sequentially. Potential parallel work: US2 DB
fixtures versus US3 browser fixtures after their respective implementations, and independent
backend/web regressions. No orchestration of old feature tasks is invoked.

MVP is US1 locally with test documents; all three stories and required checks are needed
for this implementation handoff. No production release is part of this task list.
