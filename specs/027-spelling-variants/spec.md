# Feature Specification: Regional Spelling Variants

**Feature Branch**: `027-spelling-variants`

**Created**: 2026-12-24

**Status**: Implemented and accepted by the owner on 2026-12-25 after the [acceptance run](evidence/coverage.md). Merging, and each activation of a
dictionary version on `test` or `lewo.app`, needs a separate approval

**Input**: Owner brief of 2026-12-24 "Wiktionary Orthographic Variant Resolution", variant A of the Wikidata Lexemes research of
2026-12-23. Use the links between spellings that the pinned Wiktionary file already holds and that the import skips.

**Normative sources**: Constitution 2.0.0; ADRs 0001, 0003 (with 021 ADR 0001), 0004; specifications 018, 020–025, valid except where
named here. This feature extends 025 FR-001 and FR-003. The lookup contract of 025 (FR-004 to FR-006) is reused as 028 amends it. No ADR change.

## Background

`honour`, `colour` and `favorite` have no translations in the source, which keeps them at `honor`, `color` and `favourite`. Feature 025
follows such a link only when the sense is tagged `alternative` or `abbreviation`. The source tags regional spellings otherwise, or gives no
structured link at all: `honour` holds only the text "British, Canadian, Commonwealth, and Ireland standard spelling of honor."
[research.md](research.md) holds the causes, the tag counts and the forecast: 35 words of the first 10,000 and 336 (word, language) pairs in
11 language variants.

## Owner decisions of 2026-12-24

- **D1. A new link pushes out a 025 link: approved.** FR-009 protects results that lookup already gives. It compares the normalized match key
  of the existing 025 target with that of the new candidate target. Keeping the 025 link does not confirm that it is linguistically correct:
  `saber` → `lightsaber` stays because it is served today, not because it is the better link
  ([research R9](research.md#r9-a-new-link-can-push-out-a-025-link)).
- **D2. The lookup replaces a word's own meanings: fix lookup first, in a separate feature.** SC-002 stays strict. There is no exception for
  lost own meanings of an inflected form or for their translations into other languages
  ([research R10](research.md#r10-meanings-replaced-by-the-unchanged-lookup-order)). That feature is 028.

### Resynchronization with 028 (done on 2026-12-24)

028 is released. The links of this feature were measured again with its lookup on all 3,360 words of the area and 11 languages
([research R13](research.md#r13-measured-again-with-the-lookup-of-028)):

- strict SC-002 holds: no meaning, translation or coverage is lost; only structural notes go;
- the forecast stays 336 pairs of 35 words in the first 10,000, and is still a forecast;
- FR-009 is still needed: without it 10 words lose meanings;
- new: FR-011, because 028 does not know the wording of the new links.

## Scope

**In scope**: A closed rule for regional spellings, the check of the target word at import, the rule that produced each link, the measurement
through the real lookup, the import runbook.

**Out of scope**: Wikidata and any other new source, AI, `knowledge-combining/1`, the order and depth of lookup, translated glosses, links
derived from similar letters, production steps. Multi-source defects found by the research are registered in
[docs/multi-source-lifecycle-findings.md](../../docs/multi-source-lifecycle-findings.md) and not fixed here.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - A regional spelling gives the translations of the other spelling (Priority: P1)

**Why this priority**: A learner who types `colour` gets English definitions only, while the dictionary holds the translation.

**Independent Test**: Import the fixture of real records and look up `honour`, `favorite` and `colours` with native language `ru`.

**Acceptance Scenarios**:

- **AC-US1-001**: **Given** `honour` links to `honor` only in its definition, **When** it is looked up with native language `ru`, **Then** the
  meanings of `honor` come first with a Russian cue and name the word `honor`.
- **AC-US1-002**: **Given** `favorite` has a structured link tagged `US` and `standard`, **When** it is looked up, **Then** the meanings of
  `favourite` are returned.
- **AC-US1-003**: **Given** `colours` is an inflection of `colour`, **When** it is looked up, **Then** the
  translated meanings of `color` come first, its own meaning "Flag denoting the nationality of a vessel" stays in the list, and "plural of colour"
  is not listed.
- **AC-US1-004**: **Given** `grey` has a meaning of its own that is not a link, **When** it is looked up, **Then** that meaning stays in the
  list, after the translated meanings of `gray`.
- **AC-US1-005**: **Given** `defence` has its own meanings and no link in the source, **When** it is looked up, **Then** the result is the same
  as before this feature.

### User Story 2 - The owner sees the measured gain (Priority: P2)

**Why this priority**: The forecast comes from scripts. The decision to release needs numbers from the real lookup.

**Independent Test**: Run the measurement on a fixture database before and after links exist and compare the two outputs.

**Acceptance Scenarios**:

- **AC-US2-001**: **Given** one pinned file imported under rule 4 and then under rule 5, **When** the first 1,000, 3,000 and 10,000 queue words
  are looked up for each of the 11 report languages, **Then** the comparison shows for each language the coverage before and after, the newly
  resolved words, the added translations, the regressions and the share of each rule.

### Edge Cases

- The target is missing from the file or has no entry in the same lexical category: no link is stored and the import counts it.
- The target is on a later line than the word: the check runs after the last line, so the order of lines does not matter.
- Two spellings name each other (`meter`, `metre`): one link step is followed, so lookup ends.
- A chain needs two link steps: the second is not followed, as in 025.
- A word links to several words: at most three are tried in the order of 025 FR-004.
- A new link would move ahead of a translated 025 target, or push it out of the three: the new link is not stored (FR-009).
- The definition goes on after the target ("spelling of defense attorney" with `alt_of` `defense`): no link is stored.
- The structured link is damaged or names several words: no link is stored, and the definition is not used instead.
- The target differs only in letter case (`Nato`, `NATO`): no link is stored.

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001**: Links accepted by 025 FR-001 MUST stay as they are. Any other English sense MUST get a link only when its whole definition
  matches the template of [data-model.md](data-model.md#spelling-template), including the condition for "Oxford … form of", its tags pass
  the closed list there, and FR-002, FR-003 and FR-009 hold.
- **FR-002**: The target MUST be read from the definition by one grammar. After the target only a quoted explanation and a full stop MAY
  follow; both are optional. When the sense has `alt_of`, it MUST name exactly one word and that word MUST be the target. A malformed,
  ambiguous or differing `alt_of` MUST refuse the link and MUST NOT be treated as absent. The table in
  [data-model.md](data-model.md#structured-links) is normative.
- **FR-003**: The target MUST be an English headword of the same file with at least one sense in the same lexical category, and its match key
  MUST differ from that of the headword. The check MUST NOT depend on the order of lines.
- **FR-004**: A tag outside the closed list MUST refuse the link. The import report MUST show the counters of
  [data-model.md](data-model.md#import-counters): each candidate counts once, and a sense that is no candidate is not counted.
- **FR-005**: Each link MUST store the identifier of the rule that produced it, next to the definition already stored with the sense.
- **FR-006**: The mapping rule MUST become `wiktextract-mapping/5`. Concept keys, translations, base forms, the frequency queue and meaning
  ranks MUST NOT change. No `Sense`, `Concept` or translation is created from a link.
- **FR-007**: Importing the same file twice MUST give the same logical rows, as defined in SC-003, and the same counters. Version identifiers,
  labels and times differ.
- **FR-008**: A repeatable measurement MUST call the real lookup for the first N queue words and for every word of the area of influence, and
  record each meaning, translation and fallback target by its logical identity
  ([data-model.md](data-model.md#logical-identity-for-comparisons)). A comparison MUST report the values of AC-US2-001 and every added and
  removed meaning and translation.
- **FR-009**: A new link MUST NOT be stored for a word that has a 025 link to a word with another match key than the candidate target, when that
  025 target has at least one translation in the same file. Both keys are match keys of `lexeme-normalization/2`. The rule protects served
  results; it does not rate either link.
- **FR-010**: The import MUST hold back at most the number of rows stated in [data-model.md](data-model.md#import-limits) and check targets in
  batches of the stated size. Above the limit it MUST stop without leaving a version.

- **FR-011**: A meaning without translation, whose sense has a link to a full word and whose whole definition is the template with that word as
  its target, MUST be a structural note in the sense of 028 FR-002. Import and note rule MUST use the same template. Which other meanings are notes MUST NOT
  change.

## Domain Model Impact *(mandatory)*

**Affected Concepts**: None. A link is a property of an L0 source row that lookup uses to find another word.

**Invariants**:

- **DM-001**: Concept keys, translations and base forms of an import under rule 5 equal those under rule 4, and so do the 025 links.
- **DM-002**: A saved entry belongs to the `Concept` of the chosen meaning, as before.

## Failure Modes *(mandatory)*

| ID | Trigger | Required Behavior | Data Integrity | Retry or Fallback | User-Visible Result |
|----|---------|-------------------|----------------|-------------------|---------------------|
| FM-001 | The target check fails in the database | Abort the import | Transaction rolls back, no version | Operator repeats | None; the active version serves |
| FM-002 | The source changes its wording | No match, no link | Nothing wrong stored | The counters of FR-004 show the drop, except when the `head` itself changes: then `spelling_alt_of` and `spelling_gloss` fall | Result as before 027 |
| FM-003 | Reading links fails at lookup | As 025 FM-001 | Nothing stored | Next lookup | Result of the typed form |
| FM-004 | More held rows than the limit of FR-010 | Stop the import and name the limit | Transaction rolls back, no version | Owner reviews the file and the limit | None; the active version serves |

## Contract and Compatibility Impact *(mandatory)*

No HTTP, TypeSpec or command-line change; the import report gains counters. The new column is nullable, so the previous image keeps working
on the new schema, and a version imported under rule 4 serves as before.

## Offline Behavior *(mandatory)*

Unchanged: lookup already needs the server, and no client operation changes.

## Security, Privacy, and Child Safety *(mandatory)*

No new privilege: the import role has no `UPDATE` on the L0 tables and gets none. No user data is read or stored. The definition text is
untrusted input: it is matched against a closed template within the existing length limits, never executed or followed as a URL. No child data.

## Observability Requirements *(mandatory)*

Import counters of FR-004 appear in the operator report. Runtime signals are unchanged.

## AI and Infrastructure Cost Impact *(mandatory)*

No AI, no paid service, no external request.

## Experiment Impact *(mandatory)*

None: the change is a data correction without variants.

## Accessibility and Localization *(mandatory)*

The page of 025 FR-006 already names the word of each meaning in every UI locale. No text changes.

## Test Strategy *(mandatory)*

| Risk or requirement | Test |
|---|---|
| Wrong links (FR-001, FR-002, FR-004) | Mapping tests: each accepted label and ending, each refused ending, look-alike texts, unknown tag, Oxford form |
| Target cut out of a longer expression (FR-002) | Mapping tests: `defense` with "defense attorney", a target that is a prefix of another word, an unsupported qualifier, a further statement, a differing `alt_of` |
| Damaged structured link (FR-002) | Mapping tests: absent, empty, blank item, one name twice, two names |
| A 025 target pushed out (FR-009, SC-002) | Import and lookup: a new link that would come first, and one that would be the fourth target |
| Same number of translations, other content (FR-008) | Comparison test: one translation replaced by another |
| Memory and size (FR-010) | Import unit test at the limit and one above it |
| Missing or incompatible target, line order (FR-003) | Import integration with both line orders |
| Real records (AC-US1) | Fixture of trimmed real records for the nine pairs of the brief, import and lookup |
| Loops, depth, several targets, own meanings | Lookup integration |
| Note rule and import disagree (FR-011) | Unit tests of the shared template; a definition that goes on stays an own meaning |
| Determinism, no semantic change (FR-006, FR-007, DM-001) | Two imports compared; queue and ranks compared |
| 025 regression | All existing 025 tests unchanged |
| Previous image | Existing `knowledge_previous_image` |
| Measurement (FR-008) | Fixture run of the runner and the comparison |

Omitted: browser, load and AI tests, because no screen, query or model changes. Lookup time is measured under SC-004. Rollback is rehearsed
in the quickstart.

## Migration Requirements *(mandatory)*

One additive migration, 6013. Links appear after the same pinned file is imported under a new label, activated and ranked. Rollback has two
independent parts:

- **Image**: the previous image runs on the schema with 6013 and ignores the new column. This alone does not change results: the new links are
  in `alternative_of`, which it reads.
- **Results of rule 4**: the previous image imports the same file under a new label, activates it and ranks. A replaced version cannot be
  activated again.

## Success Criteria *(mandatory)*

### Measurable Outcomes

All on the pinned file (SHA-256 `5ff2c072…b5291`) in a local database.

- **SC-001**: The real lookup covers more (word, language) pairs of the first 10,000 words than under rule 4. The forecast is 336 pairs of 35
  words; every difference from it is explained word by word.
- **SC-002**: 0 regressions on the first 10,000 queue words and on every word of the area of influence
  ([research R12](research.md#r12-area-of-influence)), with only the native language requested and with all 11. For each word and native
  language, compared with rule 4:
  1. a covered pair stays covered;
  2. every meaning served before is still served;
  3. every translation of these meanings is still served;
  4. a result that came from the typed form itself keeps all of the above, and so does a result that came through a 025 link.

  Two changes are no regression: another order where the native language had no translation before, and the removal of a structural note as 028
  FR-003 and FR-011 define it. Both are counted in the report. Any other loss fails the criterion.
- **SC-003**: Rule 5 differs from rule 4 only in links. The row count and the SHA-256 of these columns, one row per line in the stated byte
  order (`COLLATE "C"`), are equal:

  | Rows | Columns | Order |
  |---|---|---|
  | `l0_entry_senses` | `sense_key`, `lang`, `lookup_key`, `display_form`, `pos`, `gloss`, `concept_key`, `base_form` | `sense_key` |
  | 025 links: rows whose rule is `alt-of/1` or, under rule 4, any link | `sense_key`, `alternative_of` | `sense_key` |
  | `l0_translations` | `concept_key`, `lang`, `lookup_key`, `display_form`, `variant_tags`, `position`, `search_key`, `derivation`, `derived_from` | all columns |
  | `queue_units` | `lookup_key`, `display_form`, `form_zipf`, `lemma_zipf`, `position`, `folded_into` | `lookup_key` |
  | `meaning_ranks` | `concept_key`, `english_key`, `wordnet_sense_key`, `tag_count`, `prefix_rank` | all columns |

  Two imports under rule 5 are equal in the same columns and in `alternative_of` and `alternative_rule`. `source_version_id`, labels, statuses
  and times are excluded.
- **SC-004**: Measured on the same machine with one connection, after the warm-up, in three rounds that alternate between A and B; the median of
  the three p95 values counts:
  1. direct lookup (the typed form has the translation), typed in `en`, `ru` and `sr-Cyrl`: B at most 20% slower than A;
  2. existing fallback (base word or 025 link), typed in `en`: B at most 20% slower than A;
  3. new spelling fallback, typed in `en`: at most 20% slower than the existing fallback of B. Under A these words have no translation, so their time there
     is reported and not compared.

  The import is at most 10% slower than under rule 4, and its peak resident memory at most 50 MB higher.
- **SC-005**: Every new link of the pinned file matches the template; a review of all distinct labels, endings and refusals finds no
  category outside [data-model.md](data-model.md).

## Assumptions

- Coverage says that a translation exists, not that it is linguistically correct.
- The number 251 of the research is a forecast for 8 languages, not a target.
- The full measurement on the pinned file is a gate: it runs after the tasks are accepted and before the feature is accepted or any version is
  activated on `test` or `lewo.app`.
- Release follows the usual owner approval; nothing here activates a version on `lewo.app`.
