## Phase 19: Account-Partitioned Offline Store and Service Worker

**Purpose**: US4 bounded offline recovery with SW registration from the application entrypoint.

- [x] T225 [US4] Implement IndexedDB partition store in `web/src/features/onboarding/infrastructure/offline_store.ts` keyed by `(AccountBindingId, OnboardingSessionId)`, holding document/catalogue, one pending mutation, timing anchor, and events—never JWTs, Firebase UID, or `ProductUserId` (refs: FR-OFF-001/004/009, ADR-0005, ADR-0007) (depends: T211)
- [x] T226 [US4] Implement reconnect orchestrator in `web/src/features/onboarding/application/reconnect.ts` pausing while the token provider has no valid token, attempting exposure first, then mutation, with 10-attempt/7-day exposure bound (refs: FR-OFF-006/010, AC-US4-005) (depends: T225, T189, T213)
- [x] T227 [US4] Implement account-switch cleanup in `web/src/features/onboarding/application/account_guard.ts` closing and hiding old `(AccountBindingId, OnboardingSessionId)` partitions immediately when online re-resolution returns a different binding or the principal is uncertain (refs: FR-OFF-004, AC-US4-004, RISK-011, ADR-0007) (depends: T225)
- [x] T228 [US4] Wire reconnect and authentication-paused states into `onboarding_controller.ts` (refs: FR-OFF-006, AC-US4-001) (depends: T214, T226)
- [ ] T229 [US4] Implement service worker `web/src/service-worker/sw.ts` caching only hashed static shell assets (refs: ADR-0005, FR-OFF-001) (depends: T011, T224)
- [ ] T230 [US4] Implement service-worker registration module `web/src/app/register_service_worker.ts` (refs: ADR-0005) (depends: T229)
- [ ] T231 [US4] Update `web/src/main.ts` to register the service worker via `register_service_worker.ts` only after that module exists (refs: ADR-0005) (depends: T230, T216)
- [ ] T232 [US4] Verify `npm run build` succeeds after service-worker registration is wired into `web/src/main.ts` (refs: plan Delivery, ADR-0005) (depends: T231, T224)
- [ ] T233 [P] [US4] Implement `web/tests/offline/service_worker_cache.test.ts` proving only hashed shell assets are cached and authenticated APIs/tokens are never cached (refs: ADR-0005, FR-OFF-001) (depends: T229, T231)
- [ ] T234 [P] [US4] Implement offline e2e `web/tests/e2e/offline.spec.ts` for queue/retry/expiry/token-pause/account-switch against the composed Vue application with `offline_sync_*`-aligned client behavior evidence for exact `(AccountBindingId, OnboardingSessionId)` partition isolation (refs: AC-US4-001..004, quickstart §7, RISK-010/011, ADR-0007) (depends: T228, T227, T188, T216, T231)
- [ ] T235 [P] [US4] Implement `web/tests/offline/reconnect_ordering.test.ts` for exposure-outage non-blocking mutation (refs: AC-US4-005, RISK-017) (depends: T226)

**Checkpoint**: Offline e2e and reconnect ordering suites pass; SW caches only hashed shell assets.

---

