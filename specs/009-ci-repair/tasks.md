# Tasks for CI repair

The evidence and acceptance checks are in [spec.md](spec.md), [research.md](research.md), and [quickstart.md](quickstart.md). Keep production, external repositories, publication, and deployment outside the campaign. Use advisory, compatibility, and image inventory evidence. Preserve all active security gates and test coverage. If upstream resolution is unavailable, report the precise blocker and retain the gate failure. Apply the repository's normal-speed CPU policy to every check.

## Phase 1: Clean identity builds (US1)

- [x] T001 [US1] Gate test-only repository and digest helpers and their imports in `backend/crates/identity_access/src/infrastructure/`. Use only the product diff from `wip/009-ci-repair/t001-ekoomwdx` as an unaccepted draft. Check zero baseline warnings with default features disabled and with `firebase-test-support`. Check the all-feature build and preserve the test-support API. (refs: FR-001) (validation: cargo-fmt-check; cargo-check; cargo-clippy) (depends: none)

## Phase 2: Quickstart suites are discoverable (US3)

- [x] T002 [US3] Resolve `auth_` and `owner_export_` collisions under `backend/crates/` in `api_runtime/src/http/rate_limit.rs`, `lewo_tests/tests/isolated_stand_auth.rs`, and `account_policy/src/application/rights.rs`. Use only the product diff from `wip/009-ci-repair/t002-cysshmgd` as a draft. Preserve assertions and intended membership. Verify discovery reports neither collision. (refs: FR-003) (validation: cargo-fmt-check; cargo-check) (depends: T001)
- [x] T003 [US3] Resolve `identity_` collisions in the account-policy interface and fixture suite and the api_runtime account-policy route tests. Match the selector in `.github/workflows/ci.yml` and its wiring test. Reuse the product diff from `wip/009-ci-repair/t003-bn2xylji` and preserve assertions. The trusted `quickstart-run` gate checks discovery and filtered execution with Docker. (refs: FR-003) (validation: cargo-fmt-check; cargo-package-test:account_policy:us1_access_consent_and_schema_fixtures; quickstart-run) (depends: T002)

## Phase 3: Rust dependency checks pass (US2)

- [ ] T004 [US2] Update the seven compatible transitive packages listed in `research.md` in `backend/Cargo.lock`, using targeted Cargo updates. Verify the affected copies are fixed for those packages and the locked workspace checks. Preserve exact direct pins and existing policy. (refs: FR-002) (validation: cargo-check) (depends: T003)
- [ ] T005 [US2] Resolve the `sqlx-sqlite → libsqlite3-sys` finding in `backend/Cargo.toml` and `backend/Cargo.lock` through a supported parent or feature change. Keep required PostgreSQL features. If the gated SQLx pin changes, keep the probe and reviewed gate evidence aligned. Verify the affected copy is resolved and the existing migration smoke test passes. (refs: FR-002) (validation: cargo-check; cargo-test:profile_migration_smoke:profile_postgres_migration_versions_are_globally_unique_and_ordered) (depends: T004)
- [ ] T006 [US2] Resolve the `jsonwebtoken → elliptic-curve → crypto-bigint` finding in `backend/Cargo.toml` and `backend/Cargo.lock` through a supported parent or feature change. Preserve JWT algorithms and trust checks and align the probe and gate evidence if the direct pin changes. Verify the affected copy, JWT trust test, and existing advisory policy. (refs: FR-002) (validation: cargo-check; cargo-test:auth_jwt_trust_matrix:issuer_mismatch_stays_invalid) (depends: T005)

## Phase 4: Local application image passes its scan (US4)

- [ ] T007 [US4] Refresh the runtime image pin in `deploy/Containerfile` to a supported digest that remedies the seven baseline Debian findings. Preserve the non-root user and entry points. Build locally, record the immutable image digest, and verify the final-image scanner reports no unexcepted findings. (refs: FR-004) (validation: docker-compose-build-app; record-image-digest) (depends: T006)

## Phase 5: Campaign verification

- [ ] T008 Run the final dependency, quickstart, and local image verification in `specs/009-ci-repair/quickstart.md`. Record actual outcomes and the tested digest in `specs/009-ci-repair/verification.md`. Confirm the Rust checks, advisory and filter gates, and local non-root image smoke and scan. Use the trusted `quickstart-run` gate for Docker-backed filtered execution. (refs: SC-001; SC-002; SC-003; SC-004) (validation: cargo-clippy; quickstart-run; docker-compose-build-app; record-image-digest) (depends: T007)

## Dependencies and execution order

T001 through T003 address independently testable warnings and quickstart collisions. T004 through T006 are ordered because they share the lockfile. T007 builds the final dependency state and T008 verifies campaign acceptance. Start with T001 for the smallest directly observable fix.
