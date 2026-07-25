## Phase 10: Identity Persistence Adapters, Digest Crypto, and Policy-Principal Port

**Purpose**: Identity repositories, deleted-identity digest, and provisioning port.

- [x] T071 Implement deleted-identity digest in `backend/crates/identity_access/src/infrastructure/crypto/deleted_identity_digest.rs` with versioned length-prefixed issuer/subject encoding, HMAC-SHA-256, stored key ID, verification against active and retained keys for the complete 180-day non-rebinding horizon, and no raw subject leakage (refs: FR-AUTH-009, ADR-0002, CL-001) (depends: T035, T041)
- [x] T072 [P] Implement SQLx policy-principal and account-policy-state repository in `backend/crates/identity_access/src/infrastructure/repositories/policy_repository.rs` (refs: data-model policy_principals/account_policy_states, ADR-0002) (depends: T047, T042, T035)
- [x] T073 [P] Implement SQLx ProductUser and mapping repository in `backend/crates/identity_access/src/infrastructure/repositories/mapping_repository.rs` supporting create and concurrency-loser resolution (refs: DM-001/002, ADR-0002) (depends: T047, T042)
- [x] T074 [P] Implement SQLx deleted-identity tombstone repository in `backend/crates/identity_access/src/infrastructure/repositories/tombstone_repository.rs` using the deleted-identity digest (refs: FR-AUTH-009, ADR-0002) (depends: T047, T042, T071)
- [x] T075 [P] Define identity audit port in `backend/crates/identity_access/src/application/ports/identity_audit.rs` (refs: FR-SEC-004, ADR-0001) (depends: T035)
- [x] T076 [P] Implement SQLx identity audit repository in `backend/crates/identity_access/src/infrastructure/repositories/identity_audit_repository.rs` (refs: FR-SEC-004, data-model identity_audit_records) (depends: T047, T042, T075)
- [x] T077 Register identity repositories and crypto modules in `backend/crates/identity_access/src/infrastructure/{repositories/mod.rs,mod.rs}` (refs: ADR-0001) (depends: T072, T073, T074, T076, T071)
- [x] T078 Define `ProvisionPolicyPrincipal` port in `backend/crates/identity_access/src/application/ports/provision_policy_principal.rs` and implement `backend/crates/identity_access/src/application/provision_policy_principal.rs` writing only through identity repositories (refs: plan External Dependencies, ADR-0001) (depends: T072, T077)
- [x] T079 [P] Add synthetic policy-principal fixtures under `backend/crates/lewo_tests/fixtures/policy_principals/` for allowed+satisfied, denied, unsatisfied consent, unknown/unavailable access/consent, disabled/deleted, and adult-eligibility states (refs: quickstart Prerequisites, eligibility/decision-cross-product) (depends: T078)
- [x] T080 Implement `backend/crates/lewo_tests/tests/identity_policy_principal_port.rs` with `identity_*` functions proving missing/stale/ambiguous provisioning fails closed and a bare Firebase token never creates allowed access or satisfied consent (refs: FR-AUTH-007, RISK-019) (depends: T026, T078, T070, T079)
- [x] T081 Document in `backend/crates/identity_access/src/application/ports/provision_policy_principal.rs` that the production Policy Principal Provisioning Boundary producer remains outside this feature (refs: plan External Dependencies, research §14) (depends: T078)
- [x] T082 Implement `backend/crates/lewo_tests/tests/security_deleted_identity_digest.rs` with `identity_*` test functions for rotation, expired-key, wrong-purpose, wrong-key-ID, binding-mismatch, and 180-day retention-horizon cases for the deleted-identity key family only (refs: FR-AUTH-009, CL-001) (depends: T026, T071, T074)

**Checkpoint**: Policy-principal port fails closed; deleted-identity digest verifies across 180-day horizon.

---

