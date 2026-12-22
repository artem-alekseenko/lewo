# Contracts

## HTTP

No change. `specs/018-vocabulary-core/contracts` stays the canonical source.

## Operator command

`knowledge_import` (existing binary, `LEWO_DATABASE_KNOWLEDGE_IMPORT_URL`). Exit code 0 on success, non-zero on any failure. `import` and
`activate` keep their arguments.

| Command | Result |
|---|---|
| `frequency --source wordfreq-en --file large_en.msgpack.gz --sha256 DIGEST --version-label LABEL` | Loads Wordfreq, or prints `unchanged` |
| `frequency --source wordnet-3 --file WNdb-3.0.tar.gz --sha256 DIGEST --version-label LABEL` | Loads WordNet, or prints `unchanged` |
| `rank` | Builds the queue and meaning ranks for the active dictionary version |
| `queue --limit N` | TSV: position, key, display form, lemma Zipf, form Zipf; `unknown` where absent |
| `coverage --top N[,N...]` | The report of [data-model.md](../data-model.md), plain text, each metric as numerator / denominator |

`queue` and `coverage` stop with exit code 2 and the reason (`no build`, `dictionary version changed`, `source changed`, `rule changed`)
when no current build exists. `rank` exits 2 with `source not loaded` when either source is missing.

## Source files

| Source | File | Read |
|---|---|---|
| `wordfreq-en` | `wordfreq/data/large_en.msgpack.gz` of the Wordfreq 3.1.1 package | gzip, MessagePack header `{"format": "cB", "version": 1}`, then lists of strings |
| `wordnet-3` | `WNdb-3.0.tar.gz` from Princeton | gzip, ustar; members `dict/index.sense`, `dict/data.noun`, `data.verb`, `data.adj`, `data.adv` |

Limits: one string or line at most 64 KiB; a tar member at most 64 MiB; anything else in the archive is skipped.
