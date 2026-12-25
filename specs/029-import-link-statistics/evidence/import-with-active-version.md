# Import with an active earlier version

Measured on 2026-12-25 at `4a1d08c` on the pinned file `5ff2c072…`. Each import started from its own copy of a database with one active
version and fresh statistics of it. A is rule 4 without 027, B is rule 5 with this fix. Order A B B A, one import at a time.

| Import | A | B |
|---|---|---|
| Time | 145, 132 s | 135, 136 s |
| Peak resident memory | 70, 69 MB | 71, 73 MB |

Before the fix the import of B hung on the stand and on a local copy of the same kind.

| Criterion | Result | Verdict |
|---|---|---|
| AC-001, AC-002 | `knowledge_activation_statistics`, 3 tests passed | PASS |
| SC-001 time and memory | Mean 136 s against 138 s; at most 4 MB more | PASS |
| SC-001 links and counters | Dropped and derived counters equal to the import into an empty database; row digests after `activate` and `rank` equal for both runs of B | PASS |
