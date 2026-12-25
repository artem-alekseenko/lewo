# Production launch of features 027 and 029

On 2026-12-25 the owner approved the merge of PR #26 with the release, the import, `activate` and `rank` on the stand and on `lewo.app`, and
later the direct fix 029 followed by the same steps. Dictionary `enwiktionary-2026-10-01-r5`, file `5ff2c072…`.

| Step | Stand | `lewo.app` |
|---|---|---|
| Image | `sha256:a36d1eb4…` | `sha256:b24d490f…`, `main` at `16dbeb2`, receiver run 51758218737 |
| `import` | 398 s | 401 s |
| `activate` | 8 s | 8 s |
| `rank` | 209 s | 138 s |
| Least available memory | 1,198 MB | 1,228 MB |
| `/ready` during all steps | 200 in 122 of 122 probes | 200 in 106 of 106 probes |

The link counters equal the acceptance run in both places. The first 5,000 queue rows did not change. Digests of senses, links, translations,
queue and meaning ranks on the stand equal the acceptance database, and those on `lewo.app` equal the stand.

An earlier import on the stand with the image without 029 hung and was stopped after 32 minutes; it left no version. See
[029](../../029-import-link-statistics/spec.md).

Not checked: the lookup page. The stand asked for a login, and `lewo.app` admits no account until the required documents are approved. Lookup
of `colour`, `colours`, `honour` and `favorite` was checked through the application code on the acceptance database.

The rows of `r4` are kept on `lewo.app` until 2026-12-30.
