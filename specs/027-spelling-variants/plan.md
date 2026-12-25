# Implementation Plan: Regional Spelling Variants

**Branch**: `027-spelling-variants` | **Date**: 2026-12-24 | **Spec**: [spec.md](spec.md)

## Summary

A pure function reads a definition, its structured link and its tags and returns a target with the rule that found it, or the reason of a refusal. The mapping attaches it to the sense as a
candidate. The import holds such senses until the last line, checks the targets and stores the link with its rule. The note rule of 028
learns the same template; the rest of lookup and the page stay as they are. The comparison test of 028 measures the real lookup before and after.

**Status**: Resynchronized with 028 on 2026-12-24. Implementation allowed by the owner on the same day.

## Technical Context

Rust 1.100.1; PostgreSQL 19; module `knowledge`; tests in `lewo_tests`. No new dependency. No web change.

## Constitution Check

Checked before research and after design.

| Principle area | Status | Evidence |
|---|---|---|
| Domain model | PASS | DM-001, DM-002; links stay in L0 |
| TypeSpec contracts, backend-driven UI | N/A – no external contract or screen changes | [contracts](contracts/README.md) |
| Experiments | N/A – no variants | spec |
| Modular architecture | PASS | All product code inside `knowledge` |
| Learning core | N/A – not touched | spec |
| AI dependency | N/A – no AI | spec |
| Offline and idempotency | PASS | FR-007; no client operation |
| Security and child safety | PASS | No new grant (research R6), closed template, bounded memory (FR-010) |
| Observability and cost | PASS | Import counters, no paid call |
| Risk-based testing | PASS | Table below |
| Container delivery | PASS | Additive migration 6013, previous image test |
| Accessibility and localization | PASS | 025 FR-006 reused |
| Simplicity and ADRs | PASS | Same source, store and activation; the column is nullable and needs no data migration, so no ADR trigger |
| Storage first | PASS | Same source and licence; links are read as in 025 |

## Design and Verification

| Requirement | Change | Test |
|---|---|---|
| FR-005 | `migrations/knowledge/6013_l0_alternative_rule.sql` | `knowledge_migrations`, `profile_migration_smoke`, `knowledge_previous_image` |
| FR-002 | `wiktextract/model.rs`: absent and empty `alt_of` are told apart | `knowledge_wiktextract_mapping` |
| FR-001, FR-002 | New `domain/spelling_template.rs`: the template and the Oxford condition | `knowledge_wiktextract_mapping` |
| FR-002, FR-004 | New `wiktextract/spelling.rs`: structured link, tag list | `knowledge_wiktextract_mapping` |
| FR-011 | `application/form_note.rs` uses `domain/spelling_template.rs` | `knowledge_form_note` |
| FR-001, FR-004, FR-006 | `wiktextract/mapping.rs`: candidate on the sense, counters, rule 5 | `knowledge_wiktextract_mapping` |
| FR-003, FR-005, FR-010, FM-001, FM-004 | `import_snapshot.rs`, `wiktextract/snapshot.rs`, `l0_repository.rs` | `knowledge_snapshot_import` |
| FR-009 | `import_snapshot.rs`, `l0_repository.rs` | `knowledge_snapshot_import`, `knowledge_spelling_variants` |
| DM-001, FR-007, real pairs, lookup cases | Tests only | `knowledge_spelling_variants`, `knowledge_lookup` |
| FR-008 | Test target `knowledge_lookup_compare` of 028 is extended; runs on real data stay `#[ignore]` | Same target on a fixture |

**Import flow (FR-003, FR-009, FR-010).** `SnapshotRows` rows may carry a candidate: target display form, target match key, rule.
`import_snapshot` sets these rows aside and stops with an error when it holds more than the limit. After the last line it flushes the rest, so
all other rows and translations are in the version. It then asks the session, in batches of at most 1,000 pairs:

1. which (match key, category) pairs exist; pairs of the held rows themselves are added;
2. which 025 targets the headwords of the remaining candidates have, and which of those with another match key have a translation.

It inserts the held rows with or without the link. The digest check stays the last step before the commit.

**Order of rows.** Lookup and the queue order rows by `sense_key`, not by insertion, so late insertion changes no result (SC-003 proves it).

**One template (FR-011).** The import (infrastructure) and the note rule (application) both need the template, so it lives in `domain`. The note
rule asks it for the target of the whole gloss and compares that with the word of the link. `FormLink` carries no rule and needs none: no sense
with a 025 link has this wording in the pinned file (research R13).

**Measurement (FR-008).** `knowledge_lookup_compare` of 028 already runs the real `lookup` for each word and native language and compares two
files by logical identity. It gets four additions:

1. each line holds the links of the typed form and of its base words, as `form_links` returns them. A removed meaning counts as a note only when
   a link of the old or new line says so. Today the tool guesses the links from the result, which can report a note as a loss;
2. two files of different databases can be compared: identifiers are then ignored, and meanings with equal logical identity are taken together,
   so that none hides another;
3. a warm-up, the word lists (first N queue positions; area of influence) and a check that the measured pass stored nothing;
4. a summary for each language and the first 1,000, 3,000 and 10,000 positions.

The area of influence is: words with a new link, forms whose base word has one, and, for the warm-up only, the base and full words of both.

**Side effects and isolation.** Lookup stores L2 and L1 rows (research R11). Each run gets its own database, cloned from a prepared one with
`CREATE DATABASE … TEMPLATE …`. Before a measured pass, a warm-up asks every word of the run once, in byte order and one at a time, through
a wrapper that passes `lookup` through and names no base or full word. The measured pass must then leave the row counts of L1, L2 and provenance
unchanged; the runner checks this and fails otherwise.

**Share of a rule.** `KnowledgeSource::form_links` returns no rule, and its contract stays. In a clone of database B the links of the
other new rule are set to NULL by the database owner, and the unmodified `WiktionarySource` answers. A clone with 025 links only must give
the results of A; this control shows that nothing but links differs. The SC-003 digests of the clones must equal those of B.

**Baseline.** A is built from `351b61ca0fc2803d295630546ecdd090b3d8b6b4` (`main` with 028, `wiktextract-mapping/4`), B from the accepted tip of this
branch (`wiktextract-mapping/5`). Both import the file with SHA-256 `5ff2c072…b5291`. The same test binary, built from the branch, measures both;
that is valid only while `git diff 351b61c` is empty for `lookup.rs`, `join_result.rs`, `combine.rs`, `lookup_store.rs`,
`knowledge_repository.rs` and `wiktionary_source.rs`. `form_note.rs` changes, but no link of A has the new wording, so A gives the results of the
baseline; the run checks that no such link exists.

**Not changed**: the six files above, `revalidate.rs`, the `KnowledgeSource` port, web.

## Project Structure

```text
backend/migrations/knowledge/6013_l0_alternative_rule.sql
backend/crates/knowledge/src/infrastructure/wiktextract/{spelling,model,mapping,snapshot}.rs
backend/crates/knowledge/src/domain/spelling_template.rs
backend/crates/knowledge/src/{application/import_snapshot,application/form_note,infrastructure/l0_repository}.rs
backend/crates/lewo_tests/tests/{knowledge_spelling_variants,knowledge_lookup_compare}.rs
backend/crates/lewo_tests/fixtures/wiktextract/spelling_pairs.jsonl
deploy/ansible/knowledge-import-runbook.md
```

## Complexity Tracking

None.
