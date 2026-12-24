# Implementation Plan: Preservation of Independent Lexical Senses

**Branch**: `028-independent-lexical-senses` | **Date**: 2026-12-24 | **Spec**: [spec.md](spec.md)

## Summary

Lookup keeps its steps. Two pure functions are added: one tells a structural note from an own meaning, one joins the groups of a result. Every
successful fallback goes through the second one, so no path can drop the typed form's own meanings. The source port gives all links of a form in
one read. The contract allows 60 meanings.

## Technical Context

Rust 1.100.1; PostgreSQL 19; TypeSpec 1.14.0; Vue 3 with TypeScript. Modules `knowledge` and web `vocabulary`; backend tests in `lewo_tests`. No new
dependency, no migration.

## Constitution Check

Checked before research and after design.

| Principle area | Status | Evidence |
|---|---|---|
| Domain model | PASS | DM-001, DM-002; no merge of `Concept`s |
| TypeSpec contracts | PASS | One limit changed in the source and regenerated |
| Modular architecture | PASS | Backend code only inside `knowledge` |
| Learning core | PASS | Saved entries are not touched; proved by a test |
| AI, experiments, offline | N/A | spec |
| Security and child safety | PASS | Fixed wording, no new grant |
| Risk-based testing | PASS | Table below |
| Container delivery | PASS | No migration; rollback by image |
| Accessibility and localization | PASS | 025 FR-006 reused |
| Simplicity and ADRs | PASS | Joining happens after stored rows are read (ADR 0003 section 3 step 6), so sections 3 and 4 hold unchanged |
| Storage first | PASS | FR-008 |

## Design and Verification

| Requirement | Change | Test |
|---|---|---|
| FR-002, FR-007 | `ports/source.rs`, `wiktionary_source.rs`: `form_links` | `knowledge_lookup` |
| FR-002, FM-002 | New `application/form_note.rs` | `knowledge_form_note` |
| FR-004, FR-005, FR-006, FR-009 | New `application/join_result.rs` | `knowledge_join_result` |
| FR-006 | TypeSpec, generated files, fixtures | `vocabulary_contract_fixtures`, web contract tests |
| FR-001, FR-003, FR-007, FM-001, FM-003 | `application/lookup.rs` | `knowledge_lookup` |
| FR-001, FR-005 | Tests only | `knowledge_own_senses` |
| FR-008, DM-001, DM-002 | Tests only | `knowledge_own_senses`, `learning_save_entry` |
| AC-US2-001 | Test only | component test |
| FR-010 | Test target `knowledge_lookup_compare`; runs on real data are `#[ignore]` | same target on a fixture |

**Flow in `lookup_observed`.** Read the typed form; return it when it serves the native language. Read its links once. Try the base words of the
links, then the full words of the typed form, then those of each base word, as today. The first result without a native-language translation that
serves better is remembered as the earlier result. When a step answers, or at the end when only an earlier result exists, call the join once with
the groups of [data-model.md](data-model.md#joined-result).

**When a joined list serves the native language.** As today, the full word's meanings and the leading form's own meanings are judged together.
The typed form's own meanings cannot change this, because without a native-language translation of its own they never end the search.

**Use by 027.** 027 adds the wording of its links to the list in `form_note.rs` and uses `knowledge_lookup_compare` instead of a tool of its own.

## Complexity Tracking

None.
