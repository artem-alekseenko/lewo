# Implementation Plan: Lexical Frequency Storage and Activation Checks

**Branch**: `022-lexical-frequency-storage` | **Date**: 2026-12-22 | **Spec**: [spec.md](spec.md)

## Summary

`rank` truncates `queue_units` in its transaction (`TRUNCATE` is transactional and gives the table a new file, so rows of the old build
leave no free space behind). Activation checks `MAINTAIN` before `ANALYZE`, because PostgreSQL only warns and skips a table the role
may not analyse. Duplicate Serbian rows merge labels in `mapping.rs` and in the rows `snapshot.rs` holds. One grant migration.

## Technical Context

Rust 1.100.1; PostgreSQL 19, schema `knowledge`, migration 6011 (grant only); `lewo_tests` targets; module `knowledge` only; no
contract, dependency, flag or screen change. Scale: 1.49 million queue units.

## Constitution Check

| Principle Area | Gate | Before / After | Evidence |
|---|---|---|---|
| Domain model | No identity change | PASS / PASS | spec |
| Contracts, UI, experiments, learning core, AI | Not touched | N/A | |
| Modular architecture | One module | PASS / PASS | |
| Security | Least privilege: one grant on one table | PASS / PASS | FR-001 |
| Risk-based testing | Mapped | PASS / PASS | spec Test Strategy |
| Simplicity and ADRs | No ADR change | PASS / PASS | |

## Design and Verification

| Requirement | Change | Test |
|---|---|---|
| FR-001 | `6011_queue_truncate.sql` | `knowledge_migrations`, `profile_migration_smoke`, `knowledge_role_grants` |
| FR-002 | `replace_build` in `frequency_store.rs` | `knowledge_frequency_queue`, `knowledge_frequency_currency` |
| FR-003 | `begin_activation` in `l0_repository.rs` | `knowledge_activation_statistics` |
| FR-004 | `mapping.rs`, `snapshot.rs` | `knowledge_wiktextract_mapping`, `knowledge_snapshot_import` |
| FR-005 | `deploy/ansible/knowledge-import-runbook.md` | `docker-compose-build-app` |

## Complexity Tracking

None.
