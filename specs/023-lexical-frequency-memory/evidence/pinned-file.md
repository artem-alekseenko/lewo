# Acceptance on the pinned file and the stand

Measured on 2026-12-23 at `82d98fe` (campaign completed, tasks T001–T004 accepted).

| Criterion | Result | Verdict |
|---|---|---|
| SC-001 peak resident memory of `rank` ≤ 400 MB | 757 MB on the workstation (022: 1.45 GB) | **fail** |
| SC-002 units and ranks equal to 022 | 1,488,540 units and 1,997 ranks; digests of ordered rows equal | pass |
| SC-003 `rank` on the stand without the memory guard, ≤ 10 min | 83 s; host available memory never below 1,049 MB (about 1,830 MB before) | pass |

Full workspace suite: fmt, clippy and 2,209 tests passed, none failed.

On the stand (`test` at `ff8759b`, image `05c9c960…`) `queue` and `coverage` ran after `rank`: the top-1000 report took 12 s.
`/ready` stayed 200 throughout.

## Remaining memory

The rest of the 757 MB is the unit part of the build: all 1.17 million English headwords with display forms and base forms, and the
fact and display maps, are held at once. Reaching 400 MB needs headwords read as a stream and display forms equal to their key not
stored. The stand criterion SC-003 passes with this margin; the owner decides whether SC-001 needs another feature.
