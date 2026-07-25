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

