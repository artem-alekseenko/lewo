# Quickstart: Regional Spelling Variants

The coordinating agent runs this after the tasks are accepted, on a separate local PostgreSQL 19 database, never on `lewo.app`.

1. **Prepare.** Apply all migrations of the branch. Load both frequency sources as in the runbook, section 6.
2. **A: before.** With `knowledge_import` built from `main` (rule 4), import the pinned file as `enwiktionary-2026-10-01-r4`, activate, `rank`.
   Save the digests of concept keys, translations, queue units and meaning ranks, then run the measurement:

   ```bash
   LEWO_LOOKUP_COVERAGE_DATABASE_URL=… LEWO_LOOKUP_COVERAGE_OUTPUT=a.tsv \
     cargo test --locked --release --manifest-path backend/Cargo.toml -p lewo_tests \
     --test knowledge_lookup_coverage -- --ignored measure
   ```

3. **B: after.** With `knowledge_import` built from the branch, import the same file as `enwiktionary-2026-10-01-r5`, activate, `rank`, save the
   digests and measure into `b.tsv`. Repeat with only the 025 rule, and with it plus each new rule, for the share of each rule.
4. **Compare** `a.tsv` and `b.tsv` with the ignored test `compare` of the same target.
5. **Time.** Compare import, activation and `rank` times, and p95 of a repeated lookup for `en`, `ru` and `sr-Cyrl` measured as for 021 SC-005.
6. **Review** all distinct labels, refusals and the words of SC-001 that differ from [research.md](research.md#r5-forecast).
7. Run the full Rust workspace and web suites.

Results go to `evidence/coverage.md` as report sections A–K of the owner's brief. Import on `test`, the release, its entry in
`docs/announcements.md` and every step on `lewo.app` follow only after the owner accepts that report.
