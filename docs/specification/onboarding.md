# Onboarding

Prefix `ONB`. This module describes the onboarding screen: its external contract, the screen document the backend issues, the negotiation
with the capabilities a client reports, the fallbacks of a client that cannot show a section, the layout experiment and the onboarding
events. Coverage: [`001.md`](../../specs/031-current-state-baseline/coverage/001.md) (rows with `SCR`, `EXP`, DM-010, DM-012 and
ADR-0003).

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
- **ONB-004**: The contract carries no web, Android or iOS view type. The client platform is the value `web`, `android` or `ios`;
  WEB-001 states which client is built.

### Screen document

- **ONB-005**: An issued screen document states its contract major, document version, schema version, document, operation, onboarding
  session and correlation identifiers, the server-issued `AccountBindingId`, its issue time, its expiry, its operation expiry, its cache
  limit, its presentation locale and text direction, its allowlists, the catalogue snapshot and version, the experiment delivery, from one
  to twelve required sections and, when present, optional sections, extensions, the current profile and the timing anchor.
- **ONB-006**: The document expiry and the operation expiry are separate values. The operation expiry is the seven-day deadline of
  LPR-018; the expiry is later than the issue time; the cache limit is not before the issue time, not after the expiry and at most 24
  hours after issue. A document that breaks one of these is not assembled.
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
  the stored logical document as long as the server can reproduce it; when the current catalogue no longer matches the issued document, the
  retry returns a conflict. A retry with other capabilities returns `operation_identifier_reused`.

### Capabilities and negotiation

- **ONB-013**: A client reports its contract major, platform, application version, requested presentation locale, supported screen schema
  versions, component types, variants, actions, extensions and locales.
- **ONB-014**: The backend selects the highest schema version that both sides support. A client without a common schema or with another
  contract major gets HTTP 406 `screen_compatibility_unavailable`.
- **ONB-015**: Every required section has a primary component and a fallback from the same allowlists that a client can support
  independently of the primary. The document carries both; the primary is used when the client supports it and otherwise the fallback.
  Learning-language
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
  text; the server fallback texts of the interface are English, and those of language names are autonyms. The client formats plurals and numbers for the presentation locale.

## Experiments and events

What is built and runs in the `api_runtime` process: the feature and experiment configuration, sticky assignment, the exposure gate of
the web client, signed exposure timing, the event route `POST /api/v1/onboarding/events` with idempotent ingestion, the derivation of
completions and abandonments, the daily analysis worker with its decision rule, and the stop of delivery after a protection regression.
The code is in `backend/crates/onboarding/src/application` (`assign_experiment.rs`, `classify_exposure.rs`, `ingest_onboarding_event.rs`,
`derive_experiment_outcomes.rs`, `decide_experiment.rs`, `stop_experiment_delivery.rs`), the worker in
`backend/crates/api_runtime/src/workers/experiment_analysis_worker.rs` and the tables in `backend/migrations/onboarding/3001_onboarding.sql`.

The seeded experiment is a draft and has not been started (ONB-024). Every onboarding on lewo.app is therefore guided, and no assignment,
counted exposure or compact winner exists. Starting the experiment and the other parts that are not built are listed under "Not built" in
`README.md`.

### Configuration

- **ONB-022**: The feature `language-profile-onboarding-enabled` and the experiment `language-profile-onboarding-layout` are separate rows
  of separate tables. The feature is seeded enabled with the default behaviour `guided`. With the feature disabled, resolving a screen
  returns HTTP 404 `resource_not_found` and creates no screen document, assignment or exposure, whatever the state of the experiment.
- **ONB-023**: The experiment `language-profile-onboarding-layout` version `1` has the variants `guided` and `compact` with the weights
  5000 and 5000 basis points, the assignment rule `layout-v1`, an outcome window of 24 hours and a review window of 90 days. Its status is
  `draft`, `active`, `stopped` or `ended`, and at most one experiment row is `active`.
- **ONB-024**: The migration seeds the experiment with the status `draft` and no start time. No route, command or worker of the product
  moves it to `active`; only tests and `deploy/scripts/migration-rollback-rehearsal.sh` do so on their own databases. While it is not
  `active`, or its row is missing, every user without a profile who passes product access and required consent receives guided onboarding
  without an assignment, audited with the reason `experiment_inactive`. A malformed row gives guided onboarding audited with
  `excluded_by_policy`.
- **ONB-025**: The guided variant selects one role per section: native, learning and target languages each have their own selection
  section before confirmation. The compact variant selects all roles in one `compact_language_profile_selector` section and shows
  validation in place. The web client renders both.

### Assignment

- **ONB-026**: An assignment is created only while the experiment is `active`. Its bucket is the first eight bytes of SHA-256 over the
  length-prefixed `ProductUserId`, experiment identifier, experiment version and assignment rule version, modulo 10000; a bucket below the
  guided weight is `guided`, otherwise `compact`. The assignment is unique by user, experiment and version, and a stored row is reused and
  never recomputed.
- **ONB-027**: Only a user with confirmed adult experiment eligibility can be assigned. An ineligible, unknown or unavailable decision gives
  guided onboarding without an assignment or exposure and does not block onboarding.
- **ONB-028**: A new assignment is stored only if the experiment row is `active` in the same transaction; the insert takes a share lock on
  that row. After a stop has committed, new onboarding is guided and no new assignment row is created.

### Exposure

- **ONB-029**: An assignment, the receipt of a document and its caching are not exposure. The web client sends
  `experiment_variant_rendered` only when the required interactive control of the assigned variant is visible, present in the
  accessibility tree and operable by keyboard; an assigned variant that is not rendered sends nothing.
- **ONB-030**: A counted exposure is unique by user, experiment and version, and a retry returns the stored exposure. A rendered event
  for the other variant, or with a forged, re-encoded or differently bound timing anchor, is `diagnostic_only`.
- **ONB-031**: An assigned document carries a signed timing anchor, and the rendered event carries the elapsed milliseconds since the
  anchor. When the event arrives before the document expiry and the receipt is between 2 seconds before and 30 seconds after
  `anchoredAt + elapsed`, `canonicalExposureAt` is the receipt time. Otherwise `canonicalExposureAt` is `anchoredAt + elapsed` if that
  is before the evidence deadline, at most 2 seconds after the receipt and at most 7 days before it. An invalid or expired anchor, a
  binding mismatch, a clock discontinuity or an out-of-range time is `diagnostic_only` with a bounded reason; `occurredAt` is never the
  canonical time.

### Events

- **ONB-032**: The closed event types are `onboarding_started` (first interactive content operable), `experiment_variant_rendered`
  (ONB-029), `validation_error` (validation prevents progress or save), `onboarding_completed` (accepted first `LanguageSet`),
  `onboarding_exited` (explicit exit after start and before completion), `safe_fallback_rendered` (local fallback operable) and
  `synchronization_failed` (a profile mutation reaches a typed non-success result).
- **ONB-033**: Every event carries `eventId`, `eventType`, `schemaVersion`, `occurredAt`, onboarding session, platform, application
  version, screen document and correlation identifiers; events of an assigned document also carry the experiment and assignment, and
  events of an operation its operation identifier. The server adds `receivedAt` and answers `recorded`, `counted` with
  `canonicalExposureAt`, or `diagnostic_only` with a reason.
- **ONB-034**: An exact retry of an event identifier returns the first result and counts once. The same identifier with another
  canonical payload returns HTTP 409 `event_identifier_reused` and keeps the first result. Product facts count once by session for start
  and exit, by session and document for fallback, by operation and result for synchronization failure and by accepted first
  `LanguageSet` for completion; validation attempts stay distinct.

### Analysis and stop

- **ONB-035**: A counted exposure has one outcome after its 24-hour window from `canonicalExposureAt`: a completion when the first
  accepted `LanguageSet` of the same user, session and document falls inside the window, otherwise one abandonment. The rule excludes the end of
  the window; the daily analysis query counts a completion exactly at the end as completed (D-015).
  An exit gives the reason of the abandonment, never a second count, does not end the window early, and an exit without a counted
  exposure is no outcome.
- **ONB-036**: The analysis worker stores one immutable snapshot per experiment, version and daily cutoff, after all windows are mature and
  the outbox is drained. Its decision is `safety_stopped` after a protection regression, and otherwise `compact_winner` only with at least
  100 counted exposures per variant, a synchronization-failure rate of at most 2 %, a fallback rate of at most 1 %, compact validation and
  abandonment rates at most 3 points above guided, a completion uplift of at least 5 points and a positive lower bound of the
  Newcombe–Wilson 95 % interval; every other case, no counted exposure included, is `inconclusive`.
- **ONB-037**: The database function `onboarding.stop_language_profile_onboarding_experiment_delivery()` moves an `active` experiment to
  `stopped` with the reason `protection_regression` and an audit record in the same transaction, and answers `already_inactive` for any
  other state. The worker calls it for a `safety_stopped` snapshot. Accepted profile data is not changed, and new onboarding is guided.

### Design of the experiment

- **ONB-038**: The hypothesis of `language-profile-onboarding-layout` version `1` is that compact onboarding has a higher primary completion
  than guided onboarding. Primary completion is the number of unique eligible users with a counted exposure who create the associated first
  `LanguageSet` inside the outcome window (ONB-035), divided by the unique eligible users with a counted exposure in that variant. An
  outcome without an associated counted exposure is excluded.
- **ONB-039**: The guardrail metrics are the synchronization-failure rate of users with a counted exposure, the safe-fallback rate of
  assigned render attempts, sessions with repeated validation errors, the rate of diagnostic-only exposures among submitted exposures,
  first `LanguageSet` records without an associated counted exposure, the abandonment rate, and confirmed privacy, consent, security,
  child-safety, payment or accessibility regressions, whose limit is zero. ONB-036 holds the numeric limits.
- **ONB-040**: The target population is authenticated, enabled web users without an active `LanguageSet`, with allowed product access,
  satisfied required consent, confirmed adult experiment eligibility and a client that supports both variants. Denied or unknown access or
  consent, a disabled or deleted user and a mapping conflict block onboarding before assignment. A user without confirmed adult eligibility,
  with an existing profile or with an incompatible client, an internal test identity and automation are excluded from assignment only.
- **ONB-041**: The experiment may start only when the deterministic and A/A fixtures pass, both variants pass the contract, security,
  accessibility, localization and fallback tests, reliable adult eligibility decisions exist, the feature flag is on, and D-006, D-008 and
  D-015 of [differences.md](../../specs/031-current-state-baseline/coverage/differences.md) are fixed. No code checks these conditions.
  It may end as inconclusive; at about 1,000 users in the first year no statistical significance is promised. After the end guided stays
  the default unless a reviewed product decision changes the configuration.
