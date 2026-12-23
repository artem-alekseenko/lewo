# Implementation Plan: Regional Spelling Variants

**Branch**: `027-spelling-variants` | **Date**: 2026-12-24 | **Spec**: [spec.md](spec.md)

## Summary

A pure function reads a definition and its tags and returns a target with the rule that found it. The mapping attaches it to the sense as a
candidate. The import holds such senses until the last line, checks the targets and stores the link with its rule. Lookup and page stay as they
are. A measurement test calls the real lookup before and after.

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
| Security and child safety | PASS | No new grant (research R6), closed template |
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
| FR-001, FR-002, FR-004 | New `wiktextract/spelling.rs`: template and tag list | `knowledge_wiktextract_mapping` |
| FR-001, FR-004, FR-006 | `wiktextract/mapping.rs`: candidate on the sense, counters, rule 5 | `knowledge_wiktextract_mapping` |
| FR-003, FR-005, FM-001 | `import_snapshot.rs`, `wiktextract/snapshot.rs`, `l0_repository.rs` | `knowledge_snapshot_import` |
| DM-001, FR-007, real pairs | Tests only | `knowledge_spelling_variants` |
| Lookup cases | Tests only | `knowledge_spelling_variants`, `knowledge_lookup` |
| FR-008 | Test target `knowledge_lookup_coverage`; the run on real data is `#[ignore]` | Same target on a fixture |

**Import flow (FR-003).** `SnapshotRows` rows may carry a candidate: target display form, target match key, rule. `import_snapshot` sets these
rows aside, flushes the rest after the last line, asks the session which (match key, category) pairs exist in the new version, adds the pairs of
the held rows themselves, and inserts the held rows with or without the link. The digest check stays the last step before the commit.

**Order of rows.** Lookup and the queue order rows by `sense_key`, not by insertion, so late insertion changes no result (SC-003 proves it).

**Measurement (FR-008).** The runner reads the first N queue words of the active version from the database named by
`LEWO_LOOKUP_COVERAGE_DATABASE_URL`, runs `lookup` for each word and report language with that language as native, and writes one line per
pair: word, position, language, covered, words of the meanings, number of native translations. A source wrapper passes only links of chosen
rules, so each rule's share is measured by the same lookup. The comparison reads two such files.

**Not changed**: `application/lookup.rs`, `wiktionary_source.rs` queries, `combine.rs`, `revalidate.rs`, web.

## Project Structure

```text
backend/migrations/knowledge/6013_l0_alternative_rule.sql
backend/crates/knowledge/src/infrastructure/wiktextract/{spelling,mapping,snapshot}.rs
backend/crates/knowledge/src/{application/import_snapshot,infrastructure/l0_repository}.rs
backend/crates/lewo_tests/tests/{knowledge_spelling_variants,knowledge_lookup_coverage}.rs
backend/crates/lewo_tests/fixtures/wiktextract/spelling_pairs.jsonl
deploy/ansible/knowledge-import-runbook.md
```

## Complexity Tracking

None.
