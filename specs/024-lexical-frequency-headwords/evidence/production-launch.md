# Production launch of features 020–024

Owner approved on 2026-12-23: release to `main`, the CVE-2026-146838 exception, and enabling the new dictionary data on `lewo.app`.

| Step | Result |
|---|---|
| PR #21 merged | `main` at `fbac034`; full CI on the branch passed |
| Release | First receiver run refused by GitHub billing; after the owner made the repositories public, the failed job was rerun. Image `sha256:4a1e7da0…`, migrations up to 6011, `/`, `/live`, `/ready` 200 |
| Digests | Snapshot, Wordfreq and WordNet files `OK` against `SHA256SUMS` |
| `import` `enwiktionary-2026-10-01-r3` | 380 s; report equal to the stand |
| `activate` | 7 s; `enwiktionary-2026-10-01` superseded |
| `frequency` | 8 s and 5 s |
| `rank` | 179 s; 995,308 positioned and 493,232 folded units; memory guard never triggered |
| `queue`, `coverage` | Equal to the stand; `/ready` 200 afterwards |

Production holds no learning units yet, so no user entry could be affected. Database 2,798 MB, disk 35 GB free.
