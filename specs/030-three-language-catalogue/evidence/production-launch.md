# Production launch of feature 030

On 2026-12-26 the owner approved the merge of PR #31 with the release to `lewo.app`, and the import, `activate` and `rank` of
`enwiktionary-2026-10-01-r6` there after a successful release. File `5ff2c072…`, image `sha256:6079b49b…`, `main` at `0cbea8e3`.

## Release

The first release failed (receiver run 51919828760). Migration 6014 and the catalogue import succeeded, then the `release-state` step
of `config-cherryserver` stopped with `active catalogue does not match reviewed version/digest`. The receiver pinned catalogue version 1
with 14 options including `fr` and `it`. The application did not start, the previous image could not be restored on catalogue version 2,
and `lewo.app` answered 503 from about 08:15 to 08:58 UTC. No volume was deleted.

The owner approved a change of the pinned values: `config-cherryserver` PR #19 (merge `41624ad6`) sets version 2, digest `247776e6…`,
5 options, and requires `ru` and `sr-Latn`. The repeated release (receiver run 51924158549, rerun of Lewo CI run 51918984555) succeeded.

The cause was not found before the merge: the plan of 030 did not read the receiver, and the stand has no `release-state` step.
A change of the catalogue file needs the paired change in `config-cherryserver` first.

## Dictionary

| Step | Stand | `lewo.app` |
|---|---|---|
| `import` | not measured | 338 s |
| `activate` | 8 s | 8 s |
| `rank` | 158 s | 132 s |
| Least available memory | not measured | 1,556 MB during `import`, 1,230 MB during `activate` and `rank` |
| `/ready` during the steps | not measured | 200 in 33 of 33 probes |

The import report on `lewo.app` equals the stand report line by line: 1,881,477 English entry senses, translations `ru` 142,845,
`sr-Cyrl` 24,025, `sr-Latn` 33,877, no other language. The queue has 995,252 positioned and 493,215 folded units in both places.
The difference from `r5` is described in [stand.md](stand.md).

The rows of `r5` are kept on `lewo.app` until 2026-12-31.

Not run on `lewo.app`: the leftover query, the coverage report and the lookup page. `lewo.app` admits no account until the required
documents are approved.

The logs are in `/root/lewo-030/prod/` on the host.
