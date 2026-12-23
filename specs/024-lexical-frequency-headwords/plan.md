# Implementation Plan: Queue Build Within 400 MB

**Branch**: `024-lexical-frequency-headwords` | **Date**: 2026-12-23 | **Spec**: [spec.md](spec.md)

## Summary

`build_queue_paged` takes `NonZeroU32`. `headwords` becomes a paged read of whole keys like the 023 meanings read; `write_units` folds
pages into the fact map and keeps display forms only when they differ from the key. The domain `build_queue` consumes the fact map and
moves keys into units.

## Technical Context

Rust 1.100.1; PostgreSQL 19; no migration; module `knowledge`; tests in `lewo_tests` and the crate's unit tests.

## Constitution Check

All gates PASS; no ADR change; no new dependency.

## Design and Verification

| Requirement | Change | Test |
|---|---|---|
| FR-001 | `application/build_queue.rs`, test caller | `knowledge_frequency_queue` |
| FR-002, FR-004 | `application/build_queue.rs`, `infrastructure/frequency_store.rs` | `knowledge_frequency_queue`, `knowledge_frequency_currency` |
| FR-003 | `domain/frequency.rs`, `application/build_queue.rs` | `knowledge_frequency_queue`, unit tests |

## Complexity Tracking

None.
