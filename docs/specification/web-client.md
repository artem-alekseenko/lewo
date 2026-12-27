# Web client

Prefix `WEB`. This module describes the client the learner uses: its platform, the bounded offline behaviour of onboarding, the
accessibility of the onboarding screens and the Content Security Policy. Coverage:
[`001.md`](../../specs/031-current-state-baseline/coverage/001.md) (rows with `OFF`, `A11Y` and ADR-0005).

The client is in `web/`. Offline onboarding is in `web/src/features/onboarding`: the browser store in
`infrastructure/offline_store.ts`, the account partition guard in `application/account_guard.ts`, the operation identifier in
`application/operation_id.ts`, the result mapping in `application/mutation_result_map.ts` and reconnection in `application/reconnect.ts`. The
service worker is `web/src/service-worker/sw.ts`. The screen document and its fallbacks are described in the onboarding module, the profile
operations the client sends (LPR-018, LPR-019) in the language profile module and the account binding (IDA-017) in identity and access.
Where the old specification and the code disagree, the rule states the code and the entries D-002 to D-008 of
[`differences.md`](../../specs/031-current-state-baseline/coverage/differences.md) state both sides.

## Platform

- **WEB-001**: The web application in `web/` (Vue 3, built by Vite and served same-origin by the backend image) is the only client. No
  Android, iOS or other native client is built; `android` and `ios` exist only as values of the contract platform field (ONB-004).

## Offline onboarding

- **WEB-002**: A screen document the open page has received stays usable while the connection is lost: the learner can finish the form,
  and a submit that fails on the network keeps the request as the pending mutation and moves the view to `reconnect_required` with the text
  "Connection lost. Try again.". The expiry of the document does not stop a mutation (D-002), and the stored copy is not shown after a
  reload (D-004).
- **WEB-003**: The browser store is IndexedDB through `idb` 8.0.4, with one partition per pair (`AccountBindingId`, `OnboardingSessionId`)
  taken from a schema-valid server document. A partition holds the document with its catalogue snapshot and timing anchor, at most one
  pending mutation and at most one related exposure event. A second pending mutation with another `OperationId`, a second exposure event
  identifier, an event of another type and an exposure that does not match the cached document, operation, correlation and anchor are
  refused. The pinned version differs from ADR-0005 (D-007).
- **WEB-004**: A partition holds no identity token, Firebase UID, `ProductUserId` or raw external subject; a value that contains one is
  refused. When IndexedDB is unavailable the store fails closed and the online path continues.
- **WEB-005**: The `OperationId` is a UUIDv4 from the platform random generator. The client creates it in memory before it resolves the
  screen; the resolved document carries it as its operation identifier, and a mutation is built only when the two are equal. An exact
  retry reuses it. IndexedDB holds it in two places: in the stored screen document, written on every online resolution before any
  mutation is queued, and in the pending mutation, which is accepted only when its identifier equals that of the stored document. When a
  resolution stores a document with another operation identifier, the pending mutation with the old identifier is deleted, and so is a
  queued exposure that no longer matches the new document.
- **WEB-006**: When an online resolution returns another binding than the open partition, or the authenticated principal is uncertain, the
  client closes and hides the open partition at once and copies nothing into the new one. A hidden partition is neither shown nor submitted
  until an online resolution returns its binding again. A new onboarding session under the same binding does not hide the partition.
- **WEB-007**: Synchronization needs a valid identity token. Without one the client pauses in `authentication_paused` before any request,
  uses no exposure attempt and resumes on a retry with a valid token. Ownership is decided by the server: a pending mutation sent with the
  token of another account changes no profile and returns no result of its owner (IDA-016).
- **WEB-008**: The composed client sends the exposure event once, directly, when the gated screen is rendered; a failed send is dropped
  and nothing puts the event into the IndexedDB queue. Reconnection reads the partition once. When an exposure is queued, it sends that
  exposure first and waits until its request settles, by a response or a network error; the request has no timeout, so a request that
  hangs holds back the pending mutation. After an exposure response, a server error or a network error the mutation is sent. Exposure
  and mutation are idempotent on their own, and an exposure result never rolls back the mutation. A retryable mutation failure stays
  queued, and a terminal mutation result clears the pending mutation. See
  [D-006](../../specs/031-current-state-baseline/coverage/differences.md).
- **WEB-009**: An exposure that is already in the queue is sent at most 10 times and not at or after its stored deadline of seven days.
  Each attempt is reserved in IndexedDB before the send; when the reservation cannot be stored nothing is sent, and overlapping
  reconnections cannot exceed ten sends. The queued exposure keeps its document, session, correlation and operation fields so that the
  server can associate it later (ONB-031). Only the store tests fill the queue (WEB-008).
- **WEB-010**: The client maps mutation results: an exact replay is `unchanged`; `operation_identifier_reused` changes nothing and the
  corrected retry uses a new `OperationId`; `operation_expired` is neither a replay nor a new version; `language_set_version_conflict` is
  shown for recovery and is never merged or resent as last-write-wins.
- **WEB-011**: The service worker, served at `/sw.js`, caches only same-origin, content-hashed static assets requested with GET. It caches
  no HTML, no API response and no request with an `Authorization` header, registers no Background Sync and stores no token. On activation it
  deletes only the obsolete caches of its own namespace. `/sw.js` is delivered with the Content Security Policy of WEB-021.

## Accessibility and locale

- **WEB-012**: The guided flow, the compact flow, the guided selection fallback and the safe local screen pass the axe-core 4.14.1 rules
  tagged `wcag2a`, `wcag2aa`, `wcag21a`, `wcag21aa` and `wcag22aa` on the composed application.
- **WEB-013**: Every selection, confirmation, correction and submission works by keyboard. The tab order follows the document order,
  does not wrap and has no trap.
- **WEB-014**: A step change focuses the step heading; a failed submit focuses an error summary whose links point to the invalid controls.
  Focus stays visible.
- **WEB-015**: Each control exposes its accessible name, role, state, required state and selected value. A validation error is text, names
  the language role, is associated with its control and the error summary, and does not depend on colour.
- **WEB-016**: A language choice shows the English name of the option and its autonym when they differ. The client message catalogue names
  exactly the options of the language catalogue (LPR-001).
- **WEB-017**: Visible text is NFC, also a fallback text for a missing message key. Option identifiers are kept and sent unchanged, script
  qualified ones included.
- **WEB-018**: The view takes `lang` and `dir` from the document and falls back to `ltr`. Styles use logical properties; an option label
  whose direction differs from the page is isolated; under `rtl` the tab and selection order follows the reading order. Every issued
  document is `ltr` (ONB-020), so right-to-left is exercised only by tests. Options that differ in script or region stay distinct (LPR-011).
- **WEB-019**: Target counts and guided-step counts use the plural rules and number formatting of the presentation locale, which is `en`
  (ONB-019, ONB-021). Documents after the first save keep `en` (D-003).
- **WEB-020**: The supported browsers are the latest two stable majors of Chrome, Edge, Firefox and Safari.
  `web/tests/app/browser_matrix_gate.test.ts` accepts only validator-accepted execution records bound to the candidate image digest;
  Playwright WebKit and axe-core never stand in for Safari.app or a screen reader. The recorded runs do not all pass (D-008).

## Content Security Policy

- **WEB-021**: Every response of the static asset service that delivers a file, for GET and HEAD and including the page, the scripts
  and `/sw.js`, carries one `Content-Security-Policy` header: `default-src`, `style-src`, `img-src` and `form-action` are `'self'`,
  `script-src` is `'self' https://apis.google.com`, `connect-src` is `'self' https://identitytoolkit.googleapis.com
  https://securetoken.googleapis.com`, `frame-src` is `https://<project>.firebaseapp.com` for the configured Firebase project, and
  `object-src`, `base-uri` and `frame-ancestors` are `'none'`. The policy has no `unsafe-inline` or `unsafe-eval`. A Firebase project
  identifier that is not a valid host label stops the start with a named error. `/api` responses carry no policy. On `lewo.app`
  nginx adds a second policy of its own, and the browser applies both. The client checks
  contract values with ready checks that the build generates from the contract schemas into the module `virtual:contract-validators`,
  so no code the client reaches imports ajv at run time or compiles code with `new Function` or `eval` in the browser; the accepted and refused
  values and the reported issues are those of the schemas.
