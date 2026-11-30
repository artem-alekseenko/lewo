# Firebase session restoration in the current tab

After signing in to Lewo, a user can reload the same tab and continue with their account. On startup, Lewo waits for Firebase to resolve the initial session before offering sign-in or using the signed-in account. Reloading after an explicit sign-out presents the sign-in form. Opening a fresh, independent tab starts a separate session.

Firebase may keep its own session state in `sessionStorage` for the lifetime of the tab. This supersedes the memory-only Firebase Auth decision in [feature 004](../004-registration-account-policy/research.md#web-research). Application-managed credentials, pending provider-link credentials, and account-policy data stay in memory. Sensitive auth and policy data stay out of IndexedDB and service-worker caches. Restoring the session triggers the ordinary account-policy synchronization before onboarding becomes available.

The Google popup and password flow use the same Firebase Auth instance. Verify session persistence in a browser with synthetic Firebase responses and the real client SDK. A Google popup smoke test with real credentials belongs on an authorized test stand. This campaign is local and excludes deployment and production access.
