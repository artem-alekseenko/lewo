# Implementation Plan: Word Frequency and Dictionary Corrections

**Branch**: `020-lexical-frequency` | **Date**: 2026-12-21 | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `specs/020-lexical-frequency/spec.md`

## Summary

Two rule changes in the existing `knowledge` module correct search (US1) and Serbian import (US2). Two frequency files loaded by the existing operator
binary give a processing order (US3), a coverage report (US4) and, where data allow, the order of meanings (US5). No new module, service,
dependency, role or HTTP contract.

## Technical Context

**Language/Version**: Rust 1.100.1, edition 2024. Python 3 for the operator's export script.

**Primary Dependencies**: Existing pins only. The export script uses `wordfreq` 3.1.1 on the operator's machine, not in the image.

**Storage**: PostgreSQL 19, schema `knowledge`, migrations 6008 and 6009.

**Testing**: `lewo_tests` targets; the crate `knowledge` is not a declarable test package, so new behaviour is tested there.

**Affected Platforms**: Backend. Web shows the result without a change.

**Project Type**: Modular monolith.

**Performance Goals**: SC-004; import at most 60 minutes, order building at most 10 minutes.

**Constraints**: No AI, no network call, no merge of records, no change of identifiers.

**Scale/Scope**: 1.9 million English senses, 950,000 translations, 321,180 forms, 206,941 WordNet meanings.

**Module Boundaries**: Only `knowledge`; `api_runtime` composes the commands. No SQL across schemas.

**External Contracts**: None changed, see [contracts/README.md](contracts/README.md).

**Offline and Time Rules**: Unchanged. Import time is PostgreSQL time.

**Security and Privacy**: Existing roles, no personal data, digest check, bounded lines.

**Observability**: Audit line per frequency import and order building.

**AI and Cost**: None.

**Compatibility and Migration**: Additive. The previous image works with the new schema. New keys take effect after a new import and activation.

**Delivery**: Same image and binary.

**Accessibility and Localization**: No screen change. Marks stay visible.

## Constitution Check

| Principle Area | Gate | Before / After design | Evidence |
|----------------|------|--------|----------|
| Domain model | Identity and concepts unchanged | PASS / PASS | DM-001, DM-002 |
| TypeSpec contracts | No contract change | PASS / PASS | contracts/README.md |
| Backend-driven UI | No screen document | N/A / N/A | |
| Experiments | None | N/A / N/A | |
| Modular architecture | One module | PASS / PASS | Existing architecture tests |
| Learning core | Not touched | N/A / N/A | |
| AI dependency | No AI | N/A / N/A | |
| Offline and idempotency | Commands idempotent by digest | PASS / PASS | FR-010 |
| Security and child safety | Existing roles, no personal data | PASS / PASS | data-model.md Grants |
| Observability and cost | Audit lines, no paid operation | PASS / PASS | spec |
| Risk-based testing | Risks mapped | PASS / PASS | Below |
| Container delivery | Same image | PASS / PASS | |
| Accessibility and localization | Scripts and marks kept | PASS / PASS | FR-002 |
| Simplicity and ADRs | New external data source has an ADR | PASS / PASS | [adrs/0001](adrs/0001-frequency-data.md) |
| Storage-first | Sources declared, licences recorded, retention set | PASS / PASS | ADR 0001 items 1 to 6 |

No violations. No accepted ADR fixes the changed rules, so none is amended.

## Design and Verification

**Search keys**: `normalization.rs` gives a match key next to the search key. `mapping.rs` removes repeats by match key; `combine.rs` compares match
keys. `lexemes.lookup_key` replaces the scan of a whole language.

**Serbian**: Pure functions in `domain/serbian.rs`: counterparts and display transliteration. `mapping.rs` applies labels, pairs and derivation
inside one line. The snapshot reader collects forms with a strong counterpart; before commit the import session deletes their `sr-*` rows and Latin rows
derived from them, and corrects the counts.

**Frequency**: Pure functions in `domain/frequency.rs` and `application/wordnet_link.rs`. Import and order building each run in one transaction.

**Lookup**: One indexed read of `concept_frequencies` by concept key, only for English words.

### Risk-based test strategy

| Requirement | Level | Evidence |
|---|---|---|
| FR-001 | `knowledge_normalization` | Tables and properties |
| FR-002..004, SC-005 | `knowledge_identity_preservation` | Ids equal before and after |
| FR-005..009 | `knowledge_serbian`, `knowledge_wiktextract_mapping`, `knowledge_serbian_import` | Case table, counts |
| FR-010..012 | `knowledge_frequency`, `knowledge_frequency_import` | Sums, idempotence, order |
| FR-013, FR-014 | `knowledge_wordnet_link` | Linked and unresolved cases |
| FR-015 | `knowledge_meaning_order` | With and without data |
| FR-016 | `knowledge_coverage` | Hand-counted fixture |
| FR-017 | `vocabulary_http` | Response lists the sources |
| Migrations | `knowledge_migrations`, `profile_migration_smoke`, `knowledge_role_grants` | Replay and grants |

## Project Structure

```text
backend/migrations/knowledge/{6008_search_keys,6009_frequency}.sql
backend/crates/knowledge/src/domain/{normalization,serbian,frequency}.rs
backend/crates/knowledge/src/application/{combine,import_snapshot,lookup,data_sources,import_frequency,wordnet_link,build_ranks,coverage}.rs
backend/crates/knowledge/src/infrastructure/{knowledge_repository,l0_repository,revalidation_store,lookup_store,frequency_tsv,frequency_store,coverage_store}.rs
backend/crates/knowledge/src/infrastructure/wiktextract/{mapping,snapshot}.rs
backend/crates/api_runtime/src/{bin/knowledge_import.rs,composition/knowledge_import.rs}
backend/crates/lewo_tests/tests/knowledge_*.rs
deploy/scripts/export_frequency.py
deploy/ansible/knowledge-import-runbook.md
```

## Complexity Tracking

None.
