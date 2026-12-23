# Production launch of feature 025

Owner approved on 2026-12-23: merging PR #23 with the release, the import, and then, with the import report, `activate` and `rank`.

| Step | Result |
|---|---|
| PR #23 merged | `main` at `4e02318`; full CI on the branch passed |
| Release | Image `sha256:fd9701a2…`, migration 6012, `/`, `/live`, `/ready` 200. The CI job on `main` is red: its first status poll got HTTP 404; receiver run 51358143240 reported `deployed` |
| `import` `enwiktionary-2026-10-01-r4` | 428 s; report equal to `r3` |
| `activate` | 6 s; `enwiktionary-2026-10-01-r3` superseded |
| `rank` | 236 s; 995,308 positioned and 493,232 folded units; memory guard never triggered |
| Before and after | First 5,000 queue rows and the coverage report for 1,000, 3,000 and 10,000 units equal |

`/ready` answered 200 in every probe during the import and `rank`. Production holds no learning units. Database 4,049 MB, disk 32 GB free.
The lookup page was not opened on `lewo.app`; the links and Russian translations were read from the database.
