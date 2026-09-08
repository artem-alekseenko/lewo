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
- [ ] T168 [P] [US3] Implement `backend/crates/lewo_tests/tests/onboarding_event_digest_crypto.rs` with `onboarding_event_idempotency_*` test functions for rotation, expired-key, wrong-purpose, wrong-key-ID, and changed-payload detection for the event key family only (refs: FR-EXP-010/011) (depends: T026, T157, T158)

**Checkpoint**: Exposure timing and event idempotency suites with exact quickstart prefixes pass.

---

