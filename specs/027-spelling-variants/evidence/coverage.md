# Acceptance run on the pinned dictionary

Date: 2026-12-24. A: `351b61c` (`main` with 028, `wiktextract-mapping/4`). B: `f13b811` (`wiktextract-mapping/5`). Both imported the pinned file
(SHA-256 `5ff2c072…b5291`) into empty databases of a separate local PostgreSQL 19 cluster. No step touched `test` or production.

| Criterion | Result | Status |
|---|---|---|
| SC-001 | 336 new (word, language) pairs of 35 words in the first 10,000; exactly the forecast words | PASS |
| SC-002 | 13,303 words × 11 native languages, native only and all 11 requested: no lost meaning, translation or coverage | PASS |
| SC-003 | A and B differ only in new links; two imports under rule 5 are equal | PASS |
| SC-004 | See [H](#h-performance). One of five time ratios was above the limit in the prescribed run and was not confirmed by a longer one | PASS, with a note |
| SC-005 | 1,370 of 1,370 links match the template; labels, endings and refusals reviewed | PASS |

## A. Root cause

The source marks regional spellings in two ways that 025 skips: a structured link with region tags instead of `alternative` (`favorite`), or
only the definition text (`honour`). [Research](../research.md) has the counts.

## B. Mapping policy

The closed template, the tag groups, the table for structured links and the Oxford condition are in [data-model.md](../data-model.md). Counters
of the import, all equal to the expected values:

| Stored | | Refused | |
|---|---|---|---|
| `spelling_alt_of` | 837 | `spelling_unsupported_ending` | 17 |
| `spelling_gloss` | 533 | `spelling_refused_tag` | 14 |
| | | `spelling_existing_link` | 6 |
| | | `spelling_oxford_form`, `spelling_other_category` | 4 each |
| | | `spelling_ambiguous_link` | 2 |
| | | `spelling_same_word` | 1 |
| | | malformed, mismatch, missing target | 0 |

The stored links have 75 distinct labels, all built from the listed regions, and four endings: full stop 1,343, nothing 10, a quoted explanation with
full stop 16 and without 1.

## C. Architecture

Reused: L0 store, `alternative_of`, the lookup of 025 and 028, import transaction, activation, ranking. New: one nullable column with the rule of a
link, one template shared by import and note rule, holding candidate rows until the last line. Unchanged between A and B: `lookup.rs`,
`join_result.rs`, `combine.rs`, `lookup_store.rs`, `knowledge_repository.rs`, `wiktionary_source.rs`. No ADR change.

## D. Implementation

T001–T021, accepted one by one in Temporal. Product code: 12 files in `backend/crates/knowledge` and `backend/migrations`, among them migration
`6013_l0_alternative_rule.sql`, `domain/spelling_template.rs`, `wiktextract/spelling.rs`, `import_snapshot.rs`, `form_note.rs`. Rules:
`wiktextract-mapping/5`, `spelling-alt-of/1`, `spelling-gloss/1`.

## E. Coverage

Covered words of the first 10,000 queue words (real lookup, native language only):

| Language | A | B | New | by `alt_of` | by definition |
|---|---|---|---|---|---|
| `ru` | 9,164 | 9,196 | 32 | 13 | 19 |
| `fr` | 9,095 | 9,127 | 32 | 13 | 19 |
| `it` | 8,737 | 8,767 | 30 | 13 | 17 |
| `pt-BR` | 9,012 | 9,044 | 32 | 13 | 19 |
| `pt-PT` | 9,008 | 9,040 | 32 | 13 | 19 |
| `ar` | 7,730 | 7,761 | 31 | 12 | 19 |
| `he` | 6,834 | 6,863 | 29 | 12 | 17 |
| `sr-Cyrl` | 5,946 | 5,974 | 28 | 12 | 16 |
| `sr-Latn` | 6,707 | 6,735 | 28 | 12 | 16 |
| `zh-Hans` | 8,580 | 8,611 | 31 | 14 | 17 |
| `zh-Hant` | 8,580 | 8,611 | 31 | 14 | 17 |
| Sum | | | 336 | 141 | 195 |

First 1,000 words: no change. First 3,000: 3 words in each language, 33 pairs. All measured words: 9,376 pairs of 1,772 words.
For `ru`, `honour`, `colour`, `colours`, `behaviour`, `organisation`, `realise`, `grey`, `favorite` and `kilometer` now have translations.

## F. Semantic safety

- Senses, concept keys, translations, base forms, 025 links, queue and ranks have equal row counts and digests in A and B (1,947,261 senses,
  970,495 translations, 136,051 links). No `Sense`, `Concept` or translation comes from a link.
- Meanings of the other spelling keep their own word: `colours` shows `color` first and its own "Flag denoting the nationality of a vessel" last.
- Every new link repeats a relation that the source states in full.

## G. Regression

| Comparison | Lost meanings, translations, coverage | Structural notes removed | First meaning changed |
|---|---|---|---|
| A → B, native language only | 0 | 10,834 | 0 where covered before; 9,376 newly covered |
| A → B, all 11 requested | 0 | 21,294 | 0 where covered before; 19,325 elsewhere |
| Control: A → B without new links, both sets | 0 | 0 | 0 |

The area of influence of the real import has 3,348 words, 12 fewer than [R12](../research.md#r12-area-of-influence): FR-009 leaves `dike`, `rigor`, `saber`, `tranquility` and
their forms without a new link. These 12 words were looked up separately and are equal in A and B. All 15 words of
[R9](../research.md#r9-a-new-link-can-push-out-a-025-link) were checked one by one: `grey` gains all 11 languages,
`coloured` and `anglicized` 3 each, the rest stay as they are.

| Suite | Result |
|---|---|
| `cargo test --workspace` | 2,290 passed, 0 failed, 3 ignored (they need the real database or result files; used in this run) |
| `vitest run`, `vue-tsc`, `cargo fmt`, `clippy`, `verify-generated.sh` | passed |
| Playwright browser tests | not run; no screen code changed |

## H. Performance

| Import | A | B |
|---|---|---|
| Time, two runs each in the order A B B A | 137, 127 s | 128, 127 s |
| Peak resident memory | 70, 70 MB | 73, 71 MB |

These imports started from databases without another dictionary version. With one, the import of B did not finish on the test stand on
2026-12-25 and was stopped. [Feature 029](../../029-import-link-statistics/evidence/import-with-active-version.md) fixed this and repeated
the measurement with an active version.

Lookup, 200 words per group, one connection, median of three p95 values as SC-004 prescribes:

| Group | A | B | Ratio |
|---|---|---|---|
| Direct, `en` | 30.3 ms | 30.8 ms | 102% |
| Direct, `ru` | 6.7 ms | 7.4 ms | 110% |
| Direct, `sr-Cyrl` | 4.6 ms | 5.7 ms | **123%, limit 120%** |
| Existing fallback, `en` | 56.3 ms | 58.0 ms | 103% |
| New spelling fallback, `en` | 13.6 ms (no translation) | 25.0 ms | 43% of the existing fallback |

The `sr-Cyrl` values of single rounds ran from 3.8 to 6.0 ms. A repeat with 15 rounds, which also measured the control without new links, gave
`sr-Cyrl` 4.46 ms for A, 4.45 ms for B (100%) and 4.30 ms for the control, and `ru` 7.53 and 7.35 ms (98%). A direct lookup in these languages
reads no link. The excess is therefore taken as noise.

## I. Operational instructions

Import, activation, ranking, expected counters and rollback: sections "Импорт по правилу 5" and "Откат образа 027" of the
[runbook](../../../deploy/ansible/knowledge-import-runbook.md). Repeating this run: [quickstart](../quickstart.md).

**Rollback rehearsal.** In a copy of B, already used for lookups, the baseline program imported the file as `enwiktionary-2026-10-01-r4-back`
(129 s), activated it after `ANALYZE` (27 s) and ranked it (53 s), on the schema with migration 6013. The SC-003 digests equal those of A. All
36,828 results of the area (3,348 words, 11 languages, all requested) are identical to A, also in order; `colour` has no Russian translation again.

## J. Remaining gaps

- 20,271 of 110,000 pairs of the first 10,000 words stay without a translation; 580 words have none in any language, mostly contractions (`you're`),
  numbers and names. `mom` is among them: the source gives it no link of this kind.
- `defence` has no link to `defense` in the source and stays without translation.
- Refused although the wording looks alike, for example `enquiry` ("British form of inquiry"), `pyjamas` ("UK standard form of pajamas"),
  `standarise`, `sanitary towel`. "Form of" does not prove a spelling. None of the refused words is a gap in all languages of the first 10,000.
- `saber`, `dike`, `rigor` and `tranquility` keep their 025 link by FR-009, although the regional spelling would be the better one for some of them.

## K. Multi-source lifecycle findings

Registered in [docs/multi-source-lifecycle-findings.md](../../../docs/multi-source-lifecycle-findings.md), not fixed here.

## Known limits

Low-risk review notes that stay open: the comparison test matches the owner of a link by lower case, not by Unicode folding, and its summary leaves
out a language without any line; three test-coverage gaps. None affects this run: it lists no loss and has a line for every pair.
