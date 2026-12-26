# Research: Three-Language Catalogue

Facts were read from the repository at `f6e6370` on 2026-12-25. No database of the test stand or of `lewo.app` was read.

## R1 Where the list is repeated

| Place | What it holds | Who reads it |
|---|---|---|
| `backend/bootstrap/language-catalogue/v1.json` | 14 options, embedded by `language_profile/src/interface/catalogue_source.rs` | catalogue step, readiness, `knowledge_import coverage` |
| `backend/migrations/knowledge/6001_knowledge_sources.sql` | `languages` of the seeded declaration, 14 tags | one assertion in `knowledge_migrations.rs`; no application statement |
| `knowledge/src/infrastructure/wiktionary_source.rs` | `LANGUAGES`, 14 tags | `wiktionary_declaration()`: lookup (which languages a source is asked for) and coverage |
| `knowledge/src/infrastructure/wiktextract/mapping.rs` | `resolve_language`, source code to tags | the import |
| `knowledge/src/domain/normalization.rs` | `Profile::for_tag`, one profile per primary subtag | every stored and looked-up form |
| `web/src/shared/i18n/catalogs.ts` | names of 16 languages in 3 interface locales | the language selector; a missing name falls back to the autonym |

**Decision**: the catalogue file is the list. The declaration reads it. The migration column is dropped. The import rule, normalisation and
web names keep what is specific to a language and are compared with the file by tests (FR-008).

**Rationale**: `knowledge` does not depend on `language_profile`, so the composition in `api_runtime` passes the tags in, as it already
does for coverage (`reviewed_catalogue()` in `composition/knowledge_import.rs`). A rule that reads Serbian script cannot be derived from a
list; a test can require that it exists.

**Alternatives**: a generated constant in `knowledge` (a second file to keep in step); keeping the migration column with a new declaration
version (a copy that the next change of the list must edit).

## R2 Removed options or switched-off roles

`RoleSupport` allows an option without any role, "valid for historical identity". But `catalog_snapshot` in
`api_runtime/src/http/routes/onboarding_screens.rs` returns an error for the whole screen when one option of the active catalogue has no
role. Publication only requires that an identifier keeps its identity across all published versions
(`validate_stable_identity_evolution`); it does not require that an option stays.

**Decision**: version 2 holds five options and omits the other nine. Their identifiers stay bound to their tags by the history of
version 1 in a database that had it.

## R3 Publication and rollback

`publish` accepts a version above every published one, retires the active version and activates the candidate in one transaction. Into
an empty database any first version is accepted. A candidate whose version exists as retired is refused with a version conflict.
`deploy/compose.yaml` and `deploy/isolated-test/compose.yaml` start the application only after `catalogue-import` completed.

**Decision**: the file has `catalogueVersion` 2 and a path without a version, so the next change edits the same file.

**Risk**: the previous image cannot start after the catalogue step of the new one (FM-001). Stated in the runbook and to the owner.

## R4 A profile that holds a removed option

`project_stored_language_set` reads a stored set against the catalogue version it was accepted under and marks an option that the current
catalogue lacks as `unsupported_for_new_selection`. A new set is validated against the current catalogue, so a removed identifier gives
`unsupported_language`. With five options, of which `sr` needs a script, a learner can choose four options; targets exclude the native one,
so at most three.

**Decision**: no change to this mechanism. FR-011 finds such profiles.

## R5 Existing data

`language_profile.language_sets` and `language_set_targets` are immutable by trigger and reference `language_option_revisions` with
`ON DELETE RESTRICT`; operations, tombstones, outbox and audit rows hang on them. `learning.learning_units` and `unit_selections` hold
language tags and refer to senses of `knowledge` without a foreign key. `knowledge.lexemes`, `senses` and `lookup_records` hold what
lookups stored. Rows of a superseded dictionary version are deleted by retention after 5 days.

`lewo.app` admits no account (no published legal documents), so it should hold no profile and no saved word. The test stand holds the
owner's test accounts. No reset procedure for the stand database exists in `deploy/isolated-test/`.

The activation of a dictionary version walks every stored form (`application/revalidate.rs`), withdraws the meanings that the new version
does not confirm and deletes forms left without provenance and without a meaning. It also computes the search key of each stored form and
stops with an error when the language has no normalisation. With three profiles that would stop the activation of rule 6 on every
database that stored a French or Hebrew form.

**Decision**: a stored form without normalisation is passed over when search keys are computed, so the activation removes it as any
unconfirmed form (FR-014). One read-only statement counts the rows outside the active catalogue after the activation (FR-011). On the stand
a count above 0 is answered by resetting the database; the runbook lists the steps that restore it (FR-012). On `lewo.app` the output goes
to the owner.

**Alternatives**: a migration that deletes rows across three schemas (must bypass the immutability triggers and keep operations, outbox and
audit consistent); deleting accounts through the deletion flow of 005 (needs every affected account to be known and signed in).

## R6 Tests that use other languages

Removing the normalisation profiles breaks every test that stores a form in `fr`, `it`, `he` or `ar` through `normalize`, and rule 6 breaks
every test that imports such translations. Counted mentions, by file: `knowledge_normalization` 43, `knowledge_coverage` 37,
`knowledge_lookup_compare` 35, `knowledge_wiktextract_mapping` 32, `knowledge_own_senses` 19, `learning_save_entry` 18, `vocabulary_http`
16, `knowledge_combining` 14, `learning_draft_completion` 10, `knowledge_lookup` 9, and smaller ones. Inline tests of `knowledge` and
`learning` use `fr` and `he` as a second language with their own catalogues. The shared fixtures `v1.jsonl.gz` and `v2.jsonl.gz` have 7 and
6 lines with translations in `fr`, `it`, `pt`, `ar`, `he`, `cmn`, `de`, `ru` and `sh`.

**Decision**: tests move first. Each such test uses `ru`, `sr-Cyrl` or `sr-Latn` as product languages and passes under rule 5 and the old
profiles; then the rule and the profiles are removed in small tasks. Raw source fixtures keep their foreign translations: under rule 6
they are the dropped codes. A test that needs other source lines gets a new fixture file; the shared ones are not edited.

**Kept as they are** (spec scope): tests of the catalogue and profile mechanism with their own catalogues (`fixtures/catalogue/`,
`fixtures/profile/`), which need options beyond three languages; `knowledge_previous_image.rs`, which replays statements of older images;
contract fixtures under `specs/`; interface locale tests.

## R7 Checks available to a task

`cargo-test:<target>` runs one test target of `lewo_tests`; `cargo-package-filter:api_runtime:<filter>` runs filtered tests of
`api_runtime`. `cargo-workspace-test` runs only the tests whose name contains `architecture_`
(`agent-orchestration/src/validation/cargo-grammar.ts`), so no task check runs the tests inside `knowledge`, `learning` and
`language_profile`; `cargo-clippy` compiles them. Web checks are `web-typecheck`, `web-test-unit`, `web-build` and `web-browser` (all
browser tests against the guided server). `web-test-unit` also loads `web/tests/browser-matrix/rc-stack.ts` through `web/tests/app/`,
and that file reads the catalogue file when it is loaded.

**Decision**: a task that changes code or tests inside these three crates tells the executor to run the unit tests of the crate and to
report the result; quickstart step 1 runs the whole workspace. Tasks that edit browser tests declare `web-browser`. The browser matrix of
release candidates has no check that runs it; its helper is covered by `web-typecheck` and `web-test-unit`. The task that renames the
catalogue file changes the path in the four web test files that read it and declares the web checks.
