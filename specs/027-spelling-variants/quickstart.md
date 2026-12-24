# Quickstart: Regional Spelling Variants

The acceptance gate of the feature. The coordinating agent runs it after all tasks are accepted and before the owner accepts the feature, on a
separate local PostgreSQL 19 cluster, never on `lewo.app`. The reasons for each step are in [plan.md](plan.md#design-and-verification).

**Blocked by 028**: the baseline revision below is replaced by the accepted `main` that contains 028.

## Fixed inputs

| Input | Value |
|---|---|
| Baseline revision (A) | `bf8553ff86b3f6cca06d9eadfea6fa56e57e36bb`, `wiktextract-mapping/4` |
| Measured revision (B) | Accepted tip of the branch, `wiktextract-mapping/5`; recorded in the evidence |
| Source file | `raw-wiktextract-data.jsonl.gz`, SHA-256 `5ff2c072f8099f2d2ce484bd6957bf179f046d2ad37bc36555edf8bb84cb5291` |
| Languages | `ru`, `fr`, `it`, `pt-BR`, `pt-PT`, `ar`, `he`, `sr-Cyrl`, `sr-Latn`, `zh-Hans`, `zh-Hant`; typed language `en` |
| Words | Queue positions 1–10,000, and the area of influence computed once on B; both saved as files and used by every run |
| Start state | Empty L1 and L2, both frequency sources of 020 loaded, one active dictionary version, `rank` done |

Stop when the runner's precondition fails: `git diff --quiet bf8553f` on the five files named in plan.md.

## Steps

1. **Prepare.** Database `m0`: all migrations of the branch, both frequency sources (runbook, section 6), no dictionary.
2. **Import.** Clone `m0` to `m_a` and to `m_b`. In `m_a`, `knowledge_import` built from the baseline imports the file as
   `enwiktionary-2026-10-01-r4`; in `m_b`, the one built from the branch imports it as `enwiktionary-2026-10-01-r5`. Activate and `rank` both.
   Record time and peak resident memory of each import and the counters.
3. **Structure (SC-003).** Compare the digests of `m_a` and `m_b`. Import the file into `m_b2`, a second clone of `m0`, and compare it with `m_b`.
4. **Clone for each run.** `run_a` from `m_a`; `run_b`, `run_025`, `run_alt` and `run_gloss` from `m_b`. In the last three set the links of the
   rules left out to NULL and check that the SC-003 digests stay those of `m_b`:

   ```sql
   UPDATE knowledge.l0_entry_senses SET alternative_of = NULL, alternative_rule = NULL
    WHERE alternative_rule = ANY ('{spelling-gloss/1}');  -- run_alt
   ```

5. **Measure.** Each database runs the warm-up, then the measured passes with the requested set `native` and then `all`:

   ```bash
   LEWO_LOOKUP_COVERAGE_DATABASE_URL=… LEWO_LOOKUP_COVERAGE_WORDS=words.txt LEWO_LOOKUP_COVERAGE_OUTPUT=b.jsonl \
     cargo test --locked --release --manifest-path backend/Cargo.toml -p lewo_tests \
     --test knowledge_lookup_coverage -- --ignored measure
   ```

   No run starts from a database that another run has used.
6. **Compare** with the ignored test `compare`: `run_a` with `run_025` must be equal (control); `run_a` with `run_b` gives SC-001 and SC-002;
   `run_alt` and `run_gloss` give the share of each rule. Look at all 15 words of
   [research R9](research.md#r9-a-new-link-can-push-out-a-025-link) one by one.
7. **Time (SC-004).** On `run_a` and `run_b`, one connection, 200 fixed words in each of the three groups, three rounds in the order A B, B A, A B.
8. **Rollback.** In a clone of `run_b`, the baseline `knowledge_import` imports the file as `enwiktionary-2026-10-01-r4-back`, activates and ranks.
   Before activation run `ANALYZE` as the runbook says. After the warm-up the results for the area of influence must equal those of `run_a`.
9. **Review** all distinct labels, endings and refusals, and each word that differs from [research.md](research.md#r5-forecast).
10. Run the full Rust workspace and web suites.

Results go to `evidence/coverage.md` as report sections A–K of the owner's brief. Import on `test`, the release, its entry in
`docs/announcements.md` and every step on `lewo.app` follow only after the owner accepts that report.
