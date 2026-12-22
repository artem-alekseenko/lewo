# Implementation Plan: Word Frequency and Dictionary Corrections

**Branch**: `020-lexical-frequency` | **Date**: 2026-12-22 | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `specs/020-lexical-frequency/spec.md`, revised after the owner's correction pass

## Summary

Two rule changes in the existing `knowledge` module correct search (US1) and Serbian import (US2). The original Wordfreq and WordNet files,
loaded by the existing operator binary, give a processing queue (US3), a coverage report (US4) and, where a linked prefix exists, the order
of meanings (US5). No new module, service, dependency, role or HTTP contract; no changed key.

## Technical Context

**Language/Version**: Rust 1.100.1, edition 2024.

**Primary Dependencies**: Existing pins only. `flate2` reads gzip; MessagePack and tar subsets are decoded by own code.

**Storage**: PostgreSQL 19, schema `knowledge`, migrations 6008 and 6009, additive only.

**Testing**: `lewo_tests` targets; the crate `knowledge` is not a declarable test package, so new behaviour is tested there. No Python.

**Affected Platforms**: Backend. Web shows the result without a change.

**Project Type**: Modular monolith.

**Performance Goals**: SC-004, SC-006.

**Constraints**: No AI, no network call, no merge of records, no change of identifiers or keys.

**Scale/Scope**: 1.9 million English senses, 950,000 translations, 321,180 forms, 206,941 WordNet senses.

**Module Boundaries**: Only `knowledge`; `api_runtime` composes the commands. No SQL across schemas.

**External Contracts**: None changed, see [contracts/README.md](contracts/README.md).

**Offline and Time Rules**: Unchanged. Import and build times are PostgreSQL time.

**Security and Privacy**: Existing roles, no personal data, digest check, bounded records.

**Observability**: Audit line per frequency import and queue build.

**AI and Cost**: None.

**Compatibility and Migration**: The previous image runs on the new schema (research R9); a test runs its statements.

**Delivery**: Same image and binary.

**Accessibility and Localization**: No screen change. Marks stay visible.

## Constitution Check

| Principle Area | Gate | Before / After design | Evidence |
|----------------|------|--------|----------|
| Domain model | Identity and concepts unchanged | PASS / PASS | DM-001, DM-002, DM-006 |
| TypeSpec contracts | No contract change | PASS / PASS | contracts/README.md |
| Backend-driven UI | No screen document | N/A / N/A | |
| Experiments | None | N/A / N/A | |
| Modular architecture | One module | PASS / PASS | Existing architecture tests |
| Learning core | Not touched | N/A / N/A | |
| AI dependency | No AI | N/A / N/A | |
| Offline and idempotency | Commands idempotent by digest and version | PASS / PASS | FR-010, FR-017 |
| Security and child safety | Existing roles, no personal data | PASS / PASS | data-model.md Grants |
| Observability and cost | Audit lines, no paid operation | PASS / PASS | spec |
| Risk-based testing | Risks mapped | PASS / PASS | Below |
| Container delivery | Same image | PASS / PASS | |
| Accessibility and localization | Scripts and marks kept | PASS / PASS | FR-002 |
| Simplicity and ADRs | New source and derived rows have an ADR | PASS / PASS | [adrs/0001](adrs/0001-frequency-data.md) |
| Storage-first | Sources declared, licences recorded, retention set | PASS / PASS | ADR 0001 items 1 to 7, research R10 |

No violations. Accepted ADRs 0001, 0003 and 0004 were checked (research R10); none is amended.

## Design and Verification

**Search keys**: `normalization.rs` returns the match key (rule 1) beside the search key (rule 2). L0 keeps the match key in `lookup_key`
and adds `search_key` where it differs. `lexemes.search_key` replaces the scan of a whole language.

**Serbian**: Pure functions in `domain/serbian.rs`: counterparts and transliteration. `mapping.rs` applies labels, pairs and derivation
inside one line. The source adapter carries the derivation into the sense provenance, and activation revalidates it.

**Frequency**: Readers in `infrastructure/frequency_files.rs`; pure functions in `domain/frequency.rs` and `application/wordnet_link.rs`.
Import and queue building each run in one transaction under the lock `knowledge.frequency`. One SQL condition decides currency.

**Lookup**: One indexed read of `meaning_ranks` by concept key, only for English words and current builds.

### Risk-based test strategy

| Requirement | Level | Evidence |
|---|---|---|
| FR-001 | `knowledge_normalization` | Tables and properties |
| FR-002..004, SC-005 | `knowledge_identity_preservation` | Ids equal before and after |
| FR-005..009 | `knowledge_serbian`, `knowledge_wiktextract_mapping`, `knowledge_serbian_import` | Case table, counts, provenance |
| FR-010 | `knowledge_frequency_files`, `knowledge_frequency_import` | Digest, bad records, no-op |
| FR-011..013 | `knowledge_frequency`, `knowledge_frequency_queue` | Sums, folding, the six owner cases |
| FR-014, FR-015 | `knowledge_wordnet_link` | Linked, unresolved, prefix |
| FR-016 | `knowledge_meaning_order` | With and without data |
| FR-017, FR-018 | `knowledge_frequency_currency` | Digest, version, rule, concurrency |
| FR-019 | `knowledge_coverage` | Hand-counted fixture |
| FR-020 | `vocabulary_http` | Response lists the sources |
| FM-006 | `knowledge_previous_image` | Previous statements on the new schema |
| Migrations | `knowledge_migrations`, `profile_migration_smoke`, `knowledge_role_grants` | Replay and grants |

## Project Structure

```text
backend/migrations/knowledge/{6008_search_keys,6009_frequency}.sql
backend/crates/knowledge/src/domain/{normalization,serbian,frequency}.rs
backend/crates/knowledge/src/application/{combine,lookup,revalidate,data_sources,import_frequency,wordnet_link,build_queue,coverage}.rs
backend/crates/knowledge/src/infrastructure/{knowledge_repository,revalidation_store,lookup_store,wiktionary_source,frequency_files,frequency_store,coverage_store}.rs
backend/crates/knowledge/src/infrastructure/wiktextract/mapping.rs
backend/crates/api_runtime/src/{bin/knowledge_import.rs,composition/knowledge_import.rs}
backend/crates/lewo_tests/tests/knowledge_*.rs
deploy/ansible/knowledge-import-runbook.md
```

## Complexity Tracking

None.
