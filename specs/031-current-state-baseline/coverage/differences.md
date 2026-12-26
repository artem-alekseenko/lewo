# Differences between old text and code

Each entry records a disagreement between an old specification and the code found while writing a module. The module states the code
behaviour and points here; the entry does not choose. The owner answered all entries on 2026-12-26.

## D-001 Unknown `kid` after the scheduled certificate refresh

- **Old text**: `specs/001-language-profile-onboarding/adrs/0004-firebase-authentication-trust-boundary.md`, section on signing
  certificates: "It uses only a fresh set. An unknown `kid` while the set is fresh is invalid and does not trigger a refresh storm. If
  the set expires and a bounded refresh fails, protected requests fail closed with provider-neutral `authentication_unavailable`."
- **Code**: `backend/crates/identity_access/src/infrastructure/firebase/certificate_cache.rs` gives each set a scheduled refresh time
  before its hard expiry. Before that time an unknown `kid` is `invalid_token` without a request. From that time on, until hard expiry, a
  request starts a single-flight refresh; when it fails, a known `kid` stays usable and an unknown `kid` is `Unavailable`, mapped to HTTP
  503 `authentication_unavailable`, with further attempts suppressed for 60 seconds. Tests in
  `backend/crates/lewo_tests/tests/auth_jwt_trust_matrix.rs`: `auth_known_kid_at_refresh_boundary_survives_failed_proactive_refresh`,
  `auth_unknown_kid_at_refresh_boundary_with_failed_refresh_is_unavailable`,
  `auth_failed_unknown_kid_refresh_maps_to_authentication_unavailable` (3,240 seconds into a 3,600-second lifetime).
- **Module**: IDA-005 in `docs/specification/identity-and-access.md` describes the code behaviour.
- **Proposal**: keep the code behaviour. Between the scheduled refresh and hard expiry the set may be about to be replaced, so an unknown
  `kid` may be a new valid key; answering `authentication_unavailable` avoids rejecting a valid credential as invalid, and the 60-second
  suppression prevents a refresh storm. IDA-005 then stays as written and the ADR-0004 row becomes `replaced`.
- **Owner answer**: agreed on 2026-12-26, the code stays.

## D-002 Expired screen document before a mutation

- **Old text**: `specs/001-language-profile-onboarding/spec.md` FR-OFF-007: "Expired or incompatible screen data MUST NOT start a new
  mutation. The `ScreenDocument` cache lifetime (**24 hours**) and the operation validity and replay lifetime (**7 days**) are separate
  CL-002 decisions."; FR-OFF-008: "Server-issued time MUST decide screen and operation expiry."; FM-OFF-004: "Screen cache is expired or
  incompatible | Do not start a mutation".
- **Code**: incompatible data is refused (`web/tests/component/screen_fallbacks.test.ts::does not execute forbidden actions when both
  primary and declared fallback are incompatible (FM-SCR-003)`). The document expiry is not checked: the client builds the mutation from
  the open document without reading its expiry (`web/src/features/onboarding/application/onboarding_controller.ts`,
  `pendingMutationRequestFromState`), and the server checks only the operation expiry
  (`backend/crates/language_profile/src/application/mutate_language_profile.rs`;
  `backend/crates/lewo_tests/tests/operation_replay.rs::operation_replay_expiry_boundary_rejects_at_and_after_cutoff`).
- **Module**: WEB-002 in `docs/specification/web-client.md`; listed under "Not built" in `docs/specification/README.md`.
- **Proposal**: keep the code. The server-checked seven-day operation expiry (LPR-018), the observed-version conflict (LPR-014) and the
  server validation of the catalogue options protect the profile; the 24-hour document limit then stops being a barrier for mutations, the
  Not built item is removed and the rows FR-OFF-007, FR-OFF-008 and FM-OFF-004 stay `replaced`.
- **Owner answer**: agreed on 2026-12-26, the code stays.

## D-003 Locale of documents after the first save

- **Old text**: `specs/001-language-profile-onboarding/spec.md` FR-A11Y-009: "Later documents MUST use the accepted learning language."
- **Code**: English is the only interface locale; a document after the first save is issued in `en`, left to right
  (`backend/crates/api_runtime/src/composition/resolve_onboarding_screen.rs::requested_ar_or_he_with_en_support_issues_an_english_left_to_right_screen`,
  `web/src/shared/i18n/catalogs.ts`).
- **Module**: WEB-019 in `docs/specification/web-client.md`, ONB-019 and ONB-020 in `docs/specification/onboarding.md`.
- **Proposal**: keep the code. The interface has one locale by the decision recorded for feature 031 (no Arabic or Hebrew interface), so the
  learning language cannot select the interface locale; FR-A11Y-009 stays `replaced` by ONB-019 and ONB-020.
- **Owner answer**: agreed on 2026-12-26, the code stays.

## D-004 Stored screen document after a reload

- **Old text**: `specs/001-language-profile-onboarding/spec.md` FR-OFF-001: "A compatible cached `ScreenDocument` and catalogue MAY support
  one onboarding completion during temporary disconnection."; ADR-0005
  (`specs/001-language-profile-onboarding/adrs/0005-bounded-offline-and-experiment-timing.md`), section "Bounded client persistence and
  synchronization": a partition may hold "one compatible `ScreenDocument` and its catalogue snapshot until document expiry".
- **Code**: the document is written to IndexedDB on every online resolution (`onboarding_controller.ts`, `persistResolvedDocument`;
  `web/tests/component/offline_store.test.ts::stores document, catalogue, one pending mutation, timing anchor, and the related exposure`),
  but only the document of the open page is used; after a reload the stored copy is not rendered, and the service worker caches no HTML
  (`web/tests/app/service_worker.test.ts::does not intercept API or HTML fetches; intercepts hashed shell GETs`), so onboarding cannot
  start without a connection.
- **Module**: WEB-002 and WEB-011 in `docs/specification/web-client.md`; listed under "Not built" in `docs/specification/README.md`.
- **Proposal**: keep the code. FR-OFF-001 is optional and the open page already covers a temporary disconnection; the Not built item stays
  as possible later work and FR-OFF-001 stays `replaced`.
- **Owner answer**: agreed on 2026-12-26, the code stays.

## D-005 Content Security Policy

- **Old text**: ADR-0005 (`specs/001-language-profile-onboarding/adrs/0005-bounded-offline-and-experiment-timing.md`), risks: "**XSS
  reads local profile choices**: no remote/executable screen content, strict CSP, dependency pinning/scanning, short bounded cache, minimum
  fields, and terminal purging."
- **Code**: no response of `api_runtime` sets a `Content-Security-Policy` header; no source under `backend/crates` names it.
- **Module**: WEB-011 in `docs/specification/web-client.md`; listed under "Not built" in `docs/specification/README.md`.
- **Proposal**: build it. Add a strict CSP header for the same-origin web application in a follow-up feature, because IndexedDB holds the
  learner's profile choices; until then the item stays under Not built.
- **Owner answer**: agreed on 2026-12-26, built in a separate follow-up feature.

## D-006 Queued exposure and independent mutation on reconnection

- **Old text**: `specs/001-language-profile-onboarding/spec.md` FR-OFF-009: "Analytics delay or failure MUST NOT block or roll back a
  valid mutation. A valid mutation MAY complete while exposure submission is delayed or fails."; FR-OFF-010: "A delayed exposure MUST
  remain queued for the approved bounded retry policy (**10 attempts within 7 days** per CL-002)."; FM-OFF-006: "Complete the mutation
  independently and keep the exposure queued under the approved bound"; ADR-0005: "a durable profile outbox ensure the save is not rolled
  back".
- **Code**: the composed client (`web/src/features/onboarding/interface/compose_guided_onboarding.ts`) sends the exposure once, directly,
  when the gated screen is rendered and drops it when the send fails (`onboarding_controller.ts`, `emitGatedExperimentVariantRendered`).
  The only implementation of `putEvent` is in `web/src/features/onboarding/infrastructure/offline_store.ts` and no production code calls
  it. For an already queued exposure, `web/src/features/onboarding/application/reconnect.ts` (`synchronizeReconnect`) awaits the exposure
  request before it sends the mutation, and the request has no timeout (`web/src/shared/contracts/api_client.ts`). The reconnect tests seed
  the queue by hand and simulate an immediate failure (`web/tests/offline/reconnect_ordering.test.ts::does not roll back an accepted
  mutation when delayed exposure later succeeds (FM-OFF-006)`, `web/tests/component/reconnect.test.ts::completes a valid mutation when
  exposure ingestion is unavailable (AC-US4-005)`).
- **Module**: WEB-008 and WEB-009 in `docs/specification/web-client.md`; two items under "Not built" in `docs/specification/README.md`.
- **Proposal**: keep the code while the layout experiment is a draft and not started (no exposure counts), and before it is started build
  the missing part in a follow-up feature: queue a failed exposure through `putEvent`, and send the mutation without waiting for an
  outstanding exposure request, or bound that wait. FR-OFF-009, FR-OFF-010 and FM-OFF-006 stay `replaced` until then.
- **Owner answer**: agreed on 2026-12-26, before the experiment is started.

## D-007 Version of the IndexedDB wrapper

- **Old text**: ADR-0005 (`specs/001-language-profile-onboarding/adrs/0005-bounded-offline-and-experiment-timing.md`): "The Vue client
  uses `idb` 8.0.3 as a small typed wrapper over IndexedDB."
- **Code**: `web/package.json` pins `idb` 8.0.4.
- **Module**: WEB-003 in `docs/specification/web-client.md`.
- **Proposal**: keep the code. The patch release keeps the API, and the copy of ADR-0005 in `docs/adr` then names 8.0.4.
- **Owner answer**: agreed on 2026-12-26, the code stays.

## D-008 Browser acceptance of the release candidate

- **Old text**: `specs/001-language-profile-onboarding/spec.md` FR-A11Y-011: "Browser acceptance MUST cover the approved support window:
  **latest two stable major releases of Chrome, Edge, Firefox, and Safari**".
- **Code**: the recorded runs in `artifacts/browser/chrome-edge-execution.md` and `artifacts/browser/firefox-execution.md` pass the guided
  flow and fail the compact flow (an integer `experimentVersion` where the client expects a string) and the safe fallback flow (HTTP 200
  instead of 406); no Safari.app run exists
  (`web/tests/app/browser_matrix_gate.test.ts::verifies the available Chrome, Edge, and Firefox execution records against the RC digest`).
- **Module**: WEB-020 in `docs/specification/web-client.md`; listed under "Not built" in `docs/specification/README.md`.
- **Proposal**: keep the support window and the gate. Fix the compact document type and the safe fallback scenario in a follow-up feature
  and record new runs, including Safari.app, before the compact flow or the experiment is started; until then the item stays under Not
  built.
- **Owner answer**: agreed on 2026-12-26, before the experiment is started.

## D-009 Knowledge source enabled without configuration

- **Old text**: `docs/adr/0003-storage-first-acquisition-and-provenance.md` section 1: "Configuration lists the enabled sources and their
  order. A source is disabled by default."
- **Code**: when `LEWO_KNOWLEDGE_SOURCES` is unset, the registry enables `wiktionary-en-wiktextract`
  (`backend/crates/knowledge/src/application/registry.rs`, `DEFAULT_KNOWLEDGE_SOURCES`;
  `backend/crates/knowledge/src/application/registry.rs::unset_value_yields_default_list`). Exposure is gated by `vocabulary.enabled`,
  which is off by default.
- **Module**: KNO-007 in `docs/specification/knowledge.md`.
- **Proposal**: keep the code. The only source reads a local snapshot that the operator imports and activates, and the feature flag already
  keeps the dictionary off until then; a new source would still need its own entry in the list. The ADR row then becomes `replaced`.
- **Owner answer**: agreed on 2026-12-26, the code stays.

## D-010 Retention of the quota ledger

- **Old text**: `docs/adr/0003-storage-first-acquisition-and-provenance.md` section 7, layer L1q: "Current and previous period. Older
  periods are aggregated into cost metrics and deleted."
- **Code**: no code deletes or aggregates rows of `knowledge.source_quota_ledger`, and the runtime role `lewo_knowledge` has no `DELETE`
  grant on it (`backend/migrations/knowledge/6001_knowledge.sql`). The only source declares no quota, so the ledger stays empty.
- **Module**: listed under "Not built" in `docs/specification/README.md`; KNO-009 and KNO-010 describe the ledger as built.
- **Proposal**: keep the rule of the ADR and build the cleanup in the feature that adds the first source with a quota; until then the item
  stays under Not built.
- **Owner answer**: agreed on 2026-12-26, with the first source that has a quota.

## D-011 Outcome of a lookup after a failed source

- **Old text**: `specs/018-vocabulary-core/spec.md` FM-010: "Source adapter error or timeout of 2 s | Skip the source; record the outcome |
  Nothing partial is stored from that source | Next lookup retries | Partial result, with missing languages marked".
- **Code**: a failed or timed-out source marks the lookup as failed; a result that then does not cover every requested language has the
  outcome `source_unavailable`, not `partial`, while its meanings still list the missing languages
  (`backend/crates/knowledge/src/application/lookup.rs`, `outcome`;
  `backend/crates/knowledge/src/application/lookup.rs::failed_source_beside_an_empty_answer_is_source_unavailable`).
- **Module**: KNO-013 in `docs/specification/knowledge.md`.
- **Proposal**: keep the code. `source_unavailable` tells the client that the missing languages may exist at the source, which is also the
  outcome of FM-008 for a source without an active version; the FM-010 row then stays `replaced`.
- **Owner answer**: agreed on 2026-12-26, the code stays.

## D-012 Sense reference of a confirmed selection

- **Old text**: `specs/018-vocabulary-core/spec.md` FR-021: the `learning` module MUST "publish unit-created and unit-deleted outbox events
  that `knowledge` consumes for reference counts (ADR 0002, ADR 0003 section 8)"; ADR 0003 section 8 keeps a withdrawn record while a
  learning unit refers to it.
- **Code**: only a save that creates a unit and a delete append an event (`backend/crates/learning/src/application/save_entry.rs`,
  `create`; `backend/crates/learning/src/application/delete_entry.rs`). A confirm adds a selection without an event
  (`backend/crates/learning/src/application/confirm_sense.rs`), and knowledge inserts references only from created events
  (`backend/crates/knowledge/src/infrastructure/reference_store.rs`). A sense added by a confirm therefore has no reference; when a later
  activation withdraws it, the next activation may delete it while the unit still selects it, and the entry then fails to load with
  `temporarily_unavailable`.
- **Module**: LRN-019 in `docs/specification/learning.md`; KNO-021 in `docs/specification/knowledge.md` states the rule of the ADR.
- **Proposal**: change the code so that a confirm appends an event that adds the reference of the confirmed sense, as the ADR requires;
  LRN-019 then drops its second sentence and the FR-021 row stays `replaced` only for the module boundary.
- **Owner answer**: agreed on 2026-12-26, fixed in a separate follow-up feature.

## D-013 Queue of an account after sign-out or account switch

- **Old text**: `specs/018-vocabulary-core/spec.md`, Offline Behavior, Cache and Expiration: "Cached list pages, the last lookup result
  and queued operations are scoped to the account binding. They are purged on sign-out or account switch and expire after 7 days."
- **Code**: the queue is keyed by account binding in IndexedDB (`web/src/features/vocabulary/application/save_entry.ts`). On sign-out or
  account switch `VocabularyGate` unmounts and only closes the account session, which then acquires no token
  (`web/src/features/vocabulary/interface/VocabularyGate.vue`, `onBeforeUnmount`;
  `web/src/features/vocabulary/application/account_session.ts`). The queue of that account stays stored and replays when the same account
  opens the list again. `purge()` of the save service is called by no client code; only
  `web/tests/component/vocabulary_save_entry.test.ts::purges only this account's queue` calls it
  (`web/tests/component/vocabulary_account_session.test.ts::closes the vocabulary session when AccountGate signs the account out`).
- **Module**: LRN-023 in `docs/specification/learning.md`; the purge is listed under "Not built" in `docs/specification/README.md`.
- **Proposal**: call `purge()` on sign-out, as the old text requires, so that no queued operation of an account remains on a shared
  device; keep the queue on an account switch only if the owner prefers that saves made offline survive a switch.
- **Owner answer**: agreed on 2026-12-26: the queue is purged on sign-out, in a separate follow-up feature.

## D-014 Time of the privilege check of an activation

- **Old text**: `specs/021-lexical-frequency-fixes/spec.md` FM-001 and `specs/022-lexical-frequency-storage/spec.md` FM-003: "Activation
  stops before its transaction".
- **Code**: the check runs inside the transaction, before any change. A refusal rolls back and the version stays `imported`
  (`backend/crates/lewo_tests/tests/knowledge_activation_statistics.rs::knowledge_activation_statistics_activation_refuses_missing_maintain`).
- **Module**: KNO-028 in `docs/specification/knowledge.md`.
- **Proposal**: keep the code. The result is the same.
- **Owner answer**: agreed on 2026-12-26, the code stays.

## D-015 Completion exactly at the end of the outcome window

- **Old text**: `specs/001-language-profile-onboarding/spec.md` FR-EXP-017: the outcome window lasts 24 hours.
- **Code**: the domain rule excludes the end of the window
  (`backend/crates/onboarding/src/application/derive_experiment_outcomes.rs`), and the query of the daily analysis includes it
  (`backend/crates/onboarding/src/infrastructure/repositories/analysis_facts_adapter.rs`).
- **Module**: ONB-035 in `docs/specification/onboarding.md`.
- **Proposal**: change the query to exclude the end before the experiment is started. Nothing is affected while it is a draft.
- **Owner answer**: agreed on 2026-12-26, before the experiment is started.
