# Implementation Plan: Closed Preview

**Branch**: `033-closed-preview` | **Date**: 2026-12-26 | **Spec**: [spec.md](spec.md)

## Design

One pair of settings has two effects in the composition: the preview layer goes around the whole router, and the account policy is built in the
mode that needs no documents. So the site cannot be open and without documents at the same time through a mistake in one of two switches.

- `account_policy`: `SynchronizePolicy` gets the mode when it is built. In the mode without documents the evaluation treats the registry as
  valid, the required evidence as satisfied and the document list as empty. `domain::decide` does not change.
- `api_runtime`: a module `http/preview_gate.rs` holds the page, the form, the cookie and the check. The client limit uses the abuse scope of
  `trusted_proxy.rs`.
- Deployment: the values come from the secrets of the environment. The stand reads them from `secrets/preview.env`, as it does for the
  vocabulary.

**Rejected**: Basic authentication in nginx. It uses the header `Authorization`, which the client needs for its own token, and the release check
expects HTTP 200 on `/`. **Rejected**: test documents on lewo.app, because they would look like real ones. **Rejected**: a separate switch for the
documents, for the reason above.

## Constitution Check

| Principle area | Status |
|---|---|
| Security, privacy, child safety | PASS: access gets narrower; consent is asked for before the site opens; threat notes in the spec |
| Modular architecture | PASS: the policy knows a mode, not the preview page; the page knows nothing of accounts |
| Contracts | PASS: no wire shape of a contract changes; `preview_closed` never reaches a loaded client with a valid cookie |
| Offline | PASS: a client whose cookie ended keeps its queue, because HTTP 401 pauses it |
| Observability and cost | PASS: refused requests are counted by the existing HTTP metrics; no paid call |
| Risk-based testing | PASS: see the tasks |
| Simplicity | PASS: no dependency, table or role |

## Acceptance after the last task

1. Full Rust and web suites, and the image with an empty database.
2. On test.lewo.app with the preview on: the page, a wrong and a right password, sign-in, onboarding, a saved word. Then off again.
3. The same on lewo.app after the release.
