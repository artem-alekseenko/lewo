# Acceptance on the pinned file and the stand

Measured on 2026-12-23 at `9017f92` (campaign completed, tasks T001–T003 accepted).

| Criterion | Result | Verdict |
|---|---|---|
| SC-001 peak resident memory of `rank` ≤ 400 MB | 557 MB on the workstation (023: 757 MB, 022: 1.45 GB) | **fail** |
| SC-002 units and ranks equal to 023 | 1,488,540 units and 1,997 ranks; digests of ordered rows equal | pass |
| SC-003 `rank` on the stand without the memory guard, ≤ 10 min | 128 s; host available memory never below 1,400 MB (2,010 MB before) | pass |

Full workspace suite: fmt, clippy and 2,209 tests passed, none failed. Stand: `test` at `9c17752`, image `5e48eda5…`; `/ready` stayed 200.

## Remaining memory

Resident memory sampled each second grows while Wordfreq rows and headword pages fill the fact map (343 MB at 15 s), peaks at 517 MB
while the domain ordering turns the map of 1.49 million keys into the unit list, and stays at 438 MB while units are written.
`MALLOC_ARENA_MAX=1` changes nothing (556 MB). The fact map and the unit list together are the holder; a further cut needs a compact
representation of keys (for example numbered keys) or ordering inside PostgreSQL.

## Owner decision (2026-12-23)

The memory target of `rank` is lowered to 600 MB. The measured 557 MB meets it, so SC-001 passes under the new target. A compact
representation of keys or ordering inside PostgreSQL is deferred until the data grows. Features 020–024 go to production together.
