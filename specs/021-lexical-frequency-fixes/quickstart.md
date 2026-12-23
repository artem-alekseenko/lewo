# Quickstart: Lexical Frequency Follow-up Fixes

## Local checks

Each task names its `lewo_tests` targets. After the campaign the coordinating agent runs the whole workspace suite locally.

## Acceptance on the pinned file

After the campaign, before any release, the coordinating agent repeats the 020 measurements
([020 quickstart](../020-lexical-frequency/quickstart.md#acceptance-on-the-pinned-file)) on the workstation with the 020 image as
"before", and writes `evidence/pinned-file.md`:

| Measure | Method | Limit |
|---|---|---|
| SC-001 | 020 SC-001 checks | ≥ 99.9% |
| SC-002 | Wall time of `activate` started immediately after `import`, no manual `ANALYZE` | ≤ 60 s |
| SC-003 | Wall time of `coverage --top 1000,3000,10000` | ≤ 60 s |
| SC-004 | Identifiers before and after activation under rule 3 | Equal except counted withdrawals |
| SC-005 | p95 of repeated lookups, `en`, `ru`, `sr-Cyrl` | ≤ +20% of 020 |
| SC-006 | Size of the 6009 tables and 020 indexes | ≤ 350 MB |

Also recorded: `sr_ekavian_pair` and the number of unverified Serbian forms, before and after.

## Rollback rehearsal on the test stand

As in 020, with owner approval for the stand, following the runbook section on starting the previous image without its `migrate`.
