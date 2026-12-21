# Feature Specification: Vocabulary Core

**Feature Branch**: `018-vocabulary-core`

**Created**: 2026-12-20

**Status**: Draft

**Input**: User description: "Stage 0 final step (decision D8). An adult user types a word or
expression in one language of their LanguageSet. The system finds meanings and translations
into the other languages of the set in a free non-AI dictionary, Storage First, and the user
picks one meaning to create a LearningUnit. No manual entry of meanings or translations."

**Normative sources**:

- Constitution 2.0.0, Principles I, II, V, VI, VII, VIII, IX, X, XIII, XIV, XV.
- ADRs: [0001](../../docs/adr/0001-vocabulary-domain-model.md) (item 6 amended by
  0003), [0002](../../docs/adr/0002-knowledge-and-learning-modules.md),
  [0003](../../docs/adr/0003-storage-first-acquisition-and-provenance.md),
  [0004](../../docs/adr/0004-first-dictionary-source.md).
- [Gap analysis](../../docs/product-gap-analysis.md), decisions D1–D8.
- `specs/001-language-profile-onboarding`: DM-011, CL-001, CL-002.
- `specs/004-registration-account-policy`: adult-only account policy.

## Scope

**In scope**:

- Lookup of a typed word or expression in any one language of the user's current
  `LanguageSet`. Lookup returns candidate meanings with translations into the other
  languages of the set.
- Creation of a personal `LearningUnit` from one chosen meaning.
- A personal vocabulary list, the detail of one entry and deletion of one entry.
- Module `knowledge`:
  - the provider mechanism of ADR 0003: source port, declarations, registry, free-quota
    guard and deterministic combining;
  - storage layers L0–L2 with provenance, retention and revalidation.
- The first source of ADR 0004: an operator import of a pinned English-Wiktionary
  Wiktextract snapshot, filtered to catalogue languages.
- Module `learning` with `LearningUnit`s (layer L3), export and deletion contributions.
- One versioned HTTP contract usable unchanged by web, Android and iOS.
- Licence attribution in the contract and UI, and an "About the data" page.
- A web screen for lookup, choice, list, detail and deletion.

**Out of scope**:

- Manual entry or editing of meanings, translations or forms (D8).
- Review, probes, skill state and scheduling (feature 019).
- AI and LLM of any kind, including Microsoft Translator and an LLM judge (ADR 0004).
- Real online sources such as FreeDictionaryAPI.com. These are a follow-up feature. 018
  builds the mechanism, including the quota guard, and exercises it with test sources.
- Promotion of candidates to `canonical`.
- Usage examples, pronunciation audio and grammar patterns as lookup targets.
- Fuzzy, full-text or autocomplete search, and Redis.
- Groups, sharing (Principle XVI), teachers, parents and children.
- Android and iOS UI. Only their shared contract is delivered.
- Account-deletion orchestration. 018 delivers module contributions in the existing pattern.

## Clarifications

### Session 2026-12-20

- Q: What happens when the dictionary finds a meaning but no translation into one or more
  languages of the set? → A: Save as `Draft` with the missing languages marked. When a
  later source version supplies the `Sense`, the user confirms it and the entry becomes
  `Ready`. An entry with no translation besides the typed language is rejected.
- Q: In which language is the meaning description shown when the user chooses a meaning?
  → A: The translation into the user's native language from the same `Concept` is the main
  cue. The English source gloss is a second line marked `lang="en"`.
- Q: Who chooses the translation when a language has several for one meaning? → A: The
  system preselects the first by support count, then source order. The user may change it
  before saving.
- Q: How is the dictionary enabled on lewo.app after release? → A: Flag
  `vocabulary.enabled` defaults to off. After release the operator, with separate
  approval, imports and activates the snapshot, then turns the flag on.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Look up a word and add one meaning (Priority: P1)

An adult user who completed onboarding opens the vocabulary screen. They choose one language
of their `LanguageSet`, which defaults to the learning language, and type a word or
expression. The system shows the meanings it found. Each meaning has a short gloss, a part of
speech and its translations into every other language of the set. Every result shows where
it came from. The user chooses one meaning. If a language has several translations, the
first by support count is preselected, and the user may pick another. The user saves.
The entry appears in the personal vocabulary.

**Why this priority**: It is the smallest slice that creates product value. It exercises the
whole model: a shared `Concept`, `Sense`s per language, provenance and a personal
`LearningUnit`.

**Independent Test**: Import the versioned test snapshot fixture. Use a seeded account whose
`LanguageSet` is Russian native, English learning and French target. Look up "dog" in English,
choose the animal meaning and save. Observe one entry with three languages through the HTTP
contract and the web screen, with Wiktionary attribution.

**Acceptance Scenarios**:

1. **Given** a user with a current `LanguageSet` of N distinct languages and a word the
   source knows in all N, **When** they look it up, **Then** each returned meaning lists
   translations for all other N−1 languages with source attribution.
2. **Given** the lookup result, **When** the user chooses a meaning and saves, **Then**
   one `LearningUnit` in status `Ready` refers to that meaning's `Concept` and selects
   exactly one `Sense` per language.
3. **Given** a word typed in a non-English language, for example Russian "собака", **When**
   the user looks it up, **Then** meanings are found through the source's translation
   tables. Each meaning's translations into the other languages come from the same shared
   `Concept`.
4. **Given** the same save is retried with the same operation identifier, **When** the
   server receives it again, **Then** no second entry is created and the original result
   is returned.
5. **Given** a user without a completed `LanguageSet`, **When** they open the screen or
   call any vocabulary operation, **Then** they are directed to finish onboarding and
   nothing is stored.

**Measurable Acceptance Criteria**:

- **AC-US1-001**: The lookup fixture matrix covers every catalogue language as input, sets of
  2 to 7 languages, LTR and RTL, and word and expression. For 100% of cases where the
  snapshot fixture holds translations for every language, the user can create exactly one
  `Ready` unit. The unit's languages equal the `LanguageSet` languages at creation time.
- **AC-US1-002**: 100 retries of one operation identifier with an identical payload produce
  exactly one entry. A retry with a different payload is rejected as `operation_conflict`.
- **AC-US1-003**: Every lookup and entry response that carries dictionary-derived text
  carries attribution: source name, entry URL, licence identifier and licence URL.

---

### User Story 2 - Reuse shared knowledge (Priority: P1)

A second user looks up a word that someone already looked up. The answer comes from LEWO's
shared knowledge base without reading the source snapshot again. A user with a different
`LanguageSet` gets the stored languages immediately. Only the languages missing from the
knowledge base are fetched from the source.

**Why this priority**: Storage First (Principle XV) and shared knowledge (D7) are explicit
owner decisions and the reason for the knowledge module.

**Independent Test**: Use an instrumented test source that counts calls. Look up the same
word for two users with overlapping language sets. Verify the call counts and that the
stored rows are reused.

**Acceptance Scenarios**:

1. **Given** user A looked up "dog" with languages {en, ru, fr}, **When** user B looks up
   "dog" with {en, ru, fr}, **Then** the source is not called. B receives the same
   `Concept` and `Sense` identifiers as A.
2. **Given** the same state, **When** user C looks up "dog" with {en, ru, it}, **Then**
   the source is asked only for `it`. The stored `en` and `ru` records are reused.
3. **Given** a lookup record shows that the current source version has no data for
   (form, language), **When** the same lookup repeats within the 60-day record retention,
   **Then** the source is not called again.

**Measurable Acceptance Criteria**:

- **AC-US2-001**: In the reuse fixture of 50 forms × 3 language sets, the number of source
  calls equals the number of distinct (form, missing-language) pairs. There are 0
  repeated calls for data already stored.
- **AC-US2-002**: Two concurrent lookups of the same key produce one stored result and
  identical identifiers in both responses (100 of 100 parallel runs).

---

### User Story 3 - See and manage my vocabulary (Priority: P2)

The user sees their entries newest first. Each entry shows the form in the learning language,
its translations and the creation date. Opening an entry shows its gloss, part of speech,
every language with attribution, and its status. The user can delete an entry.

**Why this priority**: A user must see what they saved; feature 019 will review this list.

**Independent Test**: Seed 120 entries for one user and 5 for another. Page through the
first user's list, delete one entry and confirm ordering, completeness and isolation.

**Acceptance Scenarios**:

1. **Given** a user with entries, **When** they open the list, **Then** they see only their
   entries, newest first, in pages of at most 50.
2. **Given** an entry, **When** its owner deletes it with a new operation identifier,
   **Then** it disappears from list and detail. Retries of the same operation return the
   same success. No shared knowledge record changes.
3. **Given** another user's entry identifier, **When** a user requests or deletes it,
   **Then** the result equals that of a non-existent entry.

**Measurable Acceptance Criteria**:

- **AC-US3-001**: Paging through 120 entries returns each entry exactly once, newest
  first, including when 10 entries are added between page requests.
- **AC-US3-002**: Deleting an entry leaves the knowledge-base digest unchanged.

---

### User Story 4 - Incomplete translations (Priority: P2)

The source lacks a translation into one or more languages of the user's set. This happens
most often for Hebrew or for rare words. The lookup shows the meaning with the missing
languages marked. The user may still add it. The entry is saved as `Draft`, which means
incomplete, and the list marks which languages are missing. When a later source version
supplies the missing `Sense`, the entry can be completed.

**Why this priority**: The source cannot guarantee full coverage. The Ready invariant of
Principle I must not be weakened, and the user must not lose the word.

**Independent Test**: Use a snapshot fixture where "dog" lacks `he`. Look up and add with set
{en, ru, he}. Observe a `Draft` entry that lists `he` as missing. Then activate a fixture
version that adds `he` and observe completion per FR-019.

**Acceptance Scenarios**:

1. **Given** a meaning without a translation for language L of the set, **When** the user
   adds it, **Then** a `Draft` `LearningUnit` is stored with `Sense`s for the other
   languages. It is never `Ready` while L lacks a `Sense`.
2. **Given** a meaning with translations for only the typed language, **When** the user
   tries to add it, **Then** the add is rejected with `no_translations`. At least one
   other language is required.
3. **Given** a `Draft` entry, **When** a newly activated source version supplies a `Sense`
   of the same `Concept` for L, **Then** the entry offers that `Sense`. The entry becomes
   `Ready` after the user confirms it (FR-019).

**Measurable Acceptance Criteria**:

- **AC-US4-001**: In 100% of fixture cases, `Ready` holds exactly when every language of
  the unit's `LanguageSet` version has one selected `Sense`.

---

### User Story 5 - Operate the dictionary source (Priority: P2)

An operator imports a pinned Wiktextract snapshot file with one command, checks a dry-run
report and activates the new version. Activation revalidates stored knowledge: unchanged
records keep their content, changed records are updated with new provenance, and records the
source no longer confirms become `withdrawn`. The previous snapshot is deleted 5 days later.

**Why this priority**: Without the import there is no data. Revalidation is the removal rule
that Principle XV requires.

**Independent Test**: Import fixture version 1, perform lookups, then import and activate
fixture version 2 with one changed, one removed and one added entry. Verify the
revalidation outcome and the 5-day deletion of version 1 under a controlled clock.

**Acceptance Scenarios**:

1. **Given** a snapshot file and its expected SHA-256 digest, **When** the operator runs
   the import, **Then** the file is verified, filtered to catalogue languages and stored
   as an inactive version. A report gives entry and translation counts per language.
2. **Given** a digest mismatch or malformed input, **When** the import runs, **Then** it
   stops. No partial version becomes visible, and the active version is unchanged.
3. **Given** an inactive imported version, **When** the operator activates it, **Then**
   revalidation runs as described above. Lookups switch to the new version atomically.

**Measurable Acceptance Criteria**:

- **AC-US5-001**: After activating fixture version 2, 100% of stored records match the
  expected outcome: unchanged, updated, withdrawn or newly available.
- **AC-US5-002**: A failed import leaves the active version and every knowledge-base
  record byte-identical.

---

### User Story 6 - Know where the data comes from (Priority: P3)

Any user can open "About the data". It lists every enabled source with its name, version,
licence and the statement that the text was extracted and normalized from the source.

**Why this priority**: CC BY-SA 4.0 obligations (ADR 0004) and trust.

**Independent Test**: Open the page on web and fetch its contract resource. Compare it with
the source registry.

**Acceptance Scenarios**:

1. **Given** an enabled source, **When** a user opens "About the data", **Then** it shows
   the source name, active version date, licence name with link and the change notice.

**Measurable Acceptance Criteria**:

- **AC-US6-001**: The page lists exactly the enabled sources with their active versions.

---

### Edge Cases

- **Normalized-form equality.** Forms that differ only in Unicode composition, or in case
  for languages with case, are the same lookup key under normalization rule version
  `lexeme-normalization/1`. The displayed form keeps the source spelling.
- **Script variants.**
  - `sr-Cyrl` and `sr-Latn` match through deterministic transliteration for lookup only.
    The `Sense` shown for a set uses the script of the user's catalogue option.
  - `zh-Hans` and `zh-Hant` use the source's simplified or traditional form tag.
  - `pt-BR` and `pt-PT` use the source's regional label when present. Otherwise both
    variants receive the unlabelled form.
- **Homographs.** Different lexical categories are different `Lexeme`s and are shown as
  separate meanings.
- **Duplicate entry.** If the user already has an entry with the same `Concept`, adding it
  again returns the existing entry instead of a duplicate.
- **`LanguageSet` changes after entries exist.** Entries keep their creation-time version
  (001 DM-011). New lookups use the new set.
- **Withdrawn `Sense`.** An entry that refers to a `Sense` that became `withdrawn` keeps it
  and shows a notice. New lookups no longer return it.
- **Unknown form.** The lookup returns `not_found` with no meanings. Only the L1 record
  is stored.
- **Policy-denied account mid-session.** Every vocabulary request is refused exactly like
  other product requests (004).

## Requirements *(mandatory)*

### Functional Requirements

**Lookup and entry**

- **FR-001**: The system MUST let an authenticated, policy-eligible adult with a completed
  `LanguageSet` look up a form in one language of that set. The form is NFC-normalized and
  trimmed. It has 1 to 100 Unicode scalar values and no control characters.
- **FR-002**: Lookup MUST return at most 20 meanings. Meanings that miss fewer languages of
  the set come first, then those with a native-language translation, then by support count
  and source order, which keeps the order of the dictionary (corrected 2026-12-21). Each meaning carries:
  - a `ConceptId`;
  - the typed language's `Sense` with gloss and lexical category;
  - a display cue: the native-language translation when the native language is not the
    typed language, otherwise the English gloss. The English gloss is a second
    line unless it is the cue;
  - for each other language of the set, zero or more translation `Sense`s, with the
    missing languages listed;
  - attribution for every dictionary-derived text.

  When no meaning of the typed form has a native-language translation, and a local source
  marks the form as an inflection, lookup MUST return the meanings of its base word
  instead, if they serve the user better (`things` gives `thing`, `is` gives `be`).
  The page MUST name the base word next to the typed form. A saved entry then belongs to
  the base word. (Owner decisions, 2026-12-21.)
- **FR-003**: Lookup MUST follow ADR 0003 section 3:
  - read the knowledge base first;
  - call sources only for missing languages;
  - store the combined result with provenance in one transaction before responding;
  - never return raw source data.
- **FR-004**: Within each language, lookup MUST mark one translation as preselected: the
  first by support count, then source order. Saving an entry MUST take a `ConceptId` and
  one selected `SenseId` per language that has one, either the preselected one or another
  of the same `Concept` chosen by the user. Every `Sense` MUST refer to that `Concept`. The system MUST
  verify that these are currently served records.
- **FR-005**: A saved entry MUST record the creation-time `LanguageSet` id and version.
  It MUST be `Ready` exactly when every language of that version has a selected `Sense`,
  and `Draft` otherwise. An entry with no `Sense` other than the typed language MUST be
  rejected with `no_translations`.
- **FR-006**: Every mutation MUST carry a client-generated operation identifier (UUID). A
  retry with the same identifier and payload within 7 days (CL-002) MUST return the
  original result. The same identifier with a different payload MUST be rejected as
  `operation_conflict`.
- **FR-007**: The system MUST list a user's entries newest first, with cursor pagination
  of at most 50 per page. It MUST return the detail of one owned entry.
- **FR-008**: The owner MUST be able to delete an entry. Deletion removes the
  `LearningUnit` only. It MUST NOT change any knowledge-base record.
- **FR-009**: A request for another user's entry MUST return the same `not_found` result
  as a request for a non-existent entry.
- **FR-010**: Each user MUST be limited to 10,000 entries. The 10,001st save MUST be
  rejected with `vocabulary_limit_reached`.

**Knowledge base and sources**

- **FR-011**: The `knowledge` module MUST implement:
  - the source port, declarations and registry of ADR 0003 section 1;
  - the quota guard of section 2, with atomic reservation, a safety margin, exhaustion
    on a quota error and no call beyond the free quota;
  - the deterministic combining rules of section 4, with versioned rules and support
    counts.
  Each part MUST be exercised by test sources with declared quotas.
- **FR-012**: The `knowledge` module MUST store dictionary records as `candidate` and serve
  them to every user (ADR 0003 section 5). Records MUST hold no user identifier.
- **FR-013**: Every knowledge-base record MUST carry one provenance entry per confirming
  source with the fields of ADR 0003 section 6.
- **FR-014**: Lookup records (L1) MUST store source, source version, language tag,
  normalized form, requested languages, outcome and server time. They MUST NOT store a
  user identifier. They MUST be deleted 60 days after creation.
- **FR-015**: An operator command MUST import a pinned Wiktextract file:
  - verify its expected SHA-256 digest;
  - parse it as streamed JSON lines;
  - keep only catalogue languages and the fields the mapping needs;
  - store it as an inactive L0 version;
  - print a per-language report.
  A failed import MUST leave no visible partial version.
- **FR-016**: An operator command MUST activate an imported version, revalidate the
  knowledge base per ADR 0003 section 8 and switch lookups atomically. The previous L0
  version MUST be deleted 5 days after activation.
- **FR-017**: The mapping from Wiktextract data MUST be versioned. It maps:
  - English translation-table senses to `Concept`s;
  - glosses and parts of speech to `Sense`s and lexical categories;
  - source language codes and script or region tags to catalogue tags, as in Edge Cases.
  Each stored record MUST record the mapping version.
- **FR-018**: The system MUST NOT make any outgoing network call during a lookup in 018.

**Draft entries, attribution and boundaries**

- **FR-019**: When an activated source version supplies a served `Sense` of a `Draft`
  entry's `Concept` for a missing language, the entry detail MUST offer it. The user
  confirms it with an idempotent mutation, and the entry becomes `Ready` when complete.
- **FR-020**: The contract MUST expose a read-only "About the data" resource listing
  enabled sources, active versions, licences and the change notice. The web client MUST
  show it. Every screen that shows dictionary text MUST show attribution next to it.
- **FR-021**: The `learning` module MUST:
  - reference knowledge only by opaque `ConceptId` and `SenseId` values through the
    `knowledge` public interface;
  - read the `LanguageSet` only through the `language_profile` public interface;
  - publish unit-created and unit-deleted outbox events that `knowledge` consumes for
    reference counts (ADR 0002, ADR 0003 section 8).
- **FR-022**: The `learning` module MUST provide export and deletion contributions keyed
  by product user, following the existing module pattern. Deletion removes only the
  user's `LearningUnit`s, operations and audit links, never knowledge-base records. The
  `knowledge` module holds no per-user data and contributes nothing to export.
- **FR-023**: The HTTP surface MUST be defined in TypeSpec under
  `specs/018-vocabulary-core/contracts`. It MUST be emitted with pinned tools and
  verified by the existing contract reproducibility gate.
- **FR-024**: The web client MUST provide lookup, meaning choice, translation choice per
  language, list, detail, deletion, Draft completion and "About the data". Each MUST meet
  the Accessibility and Localization section and be reachable after onboarding.
- **FR-025**: The system MUST record one audit record per accepted mutation (save,
  confirm, delete) and per operator import and activation. Audit records MUST NOT contain
  typed forms.

### Key Entities

**Shared knowledge (module `knowledge`, no user data)**

- **SourceDeclaration**: source id, declaration version, licence, storage permission,
  source kind, languages, privacy class, quota policy, attribution template.
- **SourceVersion (L0)**: source id, version label, file digest, import and activation
  times, status `imported`, `active`, `superseded` or `deleted`, filtered entries.
- **Lexeme**: language tag, normalized form, display form, subject type, lexical category.
- **Concept**: opaque id, status, support count.
- **Sense**: `Lexeme`, `Concept`, gloss, status `candidate` or `withdrawn`, reference
  count.
- **Provenance entry**: record, source id, source version, licence, attribution URL,
  retrieval time, mapping and combining rule versions.
- **Lookup record (L1)**: source version, language tag, normalized form, requested
  languages, outcome, time.
- **Quota ledger entry**: source id, period, used units, reserved units, exhausted flag.

**Personal data (module `learning`)**

- **LearningUnit (L3)**: owner, `ConceptId`, `LanguageSet` id and version, typed
  language, one selected `SenseId` per language, derived status, creation server time.
- **Vocabulary operation**: operation id, owner, payload digest, result, expiry.

## Domain Model Impact *(mandatory)*

**Affected Concepts**: `Lexeme`, `Sense`, `Concept`, `LearningUnit`. `Review`, `Probe`,
`SkillState` and `ReviewSchedule` are N/A here; they belong to feature 019.

**Invariants**:

- **DM-001**: A `Sense` refers to exactly one `Lexeme` and exactly one `Concept`. A
  `Concept` has at most one `Sense` per `Lexeme`.
- **DM-002**: A `LearningUnit` refers to exactly one `Concept`. Every selected `Sense`
  refers to that `Concept`. It selects at most one `Sense` per language of its
  `LanguageSet` version.
- **DM-003**: A `LearningUnit` is `Ready` if and only if every language of its
  `LanguageSet` version has a selected `Sense`; otherwise it is `Draft`. Status is derived
  from the selections, never stored independently.
- **DM-004**: A `LearningUnit` keeps its creation-time `LanguageSet` version (001 DM-011).
- **DM-005**: `Lexeme` identity is (language tag, normalized form, subject type, lexical
  category) under normalization rule `lexeme-normalization/1`. The rule is NFC plus
  case folding for languages with case. Serbian script transliteration applies to lookup
  keys only.
- **DM-006**: Knowledge-base records hold no user identifier. Deleting a user's data never
  deletes or modifies a knowledge-base record.
- **DM-007**: Every served knowledge record has at least one provenance entry from an
  active source version. A record left without one becomes `withdrawn` and is not served
  to new lookups.
- **DM-008**: Combining is deterministic. The same source versions, rule versions and
  input produce the same `Concept`s, `Sense`s and support counts.
- **DM-009**: Transitions use server commit time:
  - save → `Ready` or `Draft`;
  - confirm of a missing `Sense` → `Draft` stays `Draft` or becomes `Ready`;
  - delete → removed;
  - source activation → `candidate` becomes `withdrawn` for unconfirmed records.

**Learning Subject Impact**: `word` and `expression`, as the source classifies them.
`grammar_pattern` exists in the model and contract enum but is never produced in 018.

**LearningUnit Readiness**: One `Concept` and one `Sense` per language of the creation-time
`LanguageSet`. Incomplete coverage yields `Draft` (US4). The Ready invariant is unchanged.

## Failure Modes *(mandatory)*

| ID | Trigger | Required Behavior | Data Integrity | Retry or Fallback | User-Visible Result |
|----|---------|-------------------|----------------|-------------------|---------------------|
| FM-001 | Network loss after save | Server commits once per operation id | No duplicate entry | Client retries the same id with backoff for up to 7 days | Entry shows "saving", then saved |
| FM-002 | `LanguageSet` changed between lookup and save | Reject `language_set_changed` | Nothing stored | Client repeats the lookup for the new set | Lookup refreshed with a notice |
| FM-003 | Selected `Sense` withdrawn between lookup and save | Reject `knowledge_changed` | Nothing stored | Client repeats the lookup | Lookup refreshed with a notice |
| FM-004 | Same operation id, different payload | Reject `operation_conflict` | Original result unchanged | None; client must create a new id | Error, choice kept |
| FM-005 | Rate limit exceeded | Reject `rate_limited` with retry-after | Nothing stored | Client waits for retry-after | "Too many requests, try again shortly" |
| FM-006 | Entry limit reached | Reject `vocabulary_limit_reached` | Nothing stored | None | Message explaining the limit |
| FM-007 | Account policy denied or deleted | Reject like other product requests | Nothing stored | None | Existing account-gate screen |
| FM-008 | No active source version | Lookup answers only from the knowledge base and marks the result `source_unavailable` | No L1 "not found" record is written | Operator activates a version | Meanings already stored, or "dictionary temporarily unavailable" |
| FM-009 | Source quota exhausted or quota reservation refused | Skip the source for this lookup | No call is sent; ledger is consistent | Source is retried after the period resets | Partial result, with missing languages marked |
| FM-010 | Source adapter error or timeout of 2 s | Skip the source; record the outcome | Nothing partial is stored from that source | Next lookup retries | Partial result, with missing languages marked |
| FM-011 | Import digest mismatch or malformed line | Abort the import | Active version and knowledge base unchanged | Operator fixes the input and reruns | Operator report; users unaffected |
| FM-012 | Activation interrupted | Revalidation is one resumable job; lookups use the old version until the switch commits | No mixed version is served | Rerunning the command resumes | Users unaffected |
| FM-013 | Concurrent lookups of one key | Unique key and upsert | One stored result | Losing writer rereads | Same identifiers for both users |
| FM-014 | Database unavailable | Reject `temporarily_unavailable` | No partial commit | Client retries with the same id | Error with a retry action |

## Contract and Compatibility Impact *(mandatory)*

**External Consumers**: A new HTTP API for web, native Android and native iOS clients. No
screen documents, analytics events or asynchronous messages are exposed.

**Canonical Contract Sources**: `specs/018-vocabulary-core/contracts/main.tsp` and
`v1/*.tsp`. Resources:

- lookup;
- entries: create, list, detail, delete and confirm-missing-sense;
- data sources ("About the data").

**Schema and Consumer Versions**: A new major `v1` under `/api/v1/vocabulary/`. No existing
contract changes. The CL-002 previous-major support window of 180 days applies to future
majors.

**Breaking Change Policy**: Within `v1`, only additive fields. Clients MUST ignore unknown
response fields and unknown values of `lexicalCategory` and `outcome`; an unknown
`lexicalCategory` is displayed as "other". A breaking change needs `v2`, migration guidance
and consumer compatibility fixtures.

**Generated Artifacts**: OpenAPI 3 and JSON Schema under `contracts/generated/`, produced by
pinned TypeSpec and verified by `scripts/contracts/verify-generated.sh`.

**Backend Ownership**: Normalization, meaning order, support counts, missing languages,
status, limits, error codes and attribution content.

**Client Ownership**: Layout, input direction per language, the choice interaction, local
pending state, accessibility and navigation.

**Screen Contract Restrictions**: N/A. 018 uses a client-owned screen over a data API, not a
backend-driven screen document.

**Client Capabilities and Fallbacks**: N/A for screen capabilities. Clients send the
contract version header used by existing APIs.

## Offline Behavior *(mandatory)*

**Available Offline**:

- Lookup requires network, because knowledge is on the server.
- Saving a looked-up meaning, confirming a missing `Sense` and deleting an entry may be
  queued offline.
- The list shows the last loaded page and queued changes.

**Operation Identity and Idempotency**: A client-generated UUID per mutation (FR-006).

**Synchronization and Conflicts**:

- Queued operations replay in creation order.
- The list shows queued saves as being saved and replays the queue when it opens and after
  each backoff. A token renewal of the same account does not close the screen (added
  2026-12-21).
- `language_set_changed` and `knowledge_changed` return the item to the lookup with a
  notice.
- `not_found` on delete counts as success.

**Cache and Expiration**:

- Cached list pages, the last lookup result and queued operations are scoped to the
  account binding.
- They are purged on sign-out or account switch and expire after 7 days.
- No bearer token is stored.
- A cached lookup is stale after 24 hours and is refreshed before a save.

**Time Source**: Creation time, list order and every retention deadline use server time.

## Security, Privacy, and Child Safety *(mandatory)*

**Authentication and Authorization**:

- Product users have the Firebase-verified principal and policy eligibility of the
  existing product APIs. Every user operation is scoped to the caller's `ProductUserId`.
- Import and activation are operator commands inside the application image. They are not
  HTTP routes.
- The `knowledge` database role cannot read `learning` and the reverse; each module has
  its own role.

**Ownership and Input Validation**:

- Ownership is checked on every read and mutation.
- FR-001 limits apply. A request body is at most 16 KiB, with at most 7 languages.
- Imported lines are validated against the mapping schema; a line over 16 MiB is
  rejected. (Raised from 1 MiB on 2026-12-21: the pinned 2026-10-01 dump has 10 longer
  lines, up to 3.6 MB.)

**Abuse Controls**:

- CL-002 per-user limits: 60 reads and 10 mutations per minute. Lookup counts as a read.
- Audit records per FR-025.
- Alerts per Observability.

**Data Rights**:

- Export and deletion contributions per FR-022.
- Deletion deadlines: 30 days in active stores and 90 days in backups (CL-001).
- Retention:
  - L3 entries: until the user deletes them or the account.
  - L1 lookup records: 60 days. They contain no user id but may contain typed text,
    which the privacy notice must name.
  - L0: previous version 5 days.
  - L2: while a source confirms the record.
- Typed forms never appear in logs, traces, metrics or audit records.

**Child, Parent, and Teacher Access**: N/A. The service is adult-only (004) and groups are
deferred (D3).

**Separate Child Threat and Privacy Analyses**: N/A. No child data, voice, generated content,
parent or teacher access, or consent records are affected.

**Voice and Generated Content**: N/A. There is no voice and no generated content.

**AI Prompt Data**: N/A. There is no AI capability in 018.

## Observability Requirements *(mandatory)*

**Structured Logs**:

- One log per vocabulary request: route, outcome code, latency, source outcome and
  correlation id. No typed forms.
- One log per import or activation: source, version, counts and duration.

**Metrics** (bounded labels):

- `vocabulary_requests_total{operation, outcome}`;
- `vocabulary_request_duration_seconds{operation}`;
- `knowledge_lookup_total{result=hit|partial|miss|source_unavailable}`;
- `knowledge_source_calls_total{source, outcome}`;
- `knowledge_quota_used_ratio{source}`.

Alerts:

- the error rate exceeds 5% across at least 20 requests in 24 hours (CL-002);
- the quota used ratio stays at or above 0.9 for a whole period;
- no source version is active.

**Distributed Traces**: Spans for the HTTP handler, the knowledge lookup, each source call
and the `learning` application calls.

**Required Outcomes**:

- lookup hit, partial and miss counts;
- source calls and skips by quota;
- replays;
- import and activation runs;
- L0 and L1 retention job runs and removed counts.

## AI and Infrastructure Cost Impact *(mandatory)*

**AI Capabilities**: N/A. 018 uses no AI (D8, ADR 0004). `machine_learned` sources cannot be
registered.

**AI Stages and Schemas**: N/A, because there is no AI.

**Canonical Data Boundary**: Dictionary records stay `candidate`. Nothing is promoted in 018.

**Pre-Judge Checks**: Deterministic combining (ADR 0003 section 4) is the only check. No judge
exists.

**Evaluation Gate**: N/A. There is no automatic acceptance.

**Operation Records**: Each source call or skip is recorded with source, version, outcome,
latency, quota units and correlation id. Token and cost fields are N/A because the source is
not an AI source.

**Provider Replacement**: The `KnowledgeSource` port and registry configuration (FR-011).

**Paid-Operation Attribution**: N/A. The quota guard forbids paid calls (ADR 0003 section 2).

**Cost Budget**:

- No new paid service.
- L0 for catalogue languages is estimated at ≤ 3 GiB of PostgreSQL storage; the plan
  measures it.
- An import run must take ≤ 60 minutes on production hardware.
- The total stays within CL-002's USD 100 per month.

## Experiment Impact *(mandatory)*

**Feature Flags**: `vocabulary.enabled`, off by default in every environment. While it is
off, the screen is hidden and the vocabulary routes return `not_found`. The operator turns it
on after the snapshot is active. Production requires separate owner approval. The flag is
removed in a later feature once the dictionary is stable.

**Experiment**: N/A. No experiment is defined for this slice.

**Assignment and Exposure**: N/A, because there is no experiment.

**Child Safety Review**: N/A, because the service is adult-only.

## Accessibility and Localization *(mandatory)*

**Affected Platforms**: Web UI; a backend contract shared by Android and iOS.

**Accessibility**:

- Inputs and choices have programmatic labels with the language autonym and a `lang`
  attribute.
- Meanings form a keyboard-operable radio group.
- Errors and results are announced in a live region.
- Delete needs a keyboard-reachable confirmation.
- Contrast meets WCAG 2.2 AA.
- Attribution links are focusable with descriptive names.

**Language and Locale**:

- Catalogue BCP 47 tags; `dir` from the catalogue direction for every form, including
  RTL `ar` and `he`.
- Normalization per DM-005.
- UI strings in the existing i18n catalogue.
- Each meaning shows the native-language translation as its main cue. The English source
  gloss is a second line, marked `lang="en"`.
- Dates formatted for the UI locale.

**Native Behavior**: Only the shared contract; native UI is out of scope.

**Acceptance and Test Links**: The AC-US1-001 RTL fixtures and the Test Strategy rows for axe,
keyboard and RTL checks.

## Test Strategy *(mandatory)*

| Risk or Requirement | Test Type | Fixture, Dataset, or Matrix | Required Evidence |
|---------------------|-----------|-----------------------------|-------------------|
| DM-001..DM-009 | Domain unit and property tests | Generated concepts and units, 2–7 languages | Invariants hold for all cases |
| DM-005, FR-001 | Unit tests | NFC/NFD pairs, case, sr Cyrl/Latn, control characters, 100/101 scalars | Accept or reject as specified |
| FR-017, Edge Cases | Mapping tests | Versioned Wiktextract excerpt fixture covering every catalogue language and script/region variant | Expected `Concept`s, `Sense`s and tags |
| FR-003, US2, AC-US2-001/002 | Database integration | Counting test source; 50 forms × 3 sets; 100 parallel runs | Call counts and identifiers as specified |
| FR-011 quota guard, FM-009 | Integration and property | Test source with quota 10 per period, concurrent reservations, 429 replies | Never more than the margin; exhaustion until reset |
| FR-011 combining, DM-008 | Unit and property | Two test sources with agreeing, partial and conflicting results | Deterministic output and support counts |
| FR-015/016, US5, FM-011/012 | Integration | Fixture versions 1 and 2, corrupt file, interrupted activation | AC-US5-001/002 hold |
| FR-014, FR-016 retention | Integration with controlled clock | Records at 59/61 days; previous L0 at 4/6 days | Deleted exactly after deadline |
| FR-005, US4 | Integration | Fixture without `he` | `Draft` and completion per FR-019 |
| FR-006, AC-US1-002 | Integration | 100 retries, payload conflict | One entry; conflict rejected |
| FR-009, US3 | Integration | Two-owner fixture | No cross-owner data |
| FR-022, AC-US3-002 | Integration | Two users, 120 entries | Export complete; knowledge digest unchanged after deletion |
| FR-018, FR-021 | Architecture tests | Module boundary inventory; no HTTP client in lookup path | No cross-schema access; no outgoing call |
| FR-023 | Contract generation and schema fixtures | Valid and invalid JSON fixtures | Reproducible output; fixtures validate |
| FR-020, FR-024 | Web unit, accessibility and e2e | LTR/RTL set, keyboard flow, attribution | Tests and axe pass |
| Migrations | Migration replay | Empty database and database with 001/004 data | Forward replay succeeds; versions unique |
| SC-002 | Load test | Per SC-002 | Thresholds met |

**Omitted Test Types**:

- AI evaluation and A/A: there is no AI and no experiment.
- Real third-party source tests: there is no online source in 018.
- Backup/restore beyond the existing procedure: no new store type is added.

## Migration Requirements *(mandatory)*

**Data and Content**:

- New schemas `knowledge` and `learning` with forward-only reviewed migrations. No
  existing data migrates.
- The dictionary snapshot is loaded by the operator import (FR-015), not by migrations.
- Rollback is the previous image. The new schemas stay unused and harmless.

**Contracts and Clients**: A new API only. Older web builds never call it. The feature flag
gates exposure.

**Deployment**:

- Migrations run before the new image serves traffic.
- Roles and grants are added to the role scripts.
- After deployment, the operator imports and activates the pinned snapshot before
  enabling the flag.

**Required Migration Tests**: Replay on an empty database and on a database with 001/004
data. The migration version uniqueness test passes.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: In a moderated session, at least 9 of 10 adult test users find and add their
  first word with three languages within 60 seconds, without help.
- **SC-002**: With 25 concurrent users each looking up a word and saving one entry every
  6 seconds for 5 minutes (10 saves a minute, within the CL-002 mutation limit), half of the lookups hit stored knowledge. The 95th percentile
  latency is under 500 ms for lookup and save, with under 0.5% errors.
- **SC-003**: For a fixed list of the 1,000 most frequent English words, at least 90% of
  lookups with set {en, ru, fr} produce at least one meaning with all three languages.
  The plan records coverage for every other catalogue language as a baseline.
- **SC-004**: After account deletion contributions, 0 rows that reference the user remain
  in `learning`. The knowledge-base digest is unchanged.
- **SC-005**: 0 calls are sent beyond a source's declared free quota in the quota test
  suite.

## Assumptions

- Users are adults who passed registration and onboarding (001, 004).
- Intermittent connectivity is handled as in Offline Behavior. The existing single-queue
  pattern is extended to vocabulary mutations.
- Android and iOS consume the contract later; no native UI is built now.
- The language catalogue and the `LanguageSet` read port of `language_profile` are reused.
- Production PostgreSQL has room for the filtered snapshot (≤ 3 GiB estimate, measured in
  the plan).
- The pinned Wiktextract file is downloaded by the operator outside the request path. The
  application never downloads it.
- Glosses exist only in English, as the source provides them. The native-language
  translation serves as the main cue (Clarifications). Translated glosses need AI or another
  source and are out of scope.
