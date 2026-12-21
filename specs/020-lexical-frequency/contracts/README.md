# Contracts

## HTTP

No change. `specs/018-vocabulary-core/contracts` stays the canonical source.

## Operator command

`knowledge_import` (existing binary, `LEWO_DATABASE_KNOWLEDGE_IMPORT_URL`). Exit code 0 on success, non-zero on any failure. `import` and
`activate` keep their arguments.

| Command | Result |
|---|---|
| `frequency --source wordfreq-en\|wordnet-3 --file PATH --sha256 DIGEST --version-label LABEL` | Loads one file, or prints `unchanged` |
| `rank` | Builds the order for the active dictionary version |
| `queue --limit N` | TSV: position, word, lemma Zipf, form Zipf; `unknown` where absent |
| `coverage --top N[,N...]` | Report of [data-model.md](../data-model.md), plain text |

## Frequency files

UTF-8, LF, tab-separated, sorted by the first column, one header line, at most 64 KiB per line.

| Source | Header |
|---|---|
| `wordfreq-en` | `form	zipf` |
| `wordnet-3` | `sense_key	lemma	pos	tag_count	gloss`, empty `tag_count` for unknown, `pos` one of noun, verb, adjective, adverb |
