# Acceptance on the pinned file

Measured on 2026-12-22 on the workstation by the coordinating agent, following [quickstart](../quickstart.md), on the database of the
[021 evidence](../../021-lexical-frequency-fixes/evidence/pinned-file.md) with `114e202` (022, all 5 tasks), release build.

## Whole workspace suite

`lewo_tests` 1,139 passed, 1 failed; other packages 1,064 passed, 1 failed. Both failures are timing-sensitive under full parallel
load and pass alone: `learning_entries_rights_page_isolate_export_and_delete` (order of entries created in one millisecond; passed
three of three runs alone; the feature changed only the rule name in that file, in 021) and `account_policy`
`concurrent_sync_every_crash_boundary_exact_replay_and_propagation` (as in 020 and 021). `cargo fmt --check` and `clippy -D warnings`
are clean.

## Results

| Measure | Result | Limit | Verdict |
|---|---|---|---|
| SC-001 | 6011 applied, then two `rank` runs: `queue_units` 489 → 244 → 244 MB; 020 tables with indexes 567 → 323 → 323 MB | ≤ 350 MB | Pass |
| SC-002 | `rank` 26.7 s, 25.8 s, and 24.9 s after the next activation | ≤ 10 min | Pass |
| SC-003 | Labels on Serbian rows after import and activation of `enwiktionary-2026-10-01-r4`: `Serbia` 245, `Ekavian` 188, `Serbian` 136 (569, as in 021); unverified Serbian forms 340 / 833 / 1,590 (as in 021) | ≥ 569; ≤ 021 | Pass |
| SC-004 | With `MAINTAIN` on `l0_entry_senses` revoked from `lewo_knowledge_import`: `knowledge import failed: role lacks MAINTAIN on the L0 sense or translation table; apply migration 6010`, exit 1, version stayed `imported`. After the grant was restored, activation took 8.3 s | Named stop | Pass |

Import report of 022 equals 021 in every language count and Serbian count; `duplicates` is 4,208 instead of 4,201, because Serbian
duplicates across lines are now counted in the held rows instead of being skipped silently by the database. No sense, lexeme or
concept changed or disappeared, and no concept key changed, in this activation.

## Finding

`TRUNCATE` is not MVCC-safe (T002 review): a `queue` or `coverage` run whose snapshot predates the commit of a concurrent `rank` and
that reads `queue_units` afterwards sees no units. Operator commands only; rerunning gives the right result. The fix is for `queue`
and `coverage` to take the lock `knowledge.frequency` before they read.
