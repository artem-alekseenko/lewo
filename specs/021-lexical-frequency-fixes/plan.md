# Implementation Plan: Lexical Frequency Follow-up Fixes

**Branch**: `021-lexical-frequency-fixes` | **Date**: 2026-12-22 | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `specs/021-lexical-frequency-fixes/spec.md`

## Summary

Five small corrections in the `knowledge` module after the 020 acceptance measurements: Serbian pairs over the whole snapshot and kept
labels (US2), statistics before activation and an index-friendly coverage query (US1), complete answers for every typed key (US3,
ADR 0001), and runbook steps. One grant migration; no new table, column, dependency, service or contract.

## Technical Context

**Language/Version**: Rust 1.100.1, edition 2024.

**Primary Dependencies**: Existing pins only.

**Storage**: PostgreSQL 19, schema `knowledge`, migration 6010 (grant only).

**Testing**: `lewo_tests` targets; the crate `knowledge` is not a declarable test package.

**Affected Platforms**: Backend. Web unchanged.

**Project Type**: Modular monolith.

**Performance Goals**: Spec SC-002, SC-003, SC-005.

**Constraints**: No AI, no change of identifiers or keys, no production step.

**Scale/Scope**: Pinned file of 020: 1.9 million English senses, about 60,000 Serbian rows.

**Module Boundaries**: Only `knowledge`. No SQL across schemas.

**External Contracts**: None changed.

**Offline and Time Rules**: Unchanged.

**Security and Privacy**: One privilege for the import role on two tables it already writes.

**Observability**: Unchanged audit lines.

**AI and Cost**: None.

**Compatibility and Migration**: The previous image runs on the schema; the runbook starts it without its `migrate`.

**Delivery**: Same image and binary.

**Accessibility and Localization**: No screen change.

## Constitution Check

| Principle Area | Gate | Before / After design | Evidence |
|----------------|------|--------|----------|
| Domain model | Identity and concepts unchanged | PASS / PASS | DM-001, DM-002 |
| TypeSpec contracts | No contract change | PASS / PASS | contracts/README.md |
| Backend-driven UI, experiments, learning core, AI | Not touched | N/A / N/A | |
| Modular architecture | One module | PASS / PASS | Existing architecture tests |
| Offline and idempotency | Unchanged | PASS / PASS | |
| Security and child safety | Least privilege kept | PASS / PASS | FR-004, research R1 |
| Observability and cost | No paid operation | PASS / PASS | spec |
| Risk-based testing | Risks mapped | PASS / PASS | Below |
| Container delivery | Same image | PASS / PASS | |
| Simplicity and ADRs | ADR 0003 section 3 step 2 amended by feature ADR | PASS after owner acceptance | [adrs/0001](adrs/0001-lookup-completeness.md) |
| Storage-first | Source still asked at most once per key and version | PASS / PASS | ADR 0001 |

The amendment of ADR 0003 goes through owner acceptance before any task runs.

## Design and Verification

**Serbian**: `snapshot.rs` holds Serbian rows of all lines with the derived rows it already holds, drops pairs per meaning with the
existing pure function, then derives Latin rows. `resolve_language` returns the confirming labels after the script tags.

**Activation**: `begin_activation` in `l0_repository.rs` runs `ANALYZE knowledge.l0_entry_senses, knowledge.l0_translations` once the
version is found. Migration 6010 grants `MAINTAIN`.

**Coverage**: `UNITS_SQL` compares `s.lookup_key = u.lookup_key COLLATE pg_catalog."default"`.

**Lookup**: `lookup_form` asks `answered_sources` for all requested languages before it trusts stored meanings, and passes the
languages without a record to `ask_sources`.

### Risk-based test strategy

| Requirement | Level | Evidence |
|---|---|---|
| FR-001..003, DM-001 | `knowledge_wiktextract_mapping`, `knowledge_snapshot_import`, `knowledge_serbian_import` | Cross-line pair, labels, keys |
| FR-004, FR-005 | `knowledge_role_grants`, `knowledge_migrations`, `knowledge_activation_statistics` | Grant, analyse time |
| FR-006 | `knowledge_coverage` | Index scans counted, report unchanged |
| FR-007 | `knowledge_storage_first_reuse`, `knowledge_lookup` | First and second lookup, failure, retention |
| FR-008 | `docker-compose-build-app`; rollback rehearsal on the stand | Runbook |

## Project Structure

```text
backend/migrations/knowledge/6010_l0_maintain.sql
backend/crates/knowledge/src/infrastructure/wiktextract/{mapping,snapshot}.rs
backend/crates/knowledge/src/infrastructure/{l0_repository,coverage_store}.rs
backend/crates/knowledge/src/application/lookup.rs
backend/crates/lewo_tests/tests/knowledge_*.rs
deploy/ansible/knowledge-import-runbook.md
```

## Complexity Tracking

None.
