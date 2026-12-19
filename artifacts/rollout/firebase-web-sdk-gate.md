# Firebase Web SDK Dependency Gate

**Feature**: `001-language-profile-onboarding`
**Task**: T021 / T022 / T023
**Date**: 2026-12-19 (revalidated for 13.5.1; previously accepted 13.4.0 on 2026-11-29)
**Status**: **Accepted — firebase 13.5.1**

## Candidate

| Item | Value |
|------|-------|
| Package | `firebase` |
| Version | **13.5.1** (exact pin in `web/package.json` + lockfile) |
| Node | 26.14.0 |
| Probe | `web/tests/contract/firebase_token_probe.test.ts` |

## Exact commands

```bash
cd web
npm ci
npm test -- --run tests/contract/firebase_token_probe.test.ts
npm run build   # vue-tsc --noEmit && vite build
```

## Probe coverage and results

| Case | Result |
|------|--------|
| Firebase Auth SDK initialization + absent `currentUser` (SDK-surface test) | pass |
| ID-token acquisition via provider-neutral boundary (`getIdToken`) | pass |
| Forced token refresh (`getIdToken(true)`) | pass |
| Token-acquisition failure + provider error mapping | pass |
| Boundary does not call `setPersistence` (Vitest mock/spy) | pass |
| Boundary does not call `localStorage.setItem` / `sessionStorage.setItem` / `indexedDB.open` (spies; no real Auth init in this test) | pass |

Overall: Vitest **5/5 passed**.

## Persistence wording (scope of this gate)

This gate states only that:

1. the selected Firebase API supports current-user token acquisition and refresh;
2. the proposed provider-neutral boundary does not call `setPersistence`;
3. the boundary does not directly invoke Web Storage or IndexedDB APIs;
4. **Firebase SDK default authentication persistence is outside this gate.**

## Decision

**Selected version: `firebase` 13.5.1**
Keep the exact version and `web/package-lock.json` pinned. No replacement.

The probe passed 5/5 and `npm run build` succeeded with the 13.5.1 pin.
The previously accepted version was 13.4.0.

## Web toolchain pins

`web/package.json` and `web/package-lock.json` are the only source of web toolchain
versions. This gate records only the accepted `firebase` version.

Playwright browsers were not installed and e2e tests were not executed in this phase.

## Scope controls

- No registration, login, consent, age, or account-administration UI was added.
- Probe uses deterministic fakes for `User.getIdToken` where network auth is not required.

## Minimum Phase 2 Vite build scaffold (T021)

Phase 2 also added the minimum files required to prove the accepted Firebase SDK and web
toolchain typecheck and build together:

- `web/index.html`
- `web/src/main.ts`
- `web/tsconfig.json` adjustments
- `web/vite.config.ts` adjustments

This scaffold is **not** the Vue application shell, onboarding UI, registration/sign-in UI,
or production auth integration.

Phase 2 web dependency changes aligned direct devDependency pins with the approved
`research.md` §1 baseline. Current pins live in `web/package.json`.

## Probe scope limits (T022)

The Vitest probe validates:

- the official SDK Auth initialization/current-user surface;
- `getIdToken()`;
- forced `getIdToken(true)` refresh;
- absent-session handling;
- bounded provider-error mapping;
- the future provider-neutral token-provider boundary;
- that the boundary introduces no explicit persistence.

Deterministic fake `User` objects are used where network authentication is not required.

The probe is **not** evidence for:

- real Firebase credential exchange;
- staging-project token issuance;
- production JWT verification;
- Firebase persistence defaults.

Those belong to later auth and rollout tasks.
