# Implementation Plan: Bounded Memory Queue Build and Rollback Notes

**Branch**: `023-lexical-frequency-memory` | **Date**: 2026-12-22 | **Spec**: [spec.md](spec.md)

## Summary

`ENGLISH_MEANINGS_SQL` loads all 1.95 million English meanings with glosses and concept keys. Only keys with WordNet senses (about
150,000) can be ranked. The store reads those meanings in pages of whole keys; `build_queue` writes units first, drops their inputs,
then ranks page by page. `queue` and `coverage` take the existing advisory lock. Runbook notes complete the rollback section.

## Technical Context

Rust 1.100.1; PostgreSQL 19, schema `knowledge`; no migration; `lewo_tests` targets; module `knowledge` only; no contract change.

## Constitution Check

All gates PASS; no ADR change; no new dependency; least privilege unchanged.

## Design and Verification

| Requirement | Change | Test |
|---|---|---|
| FR-001 | Paged meanings query in `frequency_store.rs`, port method in `build_queue.rs` | `knowledge_frequency_queue` |
| FR-002 | `build_queue` order and paging | `knowledge_frequency_queue`, `knowledge_frequency_currency` |
| FR-003 | Lock in `read_queue` and `coverage_store.rs` | `knowledge_frequency_queue`, `knowledge_coverage` |
| FR-004 | `deploy/ansible/knowledge-import-runbook.md` | `docker-compose-build-app` |

## Complexity Tracking

None.
