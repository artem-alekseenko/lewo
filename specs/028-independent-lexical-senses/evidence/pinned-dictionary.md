# Acceptance run on the pinned dictionary

Date: 2026-12-24. Old lookup: `bf8553f` (`main`). New lookup: `08441de`. Both wrote their results with the writer of `knowledge_lookup_compare`
over the same local databases: A with the links of 025, B with the links of 027 added. No step touched `test` or production.

| Criterion | Result | Status |
|---|---|---|
| SC-001 | 19,414 words, native `ru`: 40,442 own meanings and 33,143 translations, none lost. 2,025 frequent words, 11 native languages: 105,644 and 196,527, none lost. The 75 words of 027 on B: 836 own meanings with all languages and 836 with the native one only, none lost | PASS |
| SC-002 | Removed meanings: 217, 259, 119 and 63 in the four runs, all structural notes. Lost coverage 0, changed first meaning 0 | PASS |
| SC-003 | Changed `ConceptId`, `SenseId` or provenance 0; no `Concept` twice | PASS |
| SC-004 | 141 words on two empty copies: equal logical content of lookup records, lexemes, concepts, senses and provenance. Digests of A and B are equal before and after all repeated runs | PASS |
| SC-005 | p95 old / new: direct 50 / 48 ms, base word 104 / 104 ms, full word 48 / 43 ms (200 words, 3 alternating runs, nothing else running) | PASS |
| SC-006 | See below | reported |

| Result size | Mean old / new | p95 | Longest | Above 20 | Above 40 |
|---|---|---|---|---|---|
| 19,414 words, native `ru` | 8.3 / 9.3 | 20 / 23 | 20 / 40 | 17% | 0 |
| 2,025 words, 11 native languages | 14.3 / 16.4 | 20 / 27 | 20 / 50 | 43% | 7 pairs |

**Compared with `main` without the 027 links**, the 75 words lose no meaning and no coverage on B either; only structural notes go. This is the
evidence that SC-002 of 027 can be met for this class. The first meaning changes there because the new links give a native-language translation.

**Method.** Whether a removed meaning is a note was decided with the links stored in the dictionary and the wording of data-model.md, not with the
`compare` test. That test knows no links and tries only words that appear in the result. It therefore reported 20 pure notes of the 141-word run
as losses, for example "simple past and past participle of colour" for `coloured`, whose result names `colored`. This errs on the safe side,
but should be corrected before 027 uses the test.

## Suites

| Suite | Result |
|---|---|
| `cargo test --workspace`, load and timing tests included | 2,249 passed, 0 failed, 2 ignored (the two tests of this feature that need a real database, used above) |
| `vitest run` | 774 passed in 84 files |
| `vue-tsc --noEmit` | passed |
| `scripts/contracts/verify-generated.sh` | passed |
| Playwright browser tests | not run; no screen code changed |
