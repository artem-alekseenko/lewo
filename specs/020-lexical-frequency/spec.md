# Feature Specification: Word Frequency and Dictionary Corrections

**Feature Branch**: `020-lexical-frequency`

**Created**: 2026-12-21 | **Revised**: 2026-12-22 (owner's correction pass)

**Status**: Accepted (2026-12-22)

**Input**: Owner decisions of 2026-12-21 and the correction pass of 2026-12-22: "Feature A" of the lexical expansion
research. Frequency of English words and, where reliable data exist, of meanings; processing queue; Serbian in both
scripts under the ekavian standard; stress marks ignored in search; coverage metrics. No AI, no human linguistic check.

**Normative sources**:

- Constitution 2.0.0, Principles I, V, IX, X, XI, XIII, XIV, XV.
- ADRs [0001](../../docs/adr/0001-vocabulary-domain-model.md), [0003](../../docs/adr/0003-storage-first-acquisition-and-provenance.md),
  [0004](../../docs/adr/0004-first-dictionary-source.md); feature [ADR 0001](adrs/0001-frequency-data.md). The check against
  the accepted ADRs is in [research.md](research.md) R10.
- [018 specification](../018-vocabulary-core/spec.md), whose requirements stay valid except where named here.
- Research: branch `docs/lexical-expansion-research` (commit `3abe712`), `docs/lexical-expansion/research.md` sections 9, 10 and 13. This
  feature does not depend on files of that branch.

## Scope

**In scope**:

- Search in Russian and Serbian without stress or tone marks.
- Import of Serbian translations in `sr-Cyrl` and `sr-Latn` as two ways to write one ekavian standard.
- Operator import of English word frequency (Wordfreq) and WordNet sense counts.
- A processing queue of English words and a coverage report.
- Order of meanings for English words where a linked count exists.

**Out of scope**:

- AI of any kind: generation, judges, storage of AI statements, filling campaigns. Features B and C.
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
- Q: What if a WordNet meaning fits several dictionary meanings? → A: It stays unresolved. No person and no LLM decides.
- Q: What does a missing frequency mean? → A: Unknown. It is never shown or stored as zero.

### Session 2026-12-22 (owner's correction pass)

- Q: Which words are in the queue? → A: Every English Wordfreq word and every English dictionary word, translated or not.
  Only an unambiguous inflected form without meanings of its own is folded into its lemma.
- Q: When are computed frequencies valid? → A: Only for the active dictionary version, the current digests of both
  sources and the current rule versions.
- Q: Does one meaning on each side link WordNet to the dictionary? → A: No. Only the definition rule links.
- Q: Does `Serbia` keep a form labelled `Ijekavian`? → A: No.
- Q: Is a spelling seen elsewhere in the file evidence? → A: No. Only a counterpart for the same meaning is.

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

**Why this priority**: 25,724 translations tagged `Latin` and those tagged `Ekavian` or `Serbia` are dropped today.

**Independent Test**: Import a fixture that holds every label and pair case and compare the stored rows.

**Acceptance Scenarios**:

1. **Given** a translation tagged `Latin`, `Ekavian`, `Serbia` or `Serbian`, **When** the file is imported, **Then** it is stored for
   the script it is written in.
2. **Given** `mleko` and `mlijeko` for one meaning, **When** the file is imported, **Then** only `mleko` is stored.
3. **Given** `tijelo` alone for one meaning and `telo` beside `tijelo` for another, **When** the file is imported,
   **Then** `tijelo` stays for the first meaning and only `telo` is stored for the second.
4. **Given** `mlijeko` tagged `Ijekavian` and `Serbia`, **When** the file is imported, **Then** it is not stored.
5. **Given** a meaning with a Cyrillic form only, **When** the file is imported, **Then** its Latin spelling is stored, marked as
   derived and linked to its Cyrillic form, and that mark reaches the active dictionary.

**Measurable Acceptance Criteria**:

- **AC-US2-001**: All cases of the Serbian case table in [data-model.md](data-model.md) give the expected rows (unit test).
- **AC-US2-002**: No stored `sr-Cyrl` or `sr-Latn` row has a label that excludes it, and none has an ekavian counterpart listed
  for the same meaning (integration test).
- **AC-US2-003**: A derived form keeps its rule and Cyrillic form from import through lookup to activation, and adds nothing to
  the support count (integration test).

---

### User Story 3 - Queue words by frequency (Priority: P2)

The operator loads frequency data and gets English words in the order in which they should be processed.

**Why this priority**: Every later filling step starts from the most common words, including those the dictionary lacks.

**Independent Test**: Import fixture frequency files, build the queue, read it.

**Acceptance Scenarios**:

1. **Given** a frequent word that the dictionary lacks, **When** the queue is built, **Then** it is in the queue at its frequency.
2. **Given** a dictionary word without translations, and one translated into every language, **When** the queue is built, **Then**
   both are in the queue.
3. **Given** `runs` belongs only to `run`, and `saw` has its own meaning, **When** the queue is built, **Then** `runs` adds to `run`
   and `saw` stays a unit of its own.
4. **Given** a word without frequency, **When** the queue is read, **Then** it comes after all known words and shows `unknown`.
5. **Given** a source file with a new digest, **When** it is imported, **Then** the built queue is no longer used until it is
   built again; the same file imported again changes nothing.

**Measurable Acceptance Criteria**:

- **AC-US3-001**: The same inputs give a byte-equal queue in 10 of 10 builds (integration test).
- **AC-US3-002**: For the fixture, lemma values equal the sum of linear frequencies within 0.01 Zipf; no code adds Zipf values
  (unit test).
- **AC-US3-003**: Queue, report and lookup use computed values only when version, both digests and rule versions are current
  (integration test).

---

### User Story 4 - Know how complete the dictionary is (Priority: P2)

The operator sees how complete the known data are, per word, meaning and language.

**Why this priority**: The only existing number says that a word has one meaning in two languages. It hides all gaps.

**Independent Test**: Run the report on a fixture with known gaps.

**Acceptance Scenarios**:

1. **Given** an active dictionary and a current queue, **When** the operator asks for the first 1,000 words, **Then** the report
   shows each metric of [data-model.md](data-model.md) with its numerator and denominator.
2. **Given** no current queue, **When** the report is asked for, **Then** it stops with a clear message.

**Measurable Acceptance Criteria**:

- **AC-US4-001**: Every number equals the hand-counted fixture (integration test).
- **AC-US4-002**: The report states that it measures known meanings only and not correctness, and lists derived Latin forms and
  unverified Serbian forms separately (integration test).

---

### User Story 5 - Usual meaning first (Priority: P3)

A learner who types an English word sees its most frequent meaning first, where data exist.

**Why this priority**: Useful, but reliable data exist for about 5% of common words with several meanings.

**Independent Test**: Look up fixture words with and without a linked main meaning.

**Acceptance Scenarios**:

1. **Given** a word whose WordNet senses with the highest counts are linked, **When** it is looked up, **Then** those meanings come
   first among equally complete meanings, in count order.
2. **Given** the top sense is unlinked, or two top senses have equal counts, **When** the word is looked up, **Then** the order is
   exactly as before.
3. **Given** a word typed in another language, or no current queue, **When** it is looked up, **Then** frequency has no effect.

**Measurable Acceptance Criteria**:

- **AC-US5-001**: Lookup results for fixture words without a linked prefix, and for all words when no current build exists, are
  byte-equal with and without frequency data (integration test).

### Edge Cases

- `sr` and `zh` stand for "choose a script" and are not counted as languages in the report.
- A translation tagged both `Croatia` and `Serbia` is kept; one tagged `Ijekavian` is dropped whatever else it has.
- `ljekar` beside `lekar` for the same meaning is dropped. `vaseljena` alone is kept.
- A Cyrillic form with a letter outside the Serbian alphabet, or in mixed scripts, gets no derived Latin form.
- A new dictionary version, a changed source file or a new rule version makes the built queue stale until it is built again.
- Activation during a queue build: the finished build belongs to the old version and is stale.

## Requirements *(mandatory)*

### Functional Requirements

**Search keys**

- **FR-001**: Rule `lexeme-normalization/2` MUST decompose the key (NFD), remove U+0300 and U+0301 from Russian keys, and U+0300, U+0301,
  U+0304, U+030F and U+0311 from Serbian keys when they stand on a vowel or `r`, and compose it again (NFC). All other results of rule 1
  stay equal.
- **FR-002**: The display form and the normalized form that identifies a `Lexeme` MUST NOT change.
- **FR-003**: Forms with equal search keys and different normalized forms MUST stay separate rows and `Lexeme`s. Deduplication and
  combining MUST compare the match key, which equals the rule 1 search key.
- **FR-004**: An L0 row MUST store its search key where it differs from the match key; every new `Lexeme` MUST store its search key.
  Both are indexed. Activation MUST fill the key of older `Lexeme`s without changing identifiers.

**Serbian**

- **FR-005**: Rule `wiktextract-mapping/2` MUST accept `Latin` like `Roman`, and accept `Ekavian`, `Serbia` and `Serbian`.
- **FR-006**: It MUST drop a Serbo-Croatian form labelled Ijekavian, Ikavian, Kajkavian or Chakavian, whatever other labels it has.
  It MUST drop a form labelled Croatia, Croatian, Bosnia, Bosnian, Montenegro or Montenegrin unless `Serbia`, `Serbian` or
  `Ekavian` is also present.
- **FR-007**: It MUST drop a form when an ekavian counterpart ([data-model.md](data-model.md)), compared on the rule 2 search key in Latin
  letters, is listed for the same meaning. Spelling alone, and forms of other meanings, MUST NOT decide.
- **FR-008**: Where a meaning has an accepted Cyrillic form and no Latin form, the import MUST store the Latin spelling with rule
  `sr-cyrl-latn/1` and its Cyrillic form. The mark MUST reach the provenance of the active record, and activation MUST update it when a
  form changes between derived and listed (ADR 0003 section 8). Cyrillic is never derived.
- **FR-009**: The import report MUST count forms dropped by label and by pair, and derived forms. Kept forms are not called
  Croatian or ijekavian.

**Frequency**

- **FR-010**: The operator command MUST import the original Wordfreq and WordNet files in one transaction and refuse a file whose SHA-256
  differs from the given one. A file with the stored digest MUST change nothing; a file with a new digest replaces that source and, in the
  same transaction, removes all builds.
- **FR-011**: The queue MUST contain one unit per English search key that occurs in Wordfreq or as a dictionary headword of the active
  version. Presence of meanings or translations MUST NOT exclude a unit.
- **FR-012**: A form MUST be folded into a lemma only when all its dictionary senses are inflections of exactly one base word (its key by the
  English rule) that is a unit itself. The lemma value is the sum of the linear frequencies of the lemma, if listed, and its folded forms,
  labelled as calculated. Anything else stays a unit.
- **FR-013**: The order MUST be lemma value descending, then search key in byte order. Unknown values MUST be absent and come last.
- **FR-014**: A WordNet sense MUST be linked to a dictionary meaning only by rule `wordnet-link/1` ([research.md](research.md) R5).
  Everything else stays unresolved. A sense without a count is unknown, not zero.
- **FR-015**: WordNet counts MUST be stored and shown as counts of that source for one English word, never as frequency of a
  translation or of another language.
- **FR-016**: Lookup of an English word MUST order meanings by the linked prefix of [data-model.md](data-model.md), only between meanings
  equal in missing languages and native translation, and only for meanings whose English headword is the word whose meanings are shown.
- **FR-017**: A built queue MUST record the dictionary version, both source digests and the rule versions. Queue, report and lookup
  MUST use it only when all of them are current.
- **FR-018**: Frequency import and queue building MUST exclude each other. Queue building MUST read the active version after taking the
  lock, MUST delete only builds of other versions, and MUST stop when a source is not loaded. Activation MUST NOT wait for them.

**Report and operation**

- **FR-019**: The operator command MUST print the queue and the coverage report of [data-model.md](data-model.md) for the first N units.
- **FR-020**: "About the data" MUST list the loaded frequency sources with version and licence.
- **FR-021**: The runbook MUST describe frequency import, queue building, the report, rollback, and that production steps need
  separate owner approval.

### Key Entities

- **Frequency source**: one row per source with version label, file digest, licence and import time.
- **Form frequency**: English search key and its Zipf value.
- **Sense count**: WordNet sense with its count, or unknown.
- **Frequency build**: dictionary version, source digests and rule versions of one built queue.
- **Queue unit**: English search key, form and lemma values, position or the lemma it is folded into.
- **Meaning rank**: dictionary meaning, the linked WordNet sense, its count and its place in the linked prefix.

## Domain Model Impact *(mandatory)*

**Affected Concepts**: `Lexeme` gains a stored search key. `Sense`, `Concept` and `LearningUnit` do not change. Provenance gains the
derivation of a derived form.

**Invariants**:

- **DM-001**: Identity of a `Lexeme` stays (language, normalized form, subject type, category). The search key is never identity.
- **DM-002**: No migration, import or activation of this feature merges two `Lexeme`s or two `Sense`s.
- **DM-003**: Frequency and derivation never change the support count or the status of a record.
- **DM-004**: Unknown frequency is absent, never zero.
- **DM-005**: The same dictionary version, source files and rule versions give the same queue and report.
- **DM-006**: `concept_key` contains the English normalized form, category and gloss, so one meaning rank belongs to exactly one English
  word and meaning.

**Learning Subject Impact**: `word` and `expression`. `grammar_pattern` is not touched.

**LearningUnit Readiness**: Unchanged. A saved `Sense` whose form is now out of scope becomes `withdrawn` by the existing
rule and stays in the user's entry.

## Failure Modes *(mandatory)*

| ID | Trigger | Required Behavior | Data Integrity | Retry or Fallback | User-Visible Result |
|----|---------|-------------------|----------------|-------------------|---------------------|
| FM-001 | Source file differs from the given digest, or has a bad record | Abort | Old data unchanged | Operator fixes the file | None |
| FM-002 | Queue building is interrupted | Roll back | Old build unchanged | Run again | None |
| FM-003 | No current build | Lookup uses the old order; queue and report stop and say why | None | Build the queue | Lookup as before |
| FM-004 | New image, dictionary still imported under rule 1 | Marked forms are found only after a new import | Nothing is lost | Import and activate under rule 2 | Some words not found, as today |
| FM-005 | Activation interrupted | Existing rule 018 FM-012 | Old version and keys stay | Run again | None |
| FM-006 | Previous image after rollback | It writes and reads the old columns; new columns stay | No row lost | Runbook rollback | As before this feature |
| FM-007 | Frequency import and queue build at once | The second waits | One wins at a time | None | None |
| FM-008 | Activation during a queue build | The build commits for the old version and is stale | None | Build again | Lookup as before |
| FM-009 | Queue build with a source not loaded | Stop with the reason | None | Import the source | None |

## Contract and Compatibility Impact *(mandatory)*

**External Consumers**: Web, later Android and iOS. No HTTP contract changes. `listDataSources` returns more items of the
existing shape, and `meanings` may come in another order, which the server already owns.

**Canonical Contract Sources**: `specs/018-vocabulary-core/contracts` stays as is. The operator command line is described in
[contracts/README.md](contracts/README.md).

**Schema and Consumer Versions**: Vocabulary API `v1` unchanged.

**Breaking Change Policy**: None needed. Primary keys and the columns read or written by the previous image do not change
([research.md](research.md) R9).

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

**Time Source**: PostgreSQL time for import and build times.

## Security, Privacy, and Child Safety *(mandatory)*

**Authentication and Authorization**: No new route. Operator commands use the existing role `lewo_knowledge_import`. The runtime
role only reads builds, meaning ranks and the list of sources.

**Ownership and Input Validation**: Archive members, records and strings are bounded in size; numbers are range-checked. A
record over 64 KiB is refused.

**Abuse Controls**: Unchanged.

**Data Rights**: No personal data. Source data are replaced on import. Builds of inactive dictionary versions are deleted
when a new one is built, and with their dictionary version.

**Child, Parent, and Teacher Access**: N/A, the service is adult-only.

**Separate Child Threat and Privacy Analyses**: N/A, no child data.

**Voice and Generated Content**: N/A, none.

**AI Prompt Data**: N/A, no AI.

## Observability Requirements *(mandatory)*

**Structured Logs**: One audit line per frequency import and queue build: source, version, digest, counts, duration. No typed text.

**Metrics**: No new metric. The existing lookup metrics cover the changed path.

**Distributed Traces**: Unchanged.

**Required Outcomes**: Import counts, dropped and derived Serbian forms, linked and unresolved senses, coverage.

## AI and Infrastructure Cost Impact *(mandatory)*

**AI Capabilities**: N/A, no AI. The same holds for stages, schemas, evaluation gate, judges and provider replacement.

**Canonical Data Boundary**: Records stay `candidate`. Nothing is promoted.

**Paid-Operation Attribution**: N/A, no paid operation.

**Cost Budget**: No paid service. Additional storage at most 200 MB. Dictionary import stays within 60 minutes, frequency import
and queue building each within 10 minutes.

## Experiment Impact *(mandatory)*

**Feature Flags**: The existing `LEWO_VOCABULARY_ENABLED`. No new flag; without a current build lookup behaves as before.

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
| Ordinary words dropped as ijekavian (FR-007) | Unit case table with `polje`, `tijelo` in two meanings, `vaseljena` |
| Derivation lost or counted as support (FR-008, DM-003) | Integration from import to activation, both directions of change |
| Frequency added as logarithms, wrong folding (FR-011..013) | Unit tests and the six queue cases of the owner |
| Stale frequency used (FR-017, FR-018) | Integration: digest, version, rule and concurrency cases |
| Wrong meaning first (FR-014, FR-016) | Unit cases for links and the prefix; lookup with and without data |
| Previous image breaks (FM-006) | Integration with the previous image's statements on the new schema; rollback rehearsal on the stand |
| Migration on existing data | Migration replay, role grants |
| Module boundaries | Existing architecture tests |

Omitted: AI evaluation, load test and browser tests, because there is no AI and no changed screen; SC-004 measures lookup time.

## Migration Requirements *(mandatory)*

- Additive migrations in band 6xxx. Only nullable columns, new indexes and new tables; no key changes.
- No migration rewrites dictionary or user data. New search keys come from a new import and activation.
- The first activation under rule 2 SHOULD use the same pinned file as the active version, so that only rules change.
- Rollback: the previous image runs on the new schema. The runbook names the steps ([research.md](research.md) R9).
- Order: test stand first. Production import and activation are not part of this feature.

## Success Criteria *(mandatory)*

### Measurable Outcomes

The pinned list is the 018 list of 1,000 words, rebuilt by its documented method from a file pinned in
[quickstart.md](quickstart.md). All criteria are measured on the pinned dictionary file.

- **SC-001**: At least 99% of the unmarked spellings of Russian and Serbian translations of the pinned list find their meaning by search.
- **SC-002**: `sr-Latn` covers at least as many meanings as `sr-Cyrl`.
- **SC-003**: The 018 measure on the pinned list (set en, ru, fr) stays at 95% or higher; it was 95.5%.
- **SC-004**: p95 of a repeated lookup is at most 20% slower than before the change, for `en`, `ru` and `sr-Cyrl`.
- **SC-005**: No identifier or user entry changes, except senses that FR-006 or FR-007 withdraws, which are counted.
- **SC-006**: Dictionary import at most 60 minutes; frequency import and queue building at most 10 minutes each.
- **SC-007**: The feature adds at most 200 MB to the database.

## Assumptions

- Frequency lists measure spoken and written English in general, not the needs of one learner.
- The source does not label every ijekavian form. Unlabelled, unpaired forms stay; Feature B checks them automatically.
- WordNet counts are SemCor observations for one English word. Counts of one word's senses are compared across parts of speech.
- The accuracy of `wordnet-link/1` is not measured, because no labelled data exist and no person or LLM may label them here.
