# Quickstart: Three-Language Catalogue

The acceptance gate of the feature. The coordinating agent runs steps 1 and 2 after all tasks are accepted. Steps 3 to 6 are done on
`test.lewo.app` after the owner allows the release there. Nothing here touches `lewo.app`.

## Fixed inputs

| Input | Value |
|---|---|
| Source file | `raw-wiktextract-data.jsonl.gz`, SHA-256 `5ff2c072f8099f2d2ce484bd6957bf179f046d2ad37bc36555edf8bb84cb5291` |
| Baseline report | the import report of `enwiktionary-2026-10-01-r5` saved on the stand |
| New label | `enwiktionary-2026-10-01-r6` |

## Steps

1. **Suites.** On the accepted tip run the full workspace tests (`cargo test --locked --workspace`, which also runs the tests inside
   `knowledge`, `learning` and `language_profile` that no task check runs), the web unit tests and the web build. All pass.
2. **One place (SC-003).** `git grep -n -E '"(ar|he|fr|it|pt-BR|pt-PT|zh|zh-Hans|zh-Hant)"' -- backend/crates/knowledge/src
   backend/crates/learning/src backend/crates/api_runtime/src web/src` lists no line outside the interface locale texts of
   `web/src/shared/i18n/`. `git grep -n 'language-catalogue/v1.json' -- backend web deploy` lists nothing.
3. **Release on the stand.** Deploy the image. The catalogue step prints that version 2 is published. The onboarding screen offers English,
   Russian and Serbian with two scripts (SC-001).
4. **Import (SC-002).** Import the pinned file under the new label, activate it and run `rank` by the runbook. The report shows the same
   number of translations in `ru`, `sr-Cyrl` and `sr-Latn` as the baseline report, 1,881,477 English entry senses (SC-002) and no other
   language.
   `coverage --top 1000,3000,10000` lists `ru`, `sr-Cyrl` and `sr-Latn`.
5. **Leftovers (SC-004).** Run `deploy/scripts/language-leftovers.sql` as the database administrator. If a count is above 0, reset the
   stand database by the runbook, repeat step 4 and run it again.
6. **Words.** With native Russian look up `dog`, `colour`, `tarp` and `собака`; with native Serbian (Latin) look up `dog`. Each shows
   translations as before the release.

Record the outputs of steps 3 to 6 in `evidence/stand.md`.
