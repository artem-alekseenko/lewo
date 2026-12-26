# Learning

Prefix `LRN`. This module describes the personal vocabulary of a learner: the vocabulary contract and routes, saved words (learning
units) with their status, the operations that change them, drafts and their completion, the list, detail and deletion of entries,
attribution, audit, the export and deletion contributions, the outbox events read by knowledge, and the web pages of the vocabulary.
Coverage: [`018.md`](../../specs/031-current-state-baseline/coverage/018.md) (the rows on these subjects; the rows on the knowledge
model, import and lookup point to [`knowledge.md`](knowledge.md)) and DM-011 of
[`001.md`](../../specs/031-current-state-baseline/coverage/001.md).

The decisions behind the module stay in [ADR 0001 Vocabulary domain model](../adr/0001-vocabulary-domain-model.md) and
[ADR 0002 Knowledge and learning modules](../adr/0002-knowledge-and-learning-modules.md). Where the code differs from them, the rule below
states the code and points to an entry of [`differences.md`](../../specs/031-current-state-baseline/coverage/differences.md).

The backend code is in `backend/crates/learning`; its tables are in the schema `learning` (`backend/migrations/learning/7001_learning.sql`).
The routes are in `backend/crates/api_runtime/src/http/routes/vocabulary.rs` and the web pages in `web/src/features/vocabulary`. Reviews,
review schedules, probes and skill states, which ADR 0001 names, exist in no table, type, route or page; they are listed under "Not built"
in [`README.md`](README.md).

## Contract and routes

- **LRN-001**: The TypeSpec project `contracts/vocabulary` is the only source of the vocabulary contract. Its namespace
  `Lewo.Contracts.Vocabulary.V1` is mounted at `/api/v1/vocabulary` and has seven operations: look up a form (`POST /lookups`), save an
  entry (`POST /entries`), list entries (`GET /entries`), read one entry (`GET /entries/{entryId}`), confirm a missing sense
  (`POST /entries/{entryId}/selections`), delete an entry (`DELETE /entries/{entryId}`) and list the data sources
  (`GET /data-sources`). The TypeSpec packages are pinned at 1.19.0 in the lockfile of that directory, and the generated OpenAPI and JSON
  Schema files under `contracts/vocabulary/generated/` are checked by `scripts/contracts/verify-generated.sh` like those of the other
  contracts.
- **LRN-002**: The vocabulary routes are mounted only while `LEWO_VOCABULARY_ENABLED` is on; it is off by default. While it is off every
  path under `/api/v1/vocabulary/`, for any method, answers HTTP 404 `not_found`. While it is on the routes are protected requests: they
  need authentication, pass the account policy (POL-022) and are rate-limited (OPS-009). A lookup or a save for a user without a language
  set answers `onboarding_incomplete`.
- **LRN-003**: A refusal answers with the contract error envelope and its declared status: 400 `invalid_input` or `invalid_cursor`, 404
  `not_found`, 409 `operation_conflict`, `language_set_changed`, `knowledge_changed` or `onboarding_incomplete`, 422
  `language_not_in_set`, `no_translations`, `vocabulary_limit_reached` or `language_not_missing`, 429 `rate_limited` with `Retry-After`, and
  503 `temporarily_unavailable` when the database or another module does not answer. A refused request and a failed transaction commit
  nothing. A save or confirm builds its response only after its transaction has committed, by reading the selected senses from
  knowledge, so it can answer `temporarily_unavailable` with its change already stored; a retry with the same operation identifier then
  returns the committed result (LRN-008). An entry
  identifier that is not a UUID answers `not_found`. Every vocabulary response carries `Cache-Control: no-store`.

## Learning units

- **LRN-004**: A learning unit belongs to one product user and holds its identifier, one concept identifier, the identifier and version of
  the language set it was saved under, the typed language, at most one selected sense per language of that set and its creation time in
  server time. Learning refers to knowledge only by these opaque concept and sense identifiers; the crate `learning` depends neither on
  `knowledge` nor on `language_profile`, and the runtime reaches both through their public interfaces. A user has at most one unit per
  concept.
- **LRN-005**: The status of a unit is derived and never stored: `ready` exactly when every language of its language set version has a
  selected sense, otherwise `draft`. Its missing languages are the languages of that version without a selection, in tag order. Every
  selected sense belongs to the unit's concept and to a language of that version. A unit keeps the version it was saved under: the
  runtime role `lewo_learning` cannot update units or selections, so a later change of the language profile does not rewrite it.

## Saving

- **LRN-006**: A save names an operation identifier, the language set version seen by the client, the typed language, a concept and at most
  seven selections, each a language and a sense. After the operation check (LRN-008) it is refused, storing nothing, in this order: with
  `onboarding_incomplete` when the user has no language set; with `language_set_changed` when the current version differs from the named
  one; with `language_not_in_set` when the typed language or a selection language is outside the set; with `no_translations` when no
  selection is in a language other than the typed one; and with `knowledge_changed` when knowledge does not confirm every selected sense as
  a `candidate` sense of the concept in its language. The client may select the preselected sense of a language (KNO-051) or any other
  sense of the same concept in that language.
- **LRN-007**: When the user already has a unit of the concept, the save returns that unit with HTTP 200 and leaves it unchanged in
  storage. Otherwise it is refused with `vocabulary_limit_reached` when the user already has 10,000 units, and else it creates a `ready` or
  `draft` unit (LRN-005) and answers HTTP 201 with the entry. The save response derives status and missing languages from the current
  language set version only when the unit was saved under that version; for a unit saved under an earlier version it reports no missing
  languages and `ready`, while the list and the detail derive them from the unit's own version (LRN-005) and may report `draft` for the
  same unit.

## Operations

- **LRN-008**: Every save, confirm and delete carries a client-generated UUID operation identifier, in the body or, for a delete, in the
  header `Lewo-Operation-Id`; a missing or malformed one is `invalid_input`. The operation is stored per user and identifier with its kind,
  the SHA-256 digest of its payload, its result and an expiry seven days after its creation, in the transaction of the change. A repeat
  with the same identifier before the expiry returns the original result when kind and digest are equal, and is otherwise refused with
  `operation_conflict` without a change. At and after the expiry the stored operation is deleted and the request runs as a new one; no
  other code deletes expired operations.
- **LRN-009**: Every request of a user to the unit store runs in one transaction that first takes an advisory transaction lock of that
  user, so the requests of one user run one after another and concurrent saves cannot pass the limit of LRN-007. The server time of a
  change is the database clock read in that transaction.

## Drafts

- **LRN-010**: The detail of a `draft` unit asks knowledge to complete the missing languages: the sources are asked, by the forms the
  concept already has, for the languages in which the concept has no served sense, and their answers are stored with provenance like a
  lookup (KNO-011 to KNO-013). The detail then offers, per missing language, the `candidate` senses of the concept in that language; a
  source that fails offers nothing. The detail of a `ready` unit asks no source.
- **LRN-011**: A confirm names an operation identifier, a language and a sense. It is refused with `not_found` when the user has no such
  unit, with `language_not_missing` when the language already has a selection or is outside the unit's version, and with
  `knowledge_changed` when the sense is not a `candidate` sense of the unit's concept in that language. Otherwise it adds the selection and
  answers the entry, which is `ready` once no language is missing. No route replaces or removes a selection.
- **LRN-012**: A selected sense that knowledge later withdraws stays selected. The list and the detail show it with the status
  `withdrawn`, and the detail page shows a notice next to it.

## List, detail and deletion

- **LRN-013**: The list holds the user's units newest first, by creation time and then identifier, descending. A page holds `limit`
  entries, from 1 to 50 and 50 when absent; another value is `invalid_input`. `nextCursor`, an opaque hexadecimal position of the last
  entry, is present only when more entries follow, and a malformed cursor is `invalid_cursor`. Entries saved while a user pages do not
  repeat or skip earlier ones. An entry holds its identifier, concept, status, language set version, typed language, each selection with
  its sense, the missing languages and the creation time.
- **LRN-014**: The detail of one unit holds the fields of a list entry and the English gloss, lexical category and subject type of the
  sense selected in the typed language, or of the first selection when that language has none, and the senses offered for the missing
  languages (LRN-010).
- **LRN-015**: The list, detail, confirm and delete read only the units of the requesting user. A unit of another user answers
  `not_found`, exactly like a unit that does not exist.
- **LRN-016**: A delete removes the unit and its selections and answers HTTP 204 without a body. A unit that this user already deleted
  answers 204 again; any other unknown unit answers `not_found`. Knowledge rows stay as KNO-001 states; knowledge drops its references to
  the unit from the deleted event (LRN-019).

## Attribution and data sources

- **LRN-017**: Every sense in a lookup, entry or detail answer carries one attribution per provenance entry: source identifier, source
  name, entry URL, licence identifier, licence URL and change notice. "About the data" (`GET /data-sources`) lists the enabled dictionary
  sources in registry order with their active version label, activation time, licence, licence URL and change notice, followed by the
  frequency sources (KNO-047).

## Audit

- **LRN-018**: Each executed save, confirm and delete writes one record to `learning.learning_audit_records` in its transaction: kind,
  server time, product user, operation identifier and unit identifier; a save that returns an existing unit writes one as well, a repeat
  (LRN-008) writes none. The table has no column for a form, gloss or sense. The audit of import and activation is in KNO-023 and KNO-028.

## Outbox to knowledge

- **LRN-019**: A save that creates a unit appends `LearningUnitCreatedV1` and a delete appends `LearningUnitDeletedV1` to
  `learning.learning_outbox` in its transaction, each with the unit identifier, the selected sense identifiers and the time. A confirm
  that adds a selection appends `LearningUnitSenseConfirmedV1` in its transaction, with the unit identifier, the confirmed sense
  identifier and the time; a repeated or refused confirm appends nothing. No payload holds a user identifier. Knowledge turns these
  events into its sense references (KNO-021). The outbox worker claims one event at a time and never a deleted event while a created or
  confirmed event of the same unit is unprocessed; a failed delivery stays in the outbox and is tried again after 30 seconds, doubling up
  to one hour.

## Export and deletion contributions

- **LRN-020**: The export contribution of a user holds every unit of that user with its selections, newest first. The deletion
  contribution of a user, in one transaction, deletes every unit of that user with a deleted event per unit, deletes the user's
  operations and removes the user from the audit records, which stay. Neither reads or changes a knowledge row (KNO-001), and knowledge
  contributes nothing.

## Web pages

- **LRN-021**: After onboarding the web client shows the vocabulary view only when the language profile is complete and the vocabulary
  routes are mounted: a `GET` on the lookup path that answers 404, a server error or a transport failure keeps the onboarding view. The
  view offers lookup, the list of entries, the detail of an entry with draft completion, deletion and "About the data".
- **LRN-022**: The lookup page offers the languages of the set and gives the input the `lang` and `dir` of the chosen language. Each
  meaning shows the native-language cue and the English gloss as a second line unless the gloss is the cue, with its translations
  preselected; the learner may choose another meaning and, per language, another translation of it before saving. Errors are announced in
  a live region.
- **LRN-023**: Saves, confirms and deletes go into one queue per account in IndexedDB (`lewo-vocabulary-offline`), each with its
  operation identifier, and replay in creation order. A network loss, a cut response, an authentication pause, `rate_limited`,
  `temporarily_unavailable` or a server error status without a contract error body keeps the operation with the same identifier and
  retries it after 2 seconds, doubling up to 10 minutes; an operation still queued 7 days after it was queued, in estimated server time, is dropped and reported.
  `language_set_changed` and `knowledge_changed` return the item to the lookup with a notice, a delete answered with `not_found` counts as
  done, and any other refusal drops the operation and continues. The queue holds no bearer token and is kept per account binding: a
  sign-out or account switch closes the vocabulary session of the account, after which it acquires no token, so a replay that
  needs a token fails like an authentication pause and stays, with its identifier, in the queue of its own account until that queue is
  deleted. A request that was already sent may still finish; a replay that ends after its queue was deleted writes nothing back. A
  sign-out asked for by the person deletes every vocabulary queue in this browser, also when the vocabulary was never shown, and a failed
  deletion does not stop or delay the sign-out. Opening the vocabulary deletes the queues of all other accounts before the save service starts, and a failed deletion
  still opens it. A session that ends in any other way deletes nothing, so the queue replays when the same account opens the list again.
  The list shows queued saves as being saved and replays the queue when it opens.
- **LRN-024**: Every page that shows dictionary text shows its attribution. The list shows the learning-language form first, its
  translations and date, offers a retry after a failed load and restarts from the first page after `invalid_cursor`. An entry is deleted
  only after a focused confirmation that can be cancelled. The detail of a draft names its missing languages with the offered senses.
  "About the data" lists the returned sources with version, licence link and change notice.
