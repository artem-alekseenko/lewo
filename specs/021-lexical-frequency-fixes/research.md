# Research: Lexical Frequency Follow-up Fixes

All measurements: [020 evidence](../020-lexical-frequency/evidence/pinned-file.md), workstation, pinned file, 2026-12-22.

## R1. Activation on stale statistics

The 018 query `FOLLOW_EDITED_SQL` of `revalidation_store.rs` ran 19.7 minutes when activation started 8 seconds before autovacuum
analysed the new L0 rows, and 3.4 seconds after `ANALYZE`. The plan depends on row estimates for the new version, which are zero
before an analyse. Decision: activation analyses both L0 tables before revalidation. PostgreSQL 17 and later allow this to a
non-owner with the `MAINTAIN` privilege; the import role does not own the tables. `ANALYZE` may run inside a transaction but holds a
lock that does not block reads or the insertions of another import. Alternatives: a runbook step (relies on the operator), an
`ANALYZE` at the end of import (the import role has the same privilege problem, and statistics can still be stale after a long pause).

## R2. Coverage query collation

`queue_units.lookup_key` is `COLLATE "C"`; `l0_entry_senses.lookup_key` has the database default (`en_US.utf8`). Comparing them uses
`"C"`, which the L0 index cannot serve: each unit read 3.9 million rows. With `COLLATE pg_catalog."default"` on the unit key the
report took 2.3 seconds and printed the same numbers. Both collations are deterministic, so equality is the same.
No other query joins a 6009 table with L0 on a key.

## R3. Incomplete homographs

All 69 SC-001 misses of 020 returned other meanings of the form but not the expected one; none returned nothing. Lookup is
storage-first: once stored meanings cover the requested languages, sources are not asked (`uncovered` in `lookup.rs`). The stored
meanings came from earlier English lookups. L1 records already tell whether a source was asked for a key at its active version
(`SOURCE_ANSWERED_SQL`). Decision in [ADR 0001](adrs/0001-lookup-completeness.md).

## R4. Serbian pairs across lines

`drop_ekavian_pairs` in `mapping.rs` sees the rows of one line. `snapshot.rs` already holds derived Latin rows until the end of the
snapshot (`DerivedLatinRows`) because lines share meanings. The same holding for Serbian rows (about 60,000 on the pinned file)
lets pairs be decided per meaning over the snapshot, before derivation.

## R5. Confirming labels

`resolve_language` returns only script tags as `variant_tags` for `sh`; `Ekavian`, `Serbia` and `Serbian` are read and discarded.
`concept_key` depends on the English form, category and gloss only, so keeping the labels changes no key.

## R6. Rollback of the image

The 018 `migrate` sets `set_ignore_missing(false)` and refuses a database with 6008 and 6009; Compose starts the app only after
`migrate` succeeds. The 018 lookup code served all pinned lookups without errors on the migrated database with the 020 version active.
The previous image therefore has to be started without its `migrate` one-shot.
