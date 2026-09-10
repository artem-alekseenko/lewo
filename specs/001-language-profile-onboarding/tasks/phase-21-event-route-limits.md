## Phase 21: Event-Route Limits Extension and Rate-Limit Verification

**Purpose**: Extend guided security controls to event routes after all four protected routes exist; verify with `rate_limit_*` suites.

- [x] T246 [P] Document reverse-proxy request/connection bounds as external Ansible configuration requirements in `deploy/PROXY_BOUNDS.md` without implementing the proxy in this repository (refs: ADR-0004, ADR-0006, research §14 TLS proxy) (depends: T001)
- [ ] T247 Enforce 16 KiB event request body limit before deserialization in `backend/crates/api_runtime/src/http/routes/onboarding_events.rs` and extend rate limiters from guided routes to all four protected routes (refs: FR-SEC-002/003) (depends: T163, T140)
- [ ] T248 Register the extended four-route rate-limit and input-limit middleware set in `backend/crates/api_runtime/src/http/router.rs` used by full composition (refs: ADR-0001, FR-SEC-002/003) (depends: T247, T140, T164)
- [ ] T249 [P] Implement `backend/crates/lewo_tests/tests/rate_limit_and_input_limits.rs` with `rate_limit_*` test functions depending on event limit, mutation limit, ScreenDocument response limit, JWT header limit, decode/collection limits, trusted-proxy parser, rate limiter, and middleware/router registration (refs: FM-SEC-001/002, quickstart §3) (depends: T026, T136, T137, T138, T139, T140, T247, T248)

**Checkpoint**: Rate and input-limit suites with `rate_limit_*` prefixes pass for every protected route.

---

