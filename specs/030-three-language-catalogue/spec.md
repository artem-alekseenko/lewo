# Feature Specification: Three-Language Catalogue

**Feature Branch**: `030-three-language-catalogue`

**Created**: 2026-12-25

**Status**: Decisions D1 to D6 given by the owner on 2026-12-25, who allowed the implementation through Temporal the same day. Each release
and each activation of a dictionary version on `test` or `lewo.app` needs a separate approval

**Input**: Owner request of 2026-12-25. Filling the dictionary and working with it met difficulties. Before the work goes on, LEWO offers
three languages only: Russian, English and Serbian. The list of languages lives in one place. The other languages are removed, not marked as
unsupported. The database and the tests may be cleaned of them. A protocol for adding languages comes later.

**Normative sources**: Constitution 2.0.0; ADRs 0001 to 0004; specifications 001, 018, 020 to 029, valid except where named here. This
feature replaces the language list of ADR 0004 and of 018 research R3 through its [ADR 0001](adrs/0001-three-language-catalogue.md).

## Background

The reviewed catalogue holds 14 options for 9 languages: `ar`, `en`, `fr`, `he`, `it`, `pt-BR`, `pt-PT`, `ru`, `sr` with `sr-Cyrl` and
`sr-Latn`, and `zh` with `zh-Hans` and `zh-Hant`. The same list is repeated in five places:

| Place | Form |
|-------|------|
| `backend/bootstrap/language-catalogue/v1.json` | the catalogue embedded into the image |
| migration 6001 | column `languages` of the seeded row of `knowledge.source_declarations` |
| `wiktionary_source.rs` | the constant with the declared languages of the dictionary source |
| `wiktextract/mapping.rs` | the table of rule `wiktextract-mapping/5` from source codes to catalogue tags |
| `domain/normalization.rs` | the normalisation profile of each language |

The web application holds a sixth copy, the localized names of the languages. No part of the application reads the column of migration 6001.

Every later dictionary feature (filling gaps with a model, judges, coverage targets) multiplies its work by the number of languages. The
profile already survives a change of the catalogue version: a stored selection is read against the version it was accepted under.

## Owner decisions of 2026-12-25

- **D1. Three languages.** Russian, English and Serbian. Serbian stays ekavian in Cyrillic and Latin, as 020 decided. The catalogue keeps
  five options: `en`, `ru`, `sr`, `sr-Cyrl` and `sr-Latn`.
- **D2. One place.** The list of languages is edited in one file. Every other part reads it or is compared with it by a test.
- **D3. Removed, not marked.** The other languages leave the catalogue, the import rule, normalisation, the web names, the tests and the
  fixtures. Existing data in those languages is removed too. The database may be cleaned.
- **D4. The import rule loses the branches of the removed languages.** They stay in the history of the repository.
- **D5. Interface locales are not part of this feature.** The interface keeps its texts in `en`, `ar` and `he`.
- **D6. A protocol for adding languages is a later feature.**

## Scope

**In scope**: The catalogue file and its publication as version 2; the declared languages of the dictionary; the import rule
`wiktextract-mapping/6`; normalisation profiles; web language names; tests and fixtures of the dictionary, learning, vocabulary and web; a
read-only query that finds data in other languages; the import runbook; the release announcement.

**Out of scope**:

- Interface locales and their tests, including right-to-left rendering of the interface (D5).
- The mechanism of catalogue versions and of a stored selection that the current catalogue no longer supports (001). It stays; after the
  cleaning no data reaches it.
- Tests of that mechanism with their own catalogues in `backend/crates/lewo_tests/fixtures/catalogue/` and
  `backend/crates/lewo_tests/fixtures/profile/`. They test the mechanism, not the product list, and some need more options than three
  languages give.
- Contract fixtures under `specs/`. They are examples of the wire format.
- Tests that replay the statements of a previous image. Their subject is that image.
- Code that deletes profiles or vocabulary entries of an account. Leftover data is removed by resetting the database of the test stand
  (FR-012).
- Any production step. Each release and each dictionary activation on `lewo.app` needs a separate approval.
- Models, AI and the protocol for adding languages (D6).

## User Scenarios & Testing *(mandatory)*

### User Story 1 - A learner chooses among three languages (Priority: P1)

A learner sets up the profile and sees English, Russian and Serbian with its two scripts. No other language is offered or accepted.

**Why this priority**: The offered list is what the owner limits. Everything else follows from it.

**Independent Test**: Publish the embedded catalogue into an empty database and into one that holds version 1, read the onboarding screen
and save a profile.

**Acceptance Scenarios**:

1. **Given** a database with catalogue version 1 active, **When** the catalogue step of the new image runs, **Then** version 2 is active
   with five options and version 1 is retired.
2. **Given** version 2 is active, **When** a client saves a profile with the former identifier of French, **Then** the save is refused with
   `unsupported_language` and nothing is stored.
3. **Given** version 2 is active, **When** a learner saves native `ru`, learning `en` and target `sr-Latn`, **Then** the profile is accepted
   under catalogue version 2.

**Measurable Acceptance Criteria**:

- **AC-US1-001**: The active catalogue after publication holds exactly the tags `en`, `ru`, `sr`, `sr-Cyrl` and `sr-Latn`, each with the
  option identifier it had in version 1.
- **AC-US1-002**: The onboarding screen lists exactly these five options.
- **AC-US1-003**: Publication into an empty database gives version 2 as the first and only version. A second run changes nothing.
- **AC-US1-004**: Every option identifier of version 1 that is absent from version 2 is refused in each of the three roles.

---

### User Story 2 - The dictionary holds and serves three languages (Priority: P1)

The import stores English entries and their Russian and Serbian translations. Lookup, coverage and the report of the import name no other
language.

**Why this priority**: Dictionary work is where the other languages cost time.

**Independent Test**: Import the fixture of real records by rule 6 and compare its rows in `en`, `ru`, `sr-Cyrl` and `sr-Latn` with the
rows of rule 5.

**Acceptance Scenarios**:

1. **Given** a source line with translations into Russian, French, Chinese and Serbo-Croatian, **When** it is imported by rule 6, **Then**
   rows exist only in `ru`, `sr-Cyrl` and `sr-Latn`, and the French and Chinese translations are counted as `unmapped_code`.
2. **Given** an imported and activated version of rule 6, **When** `dog` is looked up with native `ru` and target `sr-Latn`, **Then** the
   result equals the result of rule 5 for these languages.
3. **Given** a form in a language without a normalisation profile, **When** it is normalised, **Then** the result is the existing error
   "unsupported language".

**Measurable Acceptance Criteria**:

- **AC-US2-001**: For the same file, rule 6 stores the same English entry senses taken from definitions, with the same concept keys, base
  forms and alternative links as rule 5, and the same translation rows in `ru`, `sr-Cyrl` and `sr-Latn`. It stores no row in any other tag.
  An English entry sense that the import adds from the heading of a translation table is stored only when that heading has a translation in
  `ru`, `sr-Cyrl` or `sr-Latn`. Rule 6 therefore stores fewer such senses than rule 5 (corrected on 2026-12-26 after the stand import, see
  [evidence/stand.md](evidence/stand.md)).
- **AC-US2-002**: The coverage report lists exactly `ru`, `sr-Cyrl` and `sr-Latn`.
- **AC-US2-003**: The queue and the meaning ranks built on a version of rule 6 equal those built on rule 5 for the same file, except
  for the words and meanings that rule 6 no longer stores (AC-US2-001).
- **AC-US2-004**: Lookup keys and search keys of English, Russian and Serbian forms are unchanged; the rule stays `lexeme-normalization/2`.

---

### User Story 3 - The list of languages is edited in one place (Priority: P2)

A developer who changes the list edits the catalogue file. The build fails when another part disagrees with it.

**Why this priority**: The five copies caused this feature. Without this story the next change of the list costs the same again.

**Independent Test**: Search the repository for a second list, then add a made-up option to the catalogue in a test and see each
comparison fail.

**Acceptance Scenarios**:

1. **Given** the catalogue file, **When** the dictionary source declares its languages, **Then** they are the tags of that file and no
   constant or database column repeats them.
2. **Given** a catalogue option without a normalisation profile, **When** the tests run, **Then** a test fails and names the option.
3. **Given** a web language name for an option that the catalogue does not hold, or a missing name, **When** the web tests run, **Then** a
   test fails and names the key.

**Measurable Acceptance Criteria**:

- **AC-US3-001**: The declared languages of the dictionary source are computed from the embedded catalogue. The table
  `knowledge.source_declarations` has no column `languages`.
- **AC-US3-002**: One test per dependent part compares it with the embedded catalogue: normalisation profiles, the tags the import stores,
  and the web language names in every interface locale.
- **AC-US3-003**: The catalogue file has one path without a version in its name. No other file in `backend/`, `web/` or `deploy/` names
  `v1.json` of the catalogue.

---

### User Story 4 - The owner sees that no other language is left (Priority: P2)

The activation of a dictionary version of rule 6 removes the stored dictionary forms of other languages that no saved word uses. After
it the owner runs one read-only query. It counts, per table, the rows in languages that the active catalogue does not hold.

**Why this priority**: D3 asks for removal. The activation already removes what the new version does not confirm, so dictionary data needs
no new deleting code. Profiles are immutable history, so their removal by code is costly; a count shows whether anything needs removal at
all.

**Independent Test**: Run the query on a test database that holds one row of each kind in a removed language and one in `ru`.

**Acceptance Scenarios**:

1. **Given** a database without rows in other languages, **When** the query runs, **Then** every count is 0.
2. **Given** a profile whose target is a removed option and a saved entry with a selection in that language, **When** the query runs,
   **Then** the counts of language sets, targets and selections are above 0 and the others are 0.
3. **Given** a database that holds a stored dictionary form in a removed language, **When** a dictionary version is activated, **Then** the
   activation succeeds and the form is gone unless a saved word uses one of its meanings.

**Measurable Acceptance Criteria**:

- **AC-US4-001**: The query takes the allowed tags and option identifiers from the active catalogue in the database, writes nothing and
  holds no list of languages.
- **AC-US4-002**: The runbook states, in Russian, what to do for a count above 0 on the test stand (reset its database) and on `lewo.app`
  (stop and give the report to the owner).
- **AC-US4-003**: The activation of a dictionary version succeeds on a database that holds a stored form in a language without
  normalisation, and deletes that form when no saved word uses a meaning of it.

---

### Edge Cases

- **A profile accepted under version 1 with a removed language.** It reads as before and shows the option as not available for a new
  selection (001). This feature does not change that; FR-011 finds such profiles and FR-012 removes them from the test stand.
- **An untagged Serbo-Croatian form.** The Serbian rules of 020 and 021 apply unchanged.
- **A source code that was mapped before.** `fr`, `it`, `pt`, `ar`, `he`, `cmn` and `zh` are now unknown codes and counted as
  `unmapped_code`. The counter `unmapped_variant` stays for Serbian only.
- **A superseded dictionary version.** Its rows in other languages stay until retention deletes them 5 days after activation (018). The
  query of FR-011 counts the active version only.
- **Three targets at most.** A learner can choose at most three target options besides the native one. The limit of five targets stays in
  the rules.

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001 Catalogue file.** The reviewed catalogue is `backend/bootstrap/language-catalogue/catalogue.json`. It has `catalogueVersion` 2
  and the five options of D1 with all three roles supported. The identifiers are those of version 1: `en`
  `1d58cb8a-8e79-4a42-9e51-8ce19019b980`, `ru` `5e3a8df3-4fc2-46b8-ae5d-2d4c91a66e70`, `sr` `67a6f6bf-c311-41ac-89df-c11b0f04e6d8`,
  `sr-Cyrl` `7a2a1dc6-12ce-4e8f-b932-21c8a8a985d5`, `sr-Latn` `8d13dd39-3f3c-43c9-a807-94d5c9858b95`. `sr` requires a script selection.
  `v1.json` is deleted. The file states its digest, and the README of the directory states the new values.
- **FR-002 Publication.** The catalogue step publishes version 2 over an active version 1 and into an empty database, and repeats without
  a change. The rules of publication of 001 are unchanged.
- **FR-003 Selection.** An option outside the active catalogue is refused in every role with the existing `unsupported_language`. The
  onboarding screen offers the options of the active catalogue only.
- **FR-004 Dictionary languages.** The declared languages of the Wiktionary source are the tags of the embedded catalogue, passed in by the
  composition. The module `knowledge` keeps no list of its own. Lookup asks the source only for these tags. The coverage report keeps its
  rule: declared tags without `en` and without a tag that has a script variant.
- **FR-005 No stored copy.** Migration 6014 drops the column `languages` of `knowledge.source_declarations` with its check. The statements
  of the previous image still pass on the new schema. The declaration version stays 1.
- **FR-006 Import rule 6.** `wiktextract-mapping/6` maps English entries, Russian translations (`ru`) and Serbo-Croatian translations
  (`sh`) by the Serbian rules of 020 and 021. Every other code is counted as `unmapped_code`. The branches for Portuguese regions, Chinese
  scripts, Arabic, Hebrew, French and Italian are deleted with their tests. Concept keys, base forms, alternative links of rules 4 and 5
  and all rows in `en`, `ru`, `sr-Cyrl` and `sr-Latn` equal those of rule 5 for the same file.
- **FR-007 Normalisation.** `lexeme-normalization/2` keeps its identifier and its results for `en`, `ru` and `sr`. The profiles of the
  other languages are deleted with their code and tests. A tag without a profile gives the existing "unsupported language" error.
- **FR-008 Comparisons.** Tests compare with the embedded catalogue: (a) every option has a normalisation profile; (b) an import of the
  fixture stores rows only in catalogue tags and at least one row in each of `en`, `ru`, `sr-Cyrl` and `sr-Latn`; (c) in every interface
  locale the web names exist for exactly the catalogue options.
- **FR-009 Web.** The web catalogs hold language names for the five options only. Web tests and the browser matrix read the catalogue by
  its new path. Product languages in web tests are catalogue languages.
- **FR-010 Tests and fixtures.** Tests of the dictionary, learning, vocabulary and web use catalogue languages as product languages.
  Allowed: a language outside the catalogue as the subject of a refusal or of a dropped translation; raw source fixtures, which keep
  translations into other languages as the source has them; web tests whose subject is right-to-left content, which no catalogue language
  can show; the exclusions of the scope.
- **FR-011 Leftover query.** `deploy/scripts/language-leftovers.sql` is one read-only statement. It returns one row per kind with a count:
  language sets whose native or learning option is outside the active catalogue, target rows outside it, learning units by typed language,
  selections by language, lexemes by language, lookup records by typed or requested language, and translation rows of the active dictionary
  version by language.
- **FR-012 Runbook.** `deploy/ansible/knowledge-import-runbook.md` gets, in Russian, a section for rule 6: what changed, the expected
  report (translations only in `ru`, `sr-Cyrl` and `sr-Latn`), the label `enwiktionary-2026-10-01-r6` with activation and ranking, the
  leftover query after the activation with the action for each environment, and the reset of the test stand database with the steps that
  restore it. The
  rollback section states that the previous image cannot start after version 2 is published and that a rollback is a new release.
- **FR-013 Records.** [ADR 0001](adrs/0001-three-language-catalogue.md) of this feature records D1 to D6 and what it replaces in ADR 0004.
  `docs/announcements.md` gets an entry in plain Russian for the release.
- **FR-014 Activation over forms of removed languages.** A stored dictionary form whose language has no normalisation does not stop the
  activation of a dictionary version. It gets no search key, and the activation treats it as any form that the new version does not
  confirm (018): its meanings are withdrawn, and the form is deleted when no saved word uses a meaning of it. Before this feature such a
  form stopped the activation.

### Key Entities *(include when the feature involves data)*

- **Language catalogue**: the versioned list of language options (001). Version 2 holds five options. Version 1 stays in a database that
  had it, as retired history.
- **Source declaration**: the declared properties of the dictionary source (018). Its languages are no longer stored; they follow the
  catalogue.
- **Import rule**: the versioned mapping from the source file to dictionary rows (018, 020 to 027). Rule 6 follows rule 5.

## Domain Model Impact *(mandatory)*

**Affected Concepts**: `LanguageSet` (the options a new set can hold), `Lexeme` and `Sense` (the languages they can be created in). No
concept gets a new field or state.

**Invariants**:

- **DM-001**: The identity of an option never changes: the five identifiers of FR-001 name the same tags in version 1 and version 2.
- **DM-002**: For the same source file, the concept key of every English sense under rule 6 equals its key under rule 5.
- **DM-003**: Every tag in which the import stores a row, and every tag of the declared languages, is an option of the embedded catalogue.

**Learning Subject Impact**: word. A saved word keeps its selections in catalogue languages.

**LearningUnit Readiness**: unchanged. A unit is complete for the languages of its `LanguageSet` version.

## Failure Modes *(mandatory)*

| ID | Trigger | Required Behavior | Data Integrity | Retry or Fallback | User-Visible Result |
|----|---------|-------------------|----------------|-------------------|---------------------|
| FM-001 | The previous image is started after version 2 is published | Its catalogue step refuses version 1 with a version conflict and the application does not start | No catalogue row changes | Release a new image; there is no rollback to the previous one | The service stays on the last running image |
| FM-002 | The catalogue step fails during publication | The transaction rolls back | Version 1 stays active, no draft is left | Repeat the step | None |
| FM-003 | A client sends a removed option | `unsupported_language`, as today | Nothing is stored | The learner chooses again | The existing message |
| FM-004 | The leftover query returns a count above 0 after the activation of rule 6 | On `lewo.app` the operator reports the output to the owner; on the test stand the database is reset | Nothing is changed by the query | Run the query again after the reset | None |
| FM-005 | A language is added to the catalogue without its rules | A comparison test of FR-008 fails | No release is built | Add the rules | None |

## Contract and Compatibility Impact *(mandatory)*

**External Consumers**: The web client. The wire format does not change: the catalogue snapshot of the onboarding screen lists five options
instead of fourteen, and its version is 2.

**Canonical Contract Sources**: The TypeSpec sources of 001 and 018, unchanged.

**Schema and Consumer Versions**: Catalogue schema version 1, catalogue version 2. The client reads the version from the screen document.

**Breaking Change Policy**: A client that holds a draft with a removed option gets `unsupported_language` (FM-003). No new version of a
contract.

**Generated Artifacts**: None changes.

**Backend Ownership**: The list of options and their support.

**Client Ownership**: Localized names of the options and their layout.

**Screen Contract Restrictions**: Unchanged.

**Client Capabilities and Fallbacks**: Unchanged. A missing localized name falls back to the autonym of the catalogue, as today.

## Offline Behavior *(mandatory)*

**Available Offline**: Unchanged.

**Operation Identity and Idempotency**: Unchanged. A queued profile save with a removed option is refused once with
`unsupported_language`.

**Synchronization and Conflicts**: A cached catalogue of version 1 is replaced when the client reads the screen document of version 2, as
001 defines.

**Cache and Expiration**: Unchanged.

**Time Source**: Unchanged.

## Security, Privacy, and Child Safety *(mandatory)*

**Authentication and Authorization**: Unchanged. The leftover query needs read access to three schemas and is run by the database
administrator, not by an application role.

**Ownership and Input Validation**: Unchanged.

**Abuse Controls**: Unchanged.

**Data Rights**: The leftover query returns counts only, no identifier of an account. Retention of superseded dictionary rows stays 5 days.

**Child, Parent, and Teacher Access**: N/A, no such access exists yet.

**Separate Child Threat and Privacy Analyses**: N/A, the feature touches no child data, voice or generated content.

**Voice and Generated Content**: N/A, none.

**AI Prompt Data**: N/A, no AI.

## Observability Requirements *(mandatory)*

**Structured Logs**: The import audit line names rule 6 and the per-language counts, as today.

**Metrics**: None new.

**Distributed Traces**: None new.

**Required Outcomes**: The import report shows translations only in `ru`, `sr-Cyrl` and `sr-Latn` and a larger `unmapped_code`.

## AI and Infrastructure Cost Impact *(mandatory)*

**AI Capabilities**: N/A, no AI.

**AI Stages and Schemas**: N/A.

**Canonical Data Boundary**: N/A.

**Pre-Judge Checks**: N/A.

**Evaluation Gate**: N/A.

**Operation Records**: N/A.

**Provider Replacement**: N/A.

**Paid-Operation Attribution**: None; no paid operation.

**Cost Budget**: The import of the pinned file takes no more than 60 minutes and its rows no more than 3 GiB, the limits of the runbook.
Fewer rows are stored than under rule 5.

## Experiment Impact *(mandatory)*

**Feature Flags**: None.

**Experiment**: N/A, the list of languages is an owner decision, not a hypothesis.

**Assignment and Exposure**: N/A.

**Child Safety Review**: N/A.

## Accessibility and Localization *(mandatory)*

**Affected Platforms**: Web and the backend contract. No native client exists.

**Accessibility**: The language selector lists fewer options; its behaviour is unchanged.

**Language and Locale**: Options `en`, `ru`, `sr`, `sr-Cyrl`, `sr-Latn`, all left-to-right. Interface locales stay `en`, `ar` and `he`
(D5). Localized names exist for the five options in each interface locale.

**Native Behavior**: N/A, no native client.

**Acceptance and Test Links**: AC-US1-002, AC-US3-002 and the web rows of the test strategy.

## Test Strategy *(mandatory)*

| Risk or Requirement | Test Type | Fixture, Dataset, or Matrix | Required Evidence |
|---------------------|-----------|-----------------------------|-------------------|
| FR-001, FR-002, AC-US1-001, AC-US1-003, DM-001 | Database | embedded catalogue; a database with version 1 from a fixture copy of the old file; an empty database | version 2 active with five options and old identifiers; repeat changes nothing |
| FR-003, AC-US1-002, AC-US1-004 | Route and domain | active version 2 | five options on the screen; each removed identifier refused per role |
| FR-004, AC-US3-001 | Unit and database | embedded catalogue | declared tags equal catalogue tags; lookup and coverage use them |
| FR-005 | Migration | ledger up to 6013 with a seeded declaration | column absent after 6014; previous image statements pass |
| FR-006, AC-US2-001, DM-002 | Import | `fixtures/wiktextract/v1.jsonl.gz` and the Serbian fixtures | rows of rule 6 in four tags equal those of rule 5; other codes counted |
| FR-007, AC-US2-004 | Unit | forms of 020 for `en`, `ru`, `sr` | keys unchanged; other tag refused |
| FR-008, FM-005 | Comparison | embedded catalogue | each of the three comparisons passes and fails for a made-up option |
| FR-009, FR-010 | Web unit, type check and build | catalogue file | names for five options per locale; tests read the new path |
| FR-011, AC-US4-001 | Database | rows of each kind in a removed language and in `ru` | exact counts; no write |
| FR-014, AC-US4-003 | Database | a stored form in `de`, which has no normalisation | activation succeeds; the unused form is deleted |
| AC-US2-003 | Database | queue fixtures of 020 | queue and ranks unchanged |

**Omitted Test Types**: Load, because fewer rows are stored and no query changes. AI evaluation, because there is no AI. Browser end-to-end
tests run in CI and on the stand, not as a task check.

## Migration Requirements *(mandatory)*

**Data and Content**: Migration 6014 drops one unused column. Basis of the drop: FR-005 and decision 2 of
[ADR 0001](adrs/0001-three-language-catalogue.md). The column holds no data of its own: its one row is a copy of the list that the catalogue
file holds, and no statement of the current or of the previous image reads or writes it. It is restored by adding the column again and
filling it from the catalogue; the evidence is the migration test and the test of the previous image statements on the new schema. The
catalogue step publishes version 2. The dictionary is imported again from
the pinned file under the label `enwiktionary-2026-10-01-r6`, activated and ranked. Rows of the superseded version are deleted by retention
after 5 days.

**Contracts and Clients**: No contract version changes.

**Deployment**: Image, migrations, catalogue step, import, activation, ranking, leftover query. The previous image cannot start after the
catalogue step (FM-001). A rollback is a new release whose catalogue has a higher version.

**Required Migration Tests**: 6014 over a filled declaration table; the previous image statements on the new schema; publication of
version 2 over version 1; activation over a stored form of a removed language.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: A learner is offered exactly three languages, Serbian in two scripts, and can save a profile with any allowed combination.
- **SC-002**: On the pinned file the import report of rule 6 shows the same number of translations in `ru`, `sr-Cyrl` and `sr-Latn` as the
  report of rule 5, and no other language. The number of English entry senses is 1,881,477 against 1,947,261 under rule 5: the 1,792,109
  senses taken from definitions are the same, and 65,784 senses added from headings of translation tables are no longer stored
  (AC-US2-001).
- **SC-003**: Changing the list of languages needs an edit of one file; each of the three dependent parts fails its test until it agrees.
- **SC-004**: After the release steps on the test stand every count of the leftover query is 0.

## Assumptions

- `lewo.app` admits no account, so it holds no profile or saved word in a removed language. Its stored dictionary forms of other languages
  are removed by the activation of rule 6. The leftover query confirms both after the activation.
- Data on the test stand is test data; the owner allowed cleaning it.
- The pinned file of 2026-10-01 stays the source, so only the rule changes.
- The web application is the only client.
