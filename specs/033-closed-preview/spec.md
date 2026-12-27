# Feature Specification: Closed Preview

**Created**: 2026-12-26

**Status**: Requested by the owner on 2026-12-26: the legal documents must not block the site while it is not open yet; a page that asks for a
login and a password closes it instead, and the documents belong to the removal of that page.

## Problem

Nobody passes the account gate on lewo.app, because no approved legal document is published (POL-001). So the owner cannot use or check the
product there. The documents are needed when the site opens to the public, not while the owner prepares it.

## User Stories

### US1 - A closed site shows only the preview page (P1)

- **AC-US1-001**: Given the closed preview, when a browser without a valid preview cookie opens any page, then it gets the preview page and no
  file or data of the application.
- **AC-US1-002**: Given the right login and password, when the form is sent, then the application opens and stays open in this browser for 30
  days.
- **AC-US1-003**: Given a wrong login or password, then the page says that the login or the password does not fit, without telling which one.

### US2 - Documents are not needed while the site is closed (P1)

- **AC-US2-001**: Given the closed preview and an empty document registry, when a person with a verified email signs in, then the state is
  `eligible` and no document is shown.
- **AC-US2-002**: Given the preview is switched off later, when the same person makes the next request, then the documents decide again and the
  person has to accept them.

### US3 - The site cannot open by accident without documents (P1)

- **AC-US3-001**: Given the Firebase project `lewo-prod`, no closed preview and no valid document registry, then the application does not start
  and names the cause.

## Requirements

- **FR-001**: The closed preview is on when `LEWO_PREVIEW_LOGIN` and `LEWO_PREVIEW_PASSWORD_SHA256` are both set and not empty, and off when both
  are absent or empty. One without the other, a login longer than 64 characters or a hash that is not 64 lowercase hexadecimal characters stops
  the start. No log, error or debug output contains a value.
- **FR-002**: While it is on, a request without a valid preview cookie gets: for `GET` and `HEAD` of a page path HTTP 200 with the preview page;
  for a path under `/api/` HTTP 401 with the code `preview_closed`; for a path under `/assets/` and for `/sw.js` HTTP 404. `/live`, `/ready`, the
  stylesheet of the page and the form target stay open. This check runs before authentication and before any database query of a request.
- **FR-003**: The form sends the login and the password with `POST` in the body. A match answers HTTP 303 to `/` and sets the cookie; anything
  else answers HTTP 401 with the page and the message of AC-US1-003. Login and hash are compared in constant time. A client may try 10 times a
  minute, then gets HTTP 429. The body is limited to 1 KiB.
- **FR-004**: The cookie `__Host-lewo_preview` is `HttpOnly`, `Secure`, `SameSite=Lax`, valid for 30 days, and holds only its end time and an
  HMAC-SHA-256 under a key derived from the operation digest key, the login and the password hash. So a changed login or password ends every
  earlier access. The server checks the end time.
- **FR-005**: The page is in Russian, works without a script, has labelled fields, announces its error, sends `Cache-Control: no-store`,
  `X-Robots-Tag: noindex` and a Content Security Policy without `unsafe-inline`.
- **FR-006**: While the preview is on, the account policy requires a verified email and allowed access, and requires no document and no adult
  representation. It returns no document and records no acceptance. Every other rule of access stays.
- **FR-007**: AC-US3-001 applies to the project `lewo-prod` only; other environments keep starting with an empty registry.
- **FR-008**: Both Compose files and the start helper of the test stand pass the two settings on, and a runbook in Russian says how to create the
  password, change it and open the site.
- **FR-009**: `docs/specification` states the new behaviour.

## Security and Privacy

The preview password is generated with at least 128 random bits; that is why a plain SHA-256 of it is enough on the server. It is one shared
password and gives no identity: people still sign in with Firebase, and all rules on ownership stay. Only people whom the owner gives the
password can enter, and nobody's acceptance of documents is assumed or stored. A stolen cookie gives access only to the sign-in page of the
application, for at most 30 days or until the password changes.

## Limits

One pair of login and password. No list of invited people, no page to change the password. No contract, table, paid call or dependency is added.
Rollback: the previous image ignores the two settings and shows `policy_unavailable` as before.

## Success Criteria

- **SC-001**: On lewo.app the owner passes the preview page, signs in, completes onboarding and saves a word without any published document.
- **SC-002**: The full Rust and web suites pass.
