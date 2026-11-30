# Tasks for Firebase session restoration in the current tab

Use [the feature requirements](spec.md) for the expected session lifecycle and data boundaries. Keep all checks at normal CPU speed. Keep production, external repositories, publication, and deployment outside the campaign.

## Phase 1: Confirm the session requirements

- [x] T001 Record the owner's accepted tab-scoped session behavior in `spec.md`. Verify the Firebase configuration and the existing account gate in the repository, and record the expected sign-out and policy-sync behavior. (validation: web-typecheck) (depends: none)

## Phase 2: Restore the tab session

- [x] T002 Configure `web/src/app/firebase_init.ts` with Firebase `browserSessionPersistence` at initialization and update its existing focused test. Verify reuse of the same Auth instance and that initialization selects session storage exclusively. Preserve the existing popup call sites and absence of persistence for application-managed credentials. (validation: web-typecheck; web-test-unit; web-build) (depends: T001)
- [x] T003 Show the existing localized loading state in `AccountGate.vue` until the first Auth session snapshot. Verify that the sign-in form is hidden while pending, that an anonymous snapshot shows sign-in, and that a signed-in snapshot triggers normal policy sync before onboarding. Cover the delayed snapshot behavior in the component suite and preserve focus and accessibility. (validation: web-typecheck; web-test-unit; web-build) (depends: T002)

## Phase 3: Verify and document the session lifecycle

- [x] T004 Restore `web/playwright.config.ts` and `web/tests/e2e/firebase-tab-session.spec.ts` from Git commit `e8f819c380e8130cb2868247af33c6673161a63f`. Use only those two files from the saved draft. Verify that the real Firebase browser SDK restores sign-in after reload, an independent tab starts signed out, and sign-out survives reload. (validation: web-typecheck; web-test-unit; web-browser-firebase-session) (depends: T003)
- [x] T005 Link the superseding Firebase persistence decision from the Web research in feature 004. Clarify in that note that account-policy and in-progress linking state remain memory-only. Check the note against the implemented behavior and the feature 010 requirements. (validation: web-test-unit) (depends: T004)
