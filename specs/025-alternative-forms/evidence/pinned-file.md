# Acceptance on the pinned file and the stand

Measured on 2026-12-23 at `ed2815a` (campaign completed, tasks T001–T008 accepted). Stand: `test` at `75af428`, image `59e33184…`.
Production was not touched.

| Criterion | Result | Verdict |
|---|---|---|
| SC-001 `tarp` on test.lewo.app | `брезе́нт` and `тент` from `tarpaulin` first; the verb `tarp` stays last; the clipping line is gone | pass |
| SC-002 units and ranks equal to 024 | 1,488,540 units and 1,997 ranks; digests of ordered rows before and after on the stand equal | pass |

Checked on the page with a Russian, English and Serbian (Latin) set: `tarps` gives the same meanings, with `tarp` named at its verb; `exam`
gives `осмо́тр`, `экза́мен` and `прове́рка` from `examination`; `dog` shows only its own meanings.

| Step on the stand | Result |
|---|---|
| `import`, label `enwiktionary-2026-10-01-r4` | 405 s; report equal to the previous import; 136,051 of 1,947,261 senses carry a link |
| `activate` | 7 s; the saved entry unchanged |
| `rank` | 141 s; memory guard never triggered |

Suites: fmt, clippy and 2,220 Rust tests passed, none failed; web unit tests, build and contract drift passed; browser tests 44 passed,
4 skipped.

Seen on the page: meanings without a native-language translation still show the English definition. That is the separate feature of AI
translations.
