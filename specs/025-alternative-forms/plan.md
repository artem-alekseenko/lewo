# Implementation Plan: Translations Through the Full Word

**Branch**: `025-alternative-forms` | **Date**: 2026-12-23 | **Spec**: [spec.md](spec.md)

## Summary

A nullable column `alternative_of` on `knowledge.l0_entry_senses` holds the full word. The mapping fills it from `alt_of`. The
`KnowledgeSource` port returns the links of a form, each with its word and the gloss of the sense that names it. Lookup uses them after base
forms and joins the two lists. The page names the word of each meaning.

## Technical Context

Rust 1.100.1; PostgreSQL 19; Vue 3 with TypeScript; modules `knowledge` and web `vocabulary`; backend tests in `lewo_tests`.

## Constitution Check

All gates PASS; no ADR change; no new dependency; no AI.

## Design and Verification

| Requirement | Change | Test |
|---|---|---|
| Column | `migrations/knowledge/6012_l0_alternative_of.sql` | `knowledge_migrations`, `knowledge_previous_image` |
| FR-001, FR-003 | `wiktextract/model.rs`, `wiktextract/mapping.rs` | `knowledge_wiktextract_mapping` |
| FR-001, FR-002 | `import_snapshot.rs`, `wiktextract/snapshot.rs`, `l0_repository.rs` | `knowledge_snapshot_import`, `knowledge_frequency_queue` |
| FR-004 | `ports/source.rs`, `wiktionary_source.rs` | `knowledge_lookup` |
| FR-004, FR-005, FM-001 | `application/lookup.rs` | `knowledge_lookup` |
| FR-006 | `LookupView.vue`, `catalogs.ts` | component tests |

**Dropping link meanings (FR-005)**: a meaning of the form is a link when its English gloss equals the gloss of a returned link. Both come
from the same L0 row, so no identifier has to cross the port.

**Why not `base_form`**: the queue adds the frequency of a form to its base word. A short form is a word of its own there.

## Complexity Tracking

None.
