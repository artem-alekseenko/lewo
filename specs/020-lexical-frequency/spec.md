# Feature Specification: Word Frequency and Dictionary Corrections

**Feature Branch**: `020-lexical-frequency`

**Created**: 2026-12-21

**Status**: Draft

**Input**: Owner decisions of 2026-12-21: "Feature A" of the lexical expansion research. Frequency of
English words and, where reliable data exist, of meanings; processing order; import of Serbian in
both scripts under the ekavian standard; stress marks ignored in search; coverage metrics per word,
meaning and language. No AI.

**Normative sources**:

- Constitution 2.0.0, Principles I, V, IX, X, XI, XIII, XIV, XV.
- ADRs [0001](../../docs/adr/0001-vocabulary-domain-model.md), [0003](../../docs/adr/0003-storage-first-acquisition-and-provenance.md),
  [0004](../../docs/adr/0004-first-dictionary-source.md); feature [ADR 0001](adrs/0001-frequency-data.md).
- [018 specification](../018-vocabulary-core/spec.md), whose requirements stay valid except where named here.
- Research: branch `docs/lexical-expansion-research`, commit `797f272`, `docs/lexical-expansion/research.md` sections 9, 10
  and 13. This feature does not depend on files of that branch.

## Scope

**In scope**:

- Search in Russian and Serbian without stress or tone marks.
- Import of Serbian translations in `sr-Cyrl` and `sr-Latn` as two ways to write one ekavian standard.
- Operator import of English word frequency (Wordfreq) and English meaning frequency (WordNet).
- A processing order of English words and a coverage report.
- Order of meanings by frequency for English words where the data are reliable.

**Out of scope**:

- AI of any kind: generation, judges, storage of AI statements, filling campaigns.
- New orchestration infrastructure.
- Croatian, Bosnian and Montenegrin. Ijekavian forms are left out as a limit of scope, not because they are wrong.
- Any subsystem for dialects, regions or their priorities.
- Frequency of languages other than English.
- Human linguistic checks, in this or any later feature.
- Import, activation or any change on production. That needs separate owner approval.
- Changes to the Constitution or to accepted ADRs.

## Clarifications

### Session 2026-12-21

- Q: Which Serbian is taught? → A: Standard ekavian Serbian, in Cyrillic and Latin script.
- Q: What if two different words get the same search key, such as `за́мок` and `замо́к`? → A: Both stay as
  separate words with their own identifiers, and search returns both.
- Q: What if a WordNet meaning fits several dictionary meanings? → A: It stays unresolved. No person and no
  LLM decides.
- Q: What does a missing frequency mean? → A: Unknown. It is never shown or stored as zero.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Find a word typed without stress marks (Priority: P1)

A learner types `собака` or `живот`. The dictionary holds `соба́ка` and `жѝвот`. The learner gets the word.

**Why this priority**: 83% of Russian and about half of Serbian translations in the source carry such marks,
so search from these languages misses most of the dictionary.

**Independent Test**: Import a fixture with marked forms and look them up with and without marks.

**Acceptance Scenarios**:

1. **Given** the source lists `соба́ка`, **When** a user looks up `собака` or `соба́ка`, **Then** both give the same
   meaning, and the displayed form keeps the mark.
2. **Given** `за́мок` and `замо́к` in different meanings, **When** a user looks up `замок`, **Then** both meanings are returned
   as different words.
3. **Given** a word saved before the change, **When** the corrected dictionary is activated, **Then** its identifiers and the
   user's entry are unchanged.

**Measurable Acceptance Criteria**:

- **AC-US1-001**: For every Russian and Serbian fixture form, the marked and unmarked spelling give equal search keys, while
  `й`, `ё`, `č`, `ć`, `š`, `ž` and `đ` stay distinct from their bases (unit test).
- **AC-US1-002**: After activation, 100% of the lexeme, concept and sense identifiers of forms still in scope, and all
  `LearningUnit` rows, are equal to those before (integration test).

---

### User Story 2 - Serbian in both scripts, one standard (Priority: P1)

A learner of Serbian sees ekavian translations in the chosen script.

**Why this priority**: 25,724 translations tagged `Latin` and those tagged `Ekavian` or `Serbia` are dropped today, while
ijekavian forms are served.

**Independent Test**: Import a fixture that holds every label and pair case and compare the stored rows.

**Acceptance Scenarios**:

1. **Given** a translation tagged `Latin`, `Ekavian`, `Serbia` or `Serbian`, **When** the file is imported, **Then** it is stored for
   the script it is written in.
2. **Given** `mleko` and `mlijeko` for one meaning, **When** the file is imported, **Then** only `mleko` is stored.
3. **Given** `tijelo` alone for one meaning and `telo` beside `tijelo` for another, **When** the file is imported,
   **Then** `tijelo` is stored for neither.
4. **Given** `polje`, `jezik` or `putovanje` without other evidence, **When** the file is imported, **Then** they are stored.
5. **Given** a meaning with a Cyrillic form only, **When** the file is imported, **Then** its Latin spelling is stored and marked as
   derived.

**Measurable Acceptance Criteria**:

- **AC-US2-001**: All cases of the Serbian case table in [data-model.md](data-model.md) give the expected rows (unit test).
- **AC-US2-002**: No stored `sr-Cyrl` or `sr-Latn` row has a source label that excludes the standard, and none has an ekavian
  counterpart in the same import (integration test).
- **AC-US2-003**: A derived row adds nothing to the support count (integration test).

---

### User Story 3 - Order words by frequency (Priority: P2)

The operator loads frequency data and gets English words in the order in which they should be processed.

**Why this priority**: Every later filling step starts from the most common words.

**Independent Test**: Import fixture frequency files, build the order, read the queue.

**Acceptance Scenarios**:

1. **Given** a pinned frequency file, **When** it is imported twice, **Then** the second run changes nothing.
2. **Given** a file with another digest, **When** it is imported, **Then** it is refused and the stored data stay.
3. **Given** `runs` belongs only to `run`, and `saw` has its own meaning, **When** the order is built, **Then** `runs` adds to `run`
   and `saw` does not add to `see`.
4. **Given** a word without frequency, **When** the queue is read, **Then** it comes after all known words and is shown as unknown.

**Measurable Acceptance Criteria**:

- **AC-US3-001**: The same inputs give a byte-equal queue in 10 of 10 runs (integration test).
- **AC-US3-002**: For the fixture, lemma values equal the sum of linear frequencies within 0.01 Zipf; no code adds Zipf values
  (unit test).

---

### User Story 4 - Know how complete the dictionary is (Priority: P2)

The operator sees coverage per word, meaning and language.

**Why this priority**: The only existing number says that a word has one meaning in two languages. It hides all gaps.

**Independent Test**: Run the report on a fixture with known gaps.

**Acceptance Scenarios**:

1. **Given** an active dictionary and a built order, **When** the operator asks for the first 1,000 words, **Then** the report
   shows words present, words translated per language, filled meaning-language cells and complete meanings.
2. **Given** no built order for the active version, **When** the report is asked for, **Then** it stops with a clear message.

**Measurable Acceptance Criteria**:

- **AC-US4-001**: Every number equals the hand-counted fixture (integration test).
- **AC-US4-002**: The report states that correctness is not measured, and counts derived Latin forms and unconfirmed ijekavian
  candidates separately (integration test).

---

### User Story 5 - Usual meaning first (Priority: P3)

A learner who types an English word sees its most frequent meaning first, where data exist.

**Why this priority**: Useful, but reliable data exist for only about 9% of common words with several meanings.

**Independent Test**: Look up a fixture word with a linked main meaning and one without.

**Acceptance Scenarios**:

1. **Given** the most frequent WordNet meaning of a word is linked, **When** the word is looked up, **Then** equally complete
   meanings are ordered by count, and unknown ones follow in source order.
2. **Given** it is not linked, **When** the word is looked up, **Then** the order is exactly as before.
3. **Given** a word typed in another language, **When** it is looked up, **Then** frequency has no effect.

**Measurable Acceptance Criteria**:

- **AC-US5-001**: Lookup results for fixture words without a linked main meaning are byte-equal with and without frequency
  data (integration test).

### Edge Cases

- `sr` and `zh` stand for "choose a script" and are not counted as languages in the report.
- A translation tagged both `Croatia` and `Serbia` is kept.
- `lj` and `nj`: `ljekar` beside `lekar` is dropped for that meaning only. This pattern gives no evidence for other
  meanings, because of words like `vaseljena`.
- A Cyrillic form with a letter outside the Serbian alphabet, or in mixed scripts, gets no derived Latin form.
- A new dictionary version makes the built order invalid until it is built again.

## Requirements *(mandatory)*

### Functional Requirements

**Search keys**

- **FR-001**: Rule `lexeme-normalization/2` MUST remove U+0300 and U+0301 from Russian search keys, and U+0300, U+0301, U+0304, U+030F and
  U+0311 from Serbian search keys when they stand on a vowel or `r`. All other results of rule 1 stay equal.
- **FR-002**: The display form and the normalized form that identifies a `Lexeme` MUST NOT change.
- **FR-003**: Forms with equal search keys and different normalized forms MUST stay separate rows and `Lexeme`s. Combining MUST
  NOT treat them as equal translations.
- **FR-004**: Stored `Lexeme`s MUST get an indexed search key. Activation MUST fill it for older records without changing
  identifiers.

**Serbian**

- **FR-005**: Rule `wiktextract-mapping/2` MUST accept `Latin` like `Roman`, and accept `Ekavian`, `Serbia` and `Serbian`.
- **FR-006**: It MUST drop a Serbo-Croatian form labelled Ijekavian, Ikavian, Kajkavian, Chakavian, Croatian, Bosnian or Montenegrin
  (or the country) unless a label of FR-005 for the Serbian standard is also present.
- **FR-007**: It MUST drop a form when its ekavian counterpart is listed for the same meaning, or a strong one (data-model.md) beside it anywhere in the
  same file. The letters `ije` or `je` alone MUST NOT decide.
- **FR-008**: Where a meaning has an accepted Cyrillic form and no Latin form, the import MUST store the Latin spelling
  marked `sr-cyrl-latn/1`. Cyrillic is never derived from Latin.
- **FR-009**: The import report MUST count forms dropped by label, by pair and by evidence elsewhere, and derived forms.

**Frequency**

- **FR-010**: The operator command MUST import a pinned frequency file with a SHA-256 check in one transaction. Importing the same
  file again MUST change nothing; a different file replaces the old data of that source.
- **FR-011**: Lemma frequency MUST be the sum of linear frequencies of the word and of forms that the dictionary links to exactly
  one base word and that have no meaning of their own. It MUST be marked as calculated.
- **FR-012**: The order MUST be lemma frequency, then the word itself. Unknown frequency MUST be stored as absent and come last.
- **FR-013**: A WordNet meaning MUST be linked to a dictionary meaning only by rule `wordnet-link/1` ([research.md](research.md) R5).
  Everything else stays unresolved. A meaning without a WordNet count is unknown, not zero.
- **FR-014**: Meaning frequency MUST NOT be stored or shown as frequency of a translation or of a word in another language.
- **FR-015**: Lookup of an English word MUST use meaning frequency only when its most frequent WordNet meaning is
  linked, and only between meanings that are equal in missing languages and native translation.

**Report and operation**

- **FR-016**: The operator command MUST print the queue and a coverage report for the first N words per word, meaning and language.
- **FR-017**: "About the data" MUST list the loaded frequency sources with version and licence.
- **FR-018**: The runbook MUST describe export, import, order building and the report, and that production steps need
  separate owner approval.

### Key Entities

- **Frequency source**: one row per source with version label, file digest, licence and import time.
- **Form frequency**: English written form and its Zipf value.
- **Meaning count**: WordNet meaning with its count, or unknown.
- **Word rank**: English word, form and lemma values, position; belongs to one dictionary version.
- **Meaning frequency**: dictionary meaning linked to a count by a named rule.

## Domain Model Impact *(mandatory)*

**Affected Concepts**: `Lexeme` gains a stored search key. `Sense`, `Concept` and `LearningUnit` do not change.

**Invariants**:

- **DM-001**: Identity of a `Lexeme` stays (language, normalized form, subject type, category). The search key is never identity.
- **DM-002**: No migration, import or activation of this feature merges two `Lexeme`s or two `Sense`s.
- **DM-003**: Frequency never changes the support count, the status or the provenance of a record.
- **DM-004**: Unknown frequency is absent, never zero.
- **DM-005**: The same dictionary version, frequency files and rule versions give the same order and report.

**Learning Subject Impact**: `word` and `expression`. `grammar_pattern` is not touched.

**LearningUnit Readiness**: Unchanged. A saved `Sense` whose form is now out of scope becomes `withdrawn` by the existing
rule and stays in the user's entry.

## Failure Modes *(mandatory)*

| ID | Trigger | Required Behavior | Data Integrity | Retry or Fallback | User-Visible Result |
|----|---------|-------------------|----------------|-------------------|---------------------|
| FM-001 | Frequency file has another digest or a bad line | Abort | Old data unchanged | Operator fixes the file | None |
| FM-002 | Order building is interrupted | Roll back | Old order unchanged | Run again | None |
| FM-003 | No order for the active dictionary version | Lookup uses the old order of meanings; queue and report stop | None | Build the order | Lookup as before |
| FM-004 | New image, dictionary still imported under rule 1 | Marked forms are found only after a new import | Nothing is lost | Import and activate under rule 2 | Some words not found, as today |
| FM-005 | Activation interrupted | Existing rule 018 FM-012 | Old version and keys stay | Run again | None |
| FM-006 | Previous image after rollback | It ignores the new columns and tables | Compatible | None | As before this feature |

## Contract and Compatibility Impact *(mandatory)*

**External Consumers**: Web, later Android and iOS. No HTTP contract changes. `listDataSources` returns more items of the
existing shape, and `meanings` may come in another order, which the server already owns.

**Canonical Contract Sources**: `specs/018-vocabulary-core/contracts` stays as is. The operator command line is described in
[contracts/README.md](contracts/README.md).

**Schema and Consumer Versions**: Vocabulary API `v1` unchanged.

**Breaking Change Policy**: None needed.

**Generated Artifacts**: None change.

**Backend Ownership**: Search keys, order of meanings, frequency, coverage.

**Client Ownership**: Unchanged.

**Screen Contract Restrictions**: N/A, no screen document.

**Client Capabilities and Fallbacks**: N/A, no new field.

## Offline Behavior *(mandatory)*

**Available Offline**: Unchanged from 018.

**Operation Identity and Idempotency**: No new user operation. Operator commands are idempotent by digest and version.

**Synchronization and Conflicts**: Unchanged. A cached lookup whose form was withdrawn is refused with `knowledge_changed`.

**Cache and Expiration**: Unchanged.

**Time Source**: PostgreSQL time for import times.

## Security, Privacy, and Child Safety *(mandatory)*

**Authentication and Authorization**: No new route. Operator commands use the existing role `lewo_knowledge_import`. The runtime
role only reads meaning frequency and the list of sources.

**Ownership and Input Validation**: Each line of a frequency file is checked for length, number format and range. A line over
64 KiB is refused.

**Abuse Controls**: Unchanged.

**Data Rights**: No personal data. Frequency data are replaced on import. Orders of inactive dictionary versions are deleted
when a new one is built.

**Child, Parent, and Teacher Access**: N/A, the service is adult-only.

**Separate Child Threat and Privacy Analyses**: N/A, no child data.

**Voice and Generated Content**: N/A, none.

**AI Prompt Data**: N/A, no AI.

## Observability Requirements *(mandatory)*

**Structured Logs**: One audit line per frequency import and order building: source, version, digest, counts, duration. No typed text.

**Metrics**: No new metric. The existing lookup metrics cover the changed path.

**Distributed Traces**: Unchanged.

**Required Outcomes**: Import counts, dropped and derived Serbian forms, linked and unresolved meanings, coverage.

## AI and Infrastructure Cost Impact *(mandatory)*

**AI Capabilities**: N/A, no AI. The same holds for stages, schemas, evaluation gate, judges and provider replacement.

**Canonical Data Boundary**: Records stay `candidate`. Nothing is promoted.

**Paid-Operation Attribution**: N/A, no paid operation.

**Cost Budget**: No paid service. Additional storage at most 200 MB. Dictionary import stays within 60 minutes, order
building within 10 minutes.

## Experiment Impact *(mandatory)*

**Feature Flags**: The existing `LEWO_VOCABULARY_ENABLED`. No new flag; without a built order lookup behaves as before.

**Experiment, Assignment, Child Safety Review**: N/A, no experiment.

## Accessibility and Localization *(mandatory)*

**Accessibility**: No screen changes.

**Languages and Scripts**: Russian, Serbian in two scripts. Displayed forms keep their marks and script.

**Text Direction**: Arabic and Hebrew behaviour does not change; the tests prove it.

**Platform Behavior and Pronunciation**: Unchanged; pronunciation is out of scope.

## Test Strategy *(mandatory)*

| Risk or requirement | Test |
|---|---|
| Identifiers or progress lost (FR-002..004, DM-001, DM-002) | Integration: rule 1 data, import and activation under rule 2, compare ids and entries |
| Letters lost with marks (FR-001) | Unit table per language, property: rule 2 equals rule 1 for other languages |
| Ordinary words dropped as ijekavian (FR-007) | Unit case table with `polje`, `jezik`, `putovanje`, `vaseljena` |
| Frequency added as logarithms (FR-011) | Unit test with known values |
| Wrong meaning first (FR-013, FR-015) | Unit cases for ambiguous links; lookup with and without data |
| Unknown shown as zero (FR-012) | Integration |
| Migration on existing data | Migration replay, role grants |
| Module boundaries | Existing architecture tests |

Omitted: AI evaluation, load test and browser tests, because there is no AI and no changed screen; SC-004 measures lookup time.

## Migration Requirements *(mandatory)*

- Additive migrations in band 6xxx. The key of `l0_translations` is widened, so all existing rows stay valid.
- No migration rewrites dictionary or user data. New search keys come from a new import and activation.
- The first activation under rule 2 SHOULD use the same pinned file as the active version, so that only rules change.
- Order: test stand first. Production import and activation are not part of this feature.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: On the pinned file, at least 99% of unmarked Russian and Serbian translations of the first 1,000 English words are found
  by search in their own language.
- **SC-002**: On the pinned file, `sr-Latn` covers at least as many meanings as `sr-Cyrl`.
- **SC-003**: The 018 coverage measure (first 1,000 words, en, ru, fr) stays at 95% or higher.
- **SC-004**: On the workstation with the pinned file, p95 of a repeated lookup is at most 20% slower than before the change, for
  `en`, `ru` and `sr-Cyrl`.
- **SC-005**: No identifier or user entry changes, except senses that FR-006 or FR-007 withdraws.

## Assumptions

- Frequency lists measure spoken and written English in general, not the needs of one learner.
- The source does not label every ijekavian form. Forms without evidence stay and are counted. This limit is accepted for this
  feature.
- The accuracy of `wordnet-link/1` is not measured, because no labelled data exist and no person or LLM may label them here.
