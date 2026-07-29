## Phase 11: ProductUser Resolution, Lifecycle Authorization, and Identity Audit Wiring

**Purpose**: US1 identity use cases with audits integrated into the actual flows.

- [x] T083 [P] [US1] Implement identity domain types in `backend/crates/identity_access/src/domain/{product_user,external_identity,eligibility,mapping_conflict}.rs` (refs: FR-AUTH-004..008, DM-001/002) (depends: T035)
- [x] T084 [US1] Register identity domain modules in `backend/crates/identity_access/src/domain/mod.rs` (refs: ADR-0001) (depends: T083)
- [x] T085 [US1] Implement identity audit application policy in `backend/crates/identity_access/src/application/audit_policy.rs` covering mapping conflict, denied/unknown access and consent, lifecycle denial, deletion instruction, and policy provisioning changes (refs: FR-SEC-004/005, FR-OBS-004) (depends: T075, T084)
- [x] T086 [US1] Implement mapping-conflict security alert emitter in `backend/crates/identity_access/src/application/mapping_conflict_alert.rs` writing through the identity audit port without exposing mapping details (refs: FR-SEC-004, FR-OBS-004, FM-AUTH-008) (depends: T076, T085)
- [x] T087 [US1] Implement `ResolveProductUser` in `backend/crates/identity_access/src/application/resolve_product_user.rs` using policy/mapping/tombstone repositories and audit policy (no direct SQL), returning `account_access_unavailable` on conflict (refs: FR-AUTH-005..008, data-model Identity resolution) (depends: T072, T073, T074, T085, T086)
- [x] T088 [US1] Implement `AuthorizeActiveUser` in `backend/crates/identity_access/src/application/authorize_active_user.rs` returning `account_disabled`/`account_deleted` and recording lifecycle denials through the audit policy (refs: FR-AUTH-008, FM-AUTH-006/007) (depends: T072, T087, T085)
- [x] T089 [US1] Wire identity audit calls into `provision_policy_principal.rs` for policy provisioning changes (refs: FR-SEC-004) (depends: T078, T085)
- [ ] T090 [US1] Map identity errors to TypeSpec envelopes in `backend/crates/api_runtime/src/http/error_map.rs` including HTTP 409 `account_access_unavailable` for every protected operation union (refs: contracts/v1/errors.tsp, FR-AUTH-003) (depends: T087, T069)
- [x] T091 [P] [US1] Implement `backend/crates/lewo_tests/tests/identity_first_access_100.rs` with `identity_*` test functions for AC-US1-001/002 (refs: AC-US1-001, AC-US1-002, RISK-002) (depends: T026, T087, T025)
- [x] T092 [P] [US1] Implement `backend/crates/lewo_tests/tests/eligibility_decision_cross_product.rs` with `eligibility_*` test functions for fail-closed access/consent and guided-without-assignment adult states (refs: AC-US1-004/005, RISK-019/020, FM-DEPENDENCY-001, FM-EXP-006) (depends: T026, T087, T079)
- [x] T093 [P] [US1] Implement `backend/crates/lewo_tests/tests/identity_lifecycle_and_conflict.rs` with `identity_*` test functions asserting HTTP 409 `account_access_unavailable`, audit/alert emission from wired use cases, and non-resolution by unchanged automatic retry (refs: FM-AUTH-008, FR-OBS-004, RISK-012) (depends: T026, T087, T086, T088)

**Checkpoint**: Identity suites asserting audits depend on wired use cases.

---

