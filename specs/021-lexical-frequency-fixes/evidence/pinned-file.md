# Acceptance on the pinned file

Measured on 2026-12-22 on the workstation by the coordinating agent, following [quickstart](../quickstart.md#acceptance-on-the-pinned-file).

## Setup

- Same workstation, database, pinned dictionary, Wordfreq and WordNet files and pinned list as the
  [020 evidence](../../020-lexical-frequency/evidence/pinned-file.md).
- Before: the 020 database state (`enwiktionary-2026-10-01-r2` active, current build) and the 020 lookup measurements.
- After: `dc7bd82` (021, all 11 tasks), release build. `migrate` applied 6010; the pinned file was imported as
  `enwiktionary-2026-10-01-r3` and activated immediately, without a manual `ANALYZE`; then `rank` and `coverage`.
- Whole workspace suite on `dc7bd82`: `lewo_tests` 1,135 passed; other packages 1,064 passed, 1 failed:
  `account_policy` `concurrent_sync_every_crash_boundary_exact_replay_and_propagation`, the same timing-sensitive test that fails
  under full load and passes alone on 020 and on `d59653e`. `cargo fmt --check` and `clippy -D warnings` are clean.

## Results

| Measure | Result | Limit | Verdict |
|---|---|---|---|
| SC-001 | 13,898 of 13,909 checks return their meaning: 99.92%. `ru` 8,885/8,896, `sr-Cyrl` 2,225/2,225, `sr-Latn` 2,788/2,788 | ≥ 99.9% | Pass |
| SC-002 | `activate` right after `import`: 5.2 s (020: 19.7 min, cancelled) | ≤ 60 s | Pass |
| SC-003 | `coverage --top 1000,3000,10000`: 1.8 s | ≤ 60 s | Pass |
| SC-004 | No kept lexeme, concept or sense changed; concept keys unchanged. The 212 senses withdrawn by 020 were deleted with 141 lexemes and 6 concepts that only they used (018 rule for unreferenced withdrawn senses) | Equal except counted withdrawals | Pass |
| SC-005 | Repeated p95: `en` 136 → 133 ms, `ru` 28 → 26 ms, `sr-Cyrl` 14 → 16 ms (+14%) | ≤ +20% | Pass |
| SC-006 | 6009 tables with indexes 567 MB, of which `queue_units` 489 MB; search-key indexes 17 MB | ≤ 350 MB | **Fail** |

First lookups, p95 020 → 021: `en` 510 → 576 ms, `ru` 100 → 277 ms, `sr-Cyrl` 45 → 139 ms. Every key is now asked from the source once
per active version (ADR 0001).

The 11 remaining SC-001 misses are frequent Russian words (`в`, `вид`, `земля`, `принимать`) whose lookups return the maximum of 20
meanings.

The 018 measure (020 SC-003) stays at 95.5%.

### Import and coverage

Import report equal to 020: `sr_ekavian_pair` 2,003, `sr_out_of_scope_label` 816, `sr_derived_latin` 563. No ijekavian form with an
ekavian counterpart in the same meaning remains in the active version, so the pinned file has no pair split across lines.
Stored labels on Serbian rows: `Serbia` 245, `Ekavian` 188, `Serbian` 136. Unverified Serbian forms: 340 / 833 / 1,590 for the first
1,000 / 3,000 / 10,000 units (020: 345 / 852 / 1,615). `rank` took 22.6 s.

## Findings

1. **SC-006 fails because of table bloat.** `queue_units` holds 1.49 million live rows, about 244 MB as after the first build. `rank`
   writes the new build before it deletes the old one in one transaction, so after the second build the table file is twice as large.
   `VACUUM` makes the space reusable but does not shrink the file. Each further build reuses it, so about 490 MB is the steady state.
2. **Activation does not stop without `MAINTAIN`.** Without the privilege PostgreSQL skips `ANALYZE` with a warning and no error
   (checked with the runtime role). Activation then runs on old statistics. Spec FM-001 requires a stop; the runbook (T011 review
   finding) says it fails.
3. **Labels can still be lost on duplicates** (T005 review finding): deduplication keeps the first of identical rows, which may be
   the unlabelled one.

## Not done here

The rollback rehearsal on the test stand needs owner approval.
