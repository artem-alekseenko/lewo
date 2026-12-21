# L0 measurement on the pinned file

- Task: LEWO-018-T066, cancelled before merge (owner decision, 2026-12-21) and measured on
  the same day after the release, before the flag is enabled on production.
- Stand: test.lewo.app, image of commit `1d04b47` (code of `c839ab3`), 4 vCPU, 3.8 GB RAM,
  shared with production.
- File: `raw-wiktextract-data.jsonl.gz` from kaikki.org, dump 2026-10-01, 3,082,476,978 bytes,
  SHA-256 `5ff2c072f8099f2d2ce484bd6957bf179f046d2ad37bc36555edf8bb84cb5291`.

| Measure | Limit | Result |
| --- | --- | --- |
| Import duration | ≤ 60 min (R5) | 6 min 13 s, then a few seconds to activate |
| Peak resident memory of `knowledge_import` | record | 20.7 MB |
| Lowest available host memory during import | record | 1,762 MB |
| L0 size | ≤ 3 GiB in total (R5) | 1,220 MB, whole database 1,232 MB |
| SC-003: 1,000 most frequent English words, set en, ru, fr | ≥ 90% | 95.5% |
| Compressed database dump | record | 77 MB, 20 s |

Rows: 1,947,241 English senses. Translations: `ar` 41,506, `fr` 128,770, `he` 25,955,
`it` 97,652, `pt-BR` 100,059, `pt-PT` 99,529, `ru` 142,845, `sr-Cyrl` 24,681, `sr-Latn` 9,222,
`zh` and `zh-Hans` 91,937 each, `zh-Hant` 92,403.

Dropped: `skipped_lines` 9,622,370, `missing_gloss` 1,335, `invalid_gloss` 0, `invalid_form` 6,439,
`ambiguous_untagged` 1, `unmapped_code` 2,901,812, `unmapped_variant` 30,011, `duplicates` 4,162.

## SC-003 method

The list is the first 1,000 purely alphabetic words of the 2018 English OpenSubtitles list
(hermitdave/FrequencyWords, `en_50k.txt`). It includes fragments such as `didn` and names.
Each word went through the real `lookup` with native language `ru`, on a workstation with the
same file and code. A word counts when one of the served meanings has both a Russian and a French
translation. For 96.9% of the words the first meaning shows a Russian cue. With 8 parallel
lookups the first lookup of a word took 160 ms at p50 and 428 ms at p95, a repeated one 36 ms
and 103 ms.

Two earlier results are void. The first import gave 83.3%, because inflected forms such as `is`
had no translation. The next one gave 94.5% from SQL over L0 that ignored the limit of 20
meanings, while lookup filled the list with untranslated ones (found by the owner with `run`).

SQL over L0, without the limit and with the earlier base-form rule:
words with English and one other language, same list: `ar` 94.4%, `fr` 96.8%, `he` 90.4%,
`it` 96.0%, `pt-BR` and `pt-PT` 96.8%, `ru` 96.9%, `sr-Cyrl` 83.2%, `sr-Latn` 26.9%, `zh`,
`zh-Hans` and `zh-Hant` 95.5%.

## Still open

- SC-002 (load) is not measured.
- Serbian Latin coverage is low, because the source rarely lists Latin forms.
