# Feature Specification: Regional Spelling Variants

**Feature Branch**: `027-spelling-variants`

**Created**: 2026-12-24

**Status**: Draft

**Input**: Owner brief of 2026-12-24 "Wiktionary Orthographic Variant Resolution", variant A of the Wikidata Lexemes research of
2026-12-23. Use the links between spellings that the pinned Wiktionary file already holds and that the import skips.

**Normative sources**: Constitution 2.0.0; ADRs 0001, 0003 (with 021 ADR 0001), 0004; specifications 018, 020–025, valid except where
named here. This feature extends 025 FR-001 and FR-003. The lookup contract of 025 (FR-004 to FR-006) is reused unchanged. No ADR change.

## Background

`honour`, `colour` and `favorite` have no translations in the source, which keeps them at `honor`, `color` and `favourite`. Feature 025
follows such a link only when the sense is tagged `alternative` or `abbreviation`. The source tags regional spellings otherwise, or gives no
structured link at all: `honour` holds only the text "British, Canadian, Commonwealth, and Ireland standard spelling of honor."
[research.md](research.md) holds the causes, the tag counts and the forecast: 36 words of the first 10,000 and 339 (word, language) pairs in
11 language variants.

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
- **AC-US1-003**: **Given** `colours` is an inflection of `colour`, **When** it is looked up, **Then** the meanings of `color` are returned.
- **AC-US1-004**: **Given** `grey` has a meaning of its own that is not a link, **When** it is looked up, **Then** that meaning stays in the
  list after those of `gray`.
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
- The target differs only in letter case (`Nato`, `NATO`): no link is stored.

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001**: Links accepted by 025 FR-001 MUST stay as they are. Any other English sense MUST get a link only when its definition matches the
  whole template of [data-model.md](data-model.md#spelling-template), its tags pass the closed list there, and FR-003 holds.
- **FR-002**: When the sense has `alt_of`, the first word of `alt_of` is the target and the definition MUST name the same word. Otherwise the
  target is read from the definition, and only when nothing but an optional quoted explanation and a full stop follows it.
- **FR-003**: The target MUST be an English headword of the same file with at least one sense in the same lexical category, and its match key
  MUST differ from that of the headword. The check MUST NOT depend on the order of lines.
- **FR-004**: A tag outside the closed list MUST refuse the link. The import report MUST count links stored by each new rule and refusals by
  reason.
- **FR-005**: Each link MUST store the identifier of the rule that produced it, next to the definition already stored with the sense.
- **FR-006**: The mapping rule MUST become `wiktextract-mapping/5`. Concept keys, base forms, the frequency queue and meaning ranks MUST NOT
  change. No `Sense`, `Concept` or translation is created from a link.
- **FR-007**: Importing the same file twice MUST give equal rows and equal counts.
- **FR-008**: A repeatable measurement MUST call the real lookup for the first N queue words and each report language, and a comparison MUST
  report the values of AC-US2-001 and list every regression.

## Domain Model Impact *(mandatory)*

**Affected Concepts**: None. A link is a property of an L0 source row that lookup uses to find another word.

**Invariants**:

- **DM-001**: The set of concept keys, translations and base forms of an import under rule 5 equals that under rule 4.
- **DM-002**: A saved entry belongs to the `Concept` of the chosen meaning, as before.

## Failure Modes *(mandatory)*

| ID | Trigger | Required Behavior | Data Integrity | Retry or Fallback | User-Visible Result |
|----|---------|-------------------|----------------|-------------------|---------------------|
| FM-001 | The target check fails in the database | Abort the import | Transaction rolls back, no version | Operator repeats | None; the active version serves |
| FM-002 | The source changes its wording | No match, no link | Nothing wrong stored | Counts in the report show the drop | Result as before 027 |
| FM-003 | Reading links fails at lookup | As 025 FM-001 | Nothing stored | Next lookup | Result of the typed form |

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
| Wrong links (FR-001, FR-002, FR-004) | Mapping tests: each accepted label, look-alike texts, each refused category, unknown tag |
| Missing or incompatible target, line order (FR-003) | Import integration with both line orders |
| Real records (AC-US1) | Fixture of trimmed real records for the nine pairs of the brief, import and lookup |
| Loops, depth, several targets, own meanings | Lookup integration |
| Determinism, no semantic change (FR-006, FR-007, DM-001) | Two imports compared; queue and ranks compared |
| 025 regression | All existing 025 tests unchanged |
| Previous image | Existing `knowledge_previous_image` |
| Measurement (FR-008) | Fixture run of the runner and the comparison |

Omitted: browser, load and AI tests, because no screen, query or model changes. Lookup time is measured under SC-004.

## Migration Requirements *(mandatory)*

One additive migration, 6013. Links appear after the same pinned file is imported under a new label, activated and ranked. Rollback: the
previous image ignores the column; activating a rule 4 import restores the earlier results.

## Success Criteria *(mandatory)*

### Measurable Outcomes

All on the pinned file (SHA-256 `5ff2c072…b5291`) in a local database.

- **SC-001**: The real lookup covers more (word, language) pairs of the first 10,000 words than under rule 4. The forecast is 339 pairs of 36
  words; every difference from it is explained word by word.
- **SC-002**: 0 regressions: no pair covered under rule 4 loses its translation.
- **SC-003**: Concept keys, translations, queue units and meaning ranks are equal under both rules (row count and digest of ordered rows).
- **SC-004**: p95 of a repeated lookup for `en`, `ru` and `sr-Cyrl` is at most 20% slower and the import at most 10% slower than under rule 4
  on the same machine.
- **SC-005**: Every new link of the pinned file matches the template; a review of all distinct labels and refusals finds no category
  outside [data-model.md](data-model.md).

## Assumptions

- Coverage says that a translation exists, not that it is linguistically correct.
- The number 251 of the research is a forecast for 8 languages, not a target.
- Release follows the usual owner approval; nothing here activates a version on `lewo.app`.
