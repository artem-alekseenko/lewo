# Implementation Plan: Three-Language Catalogue

**Branch**: `030-three-language-catalogue` | **Date**: 2026-12-25 | **Spec**: [spec.md](spec.md)

## Summary

The catalogue file becomes the only list of languages and holds five options for Russian, English and Serbian. The dictionary source
reads its declared languages from it; the copy in the database is dropped. The import rule and normalisation lose the other languages,
and tests compare them and the web names with the file. Tests move to catalogue languages first, so that each removal is a small task.
A read-only statement counts data in other languages; the runbook says what to do with a count above 0.

## Technical Context

Rust 1.100.1; PostgreSQL 19; modules `language_profile`, `knowledge`, `learning` (tests only) and the composition in `api_runtime`; tests
in `lewo_tests`. Vue 3 and TypeScript in `web`. No new dependency, table, role or contract. Decisions and their evidence are in
[research.md](research.md); values are in [data-model.md](data-model.md); the decision record is
[ADR 0001](adrs/0001-three-language-catalogue.md).

## Constitution Check

Checked before research and after design.

| Principle area | Status | Evidence |
|---|---|---|
| Domain model | PASS | DM-001 to DM-003; no concept changes |
| TypeSpec contracts, backend-driven UI | N/A – no wire shape changes; the screen lists fewer options | [contracts](contracts/README.md) |
| Experiments | N/A – an owner decision, no variants | spec |
| Modular architecture | PASS | `knowledge` gets the tags from the composition and keeps no dependency on `language_profile` (research R1) |
| Learning core | N/A – not touched | spec |
| AI dependency | N/A – no AI | spec |
| Offline and idempotency | PASS | A queued save with a removed option is refused once (FM-003) |
| Security and child safety | PASS | No new grant; the leftover statement returns counts only and is run by the administrator |
| Observability and cost | PASS | Import report and audit line; no paid call |
| Risk-based testing | PASS | Table below |
| Container delivery | PASS with a stated limit | Migration 6014 keeps the previous image statements; the previous image cannot start after the catalogue step (FM-001, research R3) |
| Accessibility and localization | PASS | Names for five options in each interface locale; tests of right-to-left content stay |
| Simplicity and ADRs | PASS | Code and data are removed; the reversal of ADR 0004 is recorded in ADR 0001 of this feature |
| Storage first | PASS | Same source, licence and pinned file |

## Design and Verification

| Requirement | Change | Test |
|---|---|---|
| FR-010 | Tests of `knowledge`, `learning` and vocabulary use `ru`, `sr-Cyrl`, `sr-Latn`; new fixture files where other source lines are needed | each named test target; inline tests are run by the executor and by quickstart step 1 |
| FR-004 | `wiktionary_source.rs`: the declaration and the source take the tags as an argument, `LANGUAGES` goes; `interface/mod.rs`, `interface/frequency_import.rs` pass them on; `api_runtime` composition reads the embedded catalogue once | `knowledge_coverage`, `knowledge_lookup`, `vocabulary_http`, `cargo-package-filter:api_runtime:knowledge_import` |
| FR-005 | `migrations/knowledge/6014_drop_declared_languages.sql`; version lists in `composition/migrate.rs`, `knowledge_migrations.rs`, `profile_migration_smoke.rs` | `knowledge_migrations`, `profile_migration_smoke`, `knowledge_previous_image`, `cargo-package-filter:api_runtime:reviewed_migrator` |
| FR-001, FR-002 | `bootstrap/language-catalogue/catalogue.json` and README; `catalogue_source.rs` embeds it; old file moves to the fixture `bootstrap-v1.json` | `profile_catalogue_bootstrap` |
| FR-002, FR-003, AC-US1 | Tests only: publication over the fixture, refused identifiers, five options on the screen | `profile_catalogue_bootstrap`, `cargo-package-filter:api_runtime:onboarding_screens` |
| FR-006 | `wiktextract/mapping.rs`: language table of data-model.md, rule id 6 | `knowledge_wiktextract_mapping`, `knowledge_snapshot_import` |
| FR-007 | `domain/normalization.rs`: three profiles | `knowledge_normalization` |
| FR-008 | Tests only: new target `knowledge_catalogue_agreement` for (a) and (b); a web unit test for (c) | `knowledge_catalogue_agreement`, `web-test-unit` |
| FR-009 | `web/src/shared/i18n/catalogs.ts`; web tests and browser matrix | `web-test-unit`, `web-typecheck`, `web-build`, `web-browser` |
| FR-010 for the web | Web tests choose catalogue options before the catalogue changes; the shared vocabulary fixture moves from Hebrew to Serbian | `web-test-unit`, `web-browser` |
| FR-011 | `deploy/scripts/language-leftovers.sql`; new target `language_leftovers` | `language_leftovers` |
| FR-014 | `knowledge/src/application/revalidate.rs`: a stored form without normalisation gets no search key instead of an error | `knowledge_revalidation_retention` |
| FR-012, FR-013 | Runbook, README of the catalogue directory, one line in ADR 0004, `docs/product-gap-analysis.md` | `docker-compose-build-app` |

**Order.** Backend and web tests move first and pass under the old rule and the old catalogue (research R6). Then the declaration reads the
catalogue while the catalogue still has 14 options; only the order of the languages in the coverage report changes. Then the stored copy goes, the catalogue shrinks, and the rule and the profiles are cut.
Each step leaves the workspace tests green.

**Passing the tags (FR-004).** `api_runtime` reads the embedded catalogue once into a list of tags
(`composition/knowledge_import.rs::reviewed_catalogue` already does it for coverage). `KnowledgeLookupRuntime::new` and the coverage read
receive that list and give it to `WiktionarySource::new` and `wiktionary_declaration`. The tags keep the order of the catalogue options.
Thirteen test files build the source themselves; two tasks first move them to one helper module of `lewo_tests`, so that the change of
the signatures touches the helper only.

**Publication test (FR-002).** The old file is kept as `lewo_tests/fixtures/catalogue/bootstrap-v1.json`. The test publishes it through
`import_source_bytes`, then the embedded catalogue through `import_approved`, and reads the active version and the option rows.

**Leftover statement (FR-011).** One `SELECT` with a common table expression for the active options and seven counted parts joined by
`UNION ALL`. The test seeds one row of each kind in a tag outside the catalogue and one in `ru` and reads the seven counts through the
administrator connection of the test database.

**Not a task.** The announcement in `docs/announcements.md` is written by the coordinating agent in the release pull request, as its
rules require. The release, the reset of the stand database and the import are operator steps of [quickstart.md](quickstart.md).

### Risk-based test strategy

| Risk | Level | Evidence |
|---|---|---|
| A translation or a key of a kept language changes (AC-US2-001, AC-US2-004, DM-002) | Import and unit tests on the existing fixtures | rows in four tags and all keys equal those written in the tests before the change |
| The old catalogue cannot be replaced (FR-002) | Database test | version 2 active over the fixture of version 1; repeat is a no-op |
| A copy of the list survives (AC-US3) | Comparison tests and the search of quickstart step 2 | tests fail for a made-up option; the search lists nothing |
| The previous image breaks on the new schema (FR-005) | Migration test | previous image statements pass after 6014 |
| The leftover statement misses a table or writes (FR-011) | Database test | exact counts for seeded rows; the statement is a single `SELECT` |
| Rule 6 cannot be activated on a database with forms of other languages (FR-014) | Database test | activation succeeds over a stored form in `de`; the unused form is deleted |
| The web shows a language the server refuses (FR-009) | Web unit and browser tests | names for five options; browser tests choose catalogue options |

Omitted: load tests (fewer rows, no changed statement) and AI evaluation (no AI), as the spec states.

## Project Structure

```text
backend/bootstrap/language-catalogue/      catalogue.json, schema.json, README.md
backend/crates/language_profile/src/interface/catalogue_source.rs
backend/crates/knowledge/src/               infrastructure/wiktionary_source.rs, infrastructure/wiktextract/mapping.rs,
                                            domain/normalization.rs, interface/
backend/crates/api_runtime/src/composition/ knowledge_import.rs, vocabulary.rs, migrate.rs
backend/migrations/knowledge/6014_drop_declared_languages.sql
backend/crates/lewo_tests/                  tests/, fixtures/
web/src/shared/i18n/catalogs.ts, web/tests/
deploy/scripts/language-leftovers.sql, deploy/ansible/knowledge-import-runbook.md, deploy/k6/onboarding_capacity.js
```

**Structure Decision**: no new module. `language_profile` owns the catalogue, `knowledge` owns the dictionary rules, `api_runtime`
connects them.

## Complexity Tracking

No violation.
