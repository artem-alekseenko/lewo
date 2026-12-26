# Onboarding

Prefix `ONB`. This module describes the onboarding screen: its external contract, the screen document the backend issues, the negotiation
with the capabilities a client reports, and the fallbacks of a client that cannot show a section. Coverage:
[`001.md`](../../specs/031-current-state-baseline/coverage/001.md) (rows with `SCR` and ADR-0003).

The backend code is in `backend/crates/onboarding` (`domain/screen_document.rs`, `application/negotiate_screen_document.rs`) and is composed
in `backend/crates/api_runtime/src/composition/resolve_onboarding_screen.rs`. The web client renders it from `web/src/features/onboarding`.
The language catalogue shown on the screen is LPR-001; the profile save the screen leads to is described in the language profile module.

## Screens

### Contract

- **ONB-001**: The TypeSpec project `contracts/onboarding` is the only source of the external onboarding contract. Its namespace
  `Lewo.Contracts.AuthenticatedLanguageProfileOnboarding.V1` is mounted at `/api/v1` and has four operations: resolve a screen document,
  read the language profile, submit a profile mutation and ingest an onboarding event. The TypeSpec packages are pinned together at 1.19.0
  in the lockfile of that directory, and the build uses the Node.js version of `.nvmrc`.
- **ONB-002**: OpenAPI 3.1 and JSON Schema files under `contracts/onboarding/generated/` are generated, committed and never edited by hand.
  `scripts/contracts/verify-generated.sh`, run by the CI job, regenerates them from the lockfile and fails on a changed, missing or
  unexpected generated file and on a second clean generation with other paths or bytes. The fixtures under
  `contracts/onboarding/fixtures/v1` validate against the generated schemas.
- **ONB-003**: The contract major is `v1` and the only screen schema the server offers is `1`. An additive optional field or optional
  section is allowed only when an older client can ignore it. A breaking change of the wire, a required component, an action or its meaning
  needs a new major (`/api/v2` and screen schema `2`), migration guidance and consumer fixtures, and the previous major stays served for
  180 days. No second major exists.
- **ONB-004**: The contract carries no web, Android or iOS view type. The client platform is the value `web`, `android` or `ios`; the web
  client is the only client that is built.

### Screen document

- **ONB-005**: An issued screen document states its contract major, document version, schema version, document, operation, onboarding
  session and correlation identifiers, the server-issued `AccountBindingId`, its issue time, its expiry, its operation expiry, its cache
  limit, its presentation locale and text direction, its allowlists, the catalogue snapshot and version, the experiment delivery, from one
  to twelve required sections and, when present, optional sections, extensions, the current profile and the timing anchor.
- **ONB-006**: The document expiry and the operation expiry are separate values. The operation expiry is exactly seven days after issue;
  the expiry is later than the issue time; the cache limit is not before the issue time, not after the expiry and at most 24 hours after
  issue. A document that breaks one of these is not assembled.
- **ONB-007**: The backend decides the section set and order, the component types and variants, the section data and the declarative
  actions. The client decides layout, local form state, focus, keyboard behaviour, error association, rendering of texts, animation,
  navigation and device behaviour.
- **ONB-008**: Component types, variants and actions are closed lists, each in a versioned allowlist of the document. Component types:
  `role_explanation`, `language_role_selector`, `compact_language_profile_selector`, `guided_language_profile_selection_fallback`,
  `language_profile_confirmation`, `language_profile_submission`, `text_notice_fallback`, `native_language_selector_fallback`,
  `learning_language_selector_fallback`, `target_language_selector_fallback`, `profile_summary_fallback`, `submission_fallback`,
  `progress_indicator` and `validation_summary`. Variants: `default`, `guided` and `compact`. Actions: `advance`, `go_back`,
  `confirm_role`, `submit_language_profile` and `exit_onboarding`. A component, variant or action outside the allowlists of its document,
  and an action type a component does not accept, is refused when the document is assembled.
- **ONB-009**: A document carries no executable code, script, markup, CSS, URL, platform view class, unrestricted navigation or client
  command, no token, raw external identity or `ProductUserId`. A value such as `javascript:`, `open_url` or `<script` never parses as an
  action. An extension holds only an allowlisted component type, version and variant and bounded text.
- **ONB-010**: The account binding of a document is the binding resolved by the server for the authenticated user (IDA-017). When the
  current profile is included, its binding must equal the document binding; a different one fails the assembly without disclosing either
  value, and no document is issued.
- **ONB-011**: A serialized document larger than 256 KiB, the default of `LEWO_HTTP_SCREEN_DOCUMENT_MAX_BYTES`, is not issued and returns
  `input_limit_exceeded`; a document at or under the limit is issued.
- **ONB-012**: Resolving a screen uses an operation identifier generated by the client. An exact retry with the same capabilities returns
  the stored logical document; a retry with other capabilities returns `operation_identifier_reused`.

### Capabilities and negotiation

- **ONB-013**: A client reports its contract major, platform, application version, requested presentation locale, supported screen schema
  versions, component types, variants, actions, extensions and locales.
- **ONB-014**: The backend selects the highest schema version that both sides support. A client without a common schema or with another
  contract major gets HTTP 406 `screen_compatibility_unavailable`.
- **ONB-015**: Every required section has a primary component and a fallback from the same allowlists that a client can support
  independently of the primary. The backend sends the primary when the client supports it and otherwise the fallback; learning-language
  selection uses `language_role_selector` / `guided` with the fallback `learning_language_selector_fallback` / `default`, and the compact
  selector falls back to `guided_language_profile_selection_fallback`, which reuses that learning fallback. A required section whose primary
  and fallback the client both lack returns HTTP 406 `screen_compatibility_unavailable`.
- **ONB-016**: A known optional section is included only when the client supports it. An unknown optional section or extension is skipped
  and the required sections still render.
- **ONB-017**: A 406 compatibility failure returns new document, onboarding session and correlation identifiers so that the client's
  diagnostic event can be verified, and it authorizes no profile mutation and carries no account binding.

### Client fallbacks

- **ONB-018**: When the web client cannot render a required section and no declared fallback can be rendered, or when it receives HTTP
  406, it shows a fixed safe local screen and sends the diagnostic event `safe_fallback_rendered`. It does not execute an unknown,
  non-allowlisted or forbidden action or key, also after it has switched to a declared fallback.

### Interface locale

- **ONB-019**: English is the only interface locale of the onboarding screens. The web client has message catalogues in `en` only,
  reports `en` as its only supported locale and maps every requested host language, `ar` and `he` included, to `en`.
- **ONB-020**: Every issued document has the text direction `ltr`. When a client requests `ar` or `he`, or negotiation would select one of
  them, and the client supports `en`, the document locale is `en`; otherwise the requested locale is kept when the client lists it, and the
  first listed locale is used when it does not. The direction stays a field of the contract, and the direction of each catalogue option is
  LPR-011.
- **ONB-021**: The document carries message identifiers with bounded typed text, integer and number arguments and a bounded NFC fallback
  text; the server fallback texts are English. The client formats plurals and numbers for the presentation locale.
