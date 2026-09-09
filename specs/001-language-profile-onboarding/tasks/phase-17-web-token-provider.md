## Phase 17: Authenticated Web Token Provider Boundary

**Purpose**: Provider-neutral ID-token access without registration/sign-in UI.

- [x] T186 [US1] Define provider-neutral port `web/src/app/auth/auth_token_provider.ts` exposing getValidIdToken, refresh, and provider-neutral error types (refs: FR-AUTH-001/011, scope controls) (depends: T023, T034)
- [x] T187 [US1] Implement Firebase adapter `web/src/app/auth/firebase_auth_token_provider.ts` reading the current Firebase session, obtaining a valid ID token, supporting forced token refresh, and exposing provider-neutral errors through the T186 port without registration, login, consent, age, or account-administration UI; once the production adapter exists, update the retained Phase 2 probe `web/tests/contract/firebase_token_probe.test.ts` so it stops maintaining a parallel inline production-equivalent implementation of token acquisition/error mapping and instead imports and exercises the real Firebase adapter or a narrow production-owned test seam used by that adapter—retained coverage must continue to prove ordinary `getIdToken()`, forced `getIdToken(true)` refresh, absent-session handling, bounded provider-error mapping, and no explicit token persistence using deterministic fake Firebase `User` objects where live Firebase credential exchange is not required (refs: FR-AUTH-011, artifacts/rollout/firebase-web-sdk-gate.md) (depends: T186, T023)
- [x] T188 [P] [US1] Implement deterministic fake adapter `web/src/app/auth/fake_auth_token_provider.ts` for unit, contract, and e2e tests (refs: quickstart §3–§4 test isolation) (depends: T186)
- [x] T189 [US1] Implement authenticated HTTP client `web/src/shared/contracts/api_client.ts` attaching exactly one bearer token from the auth port and never persisting tokens in IndexedDB or the service worker (refs: FR-AUTH-001, FR-OFF-006, ADR-0005) (depends: T186, T034)

**Checkpoint**: Fake and Firebase adapters satisfy resolve/mutation/event/reconnect clients.

---

