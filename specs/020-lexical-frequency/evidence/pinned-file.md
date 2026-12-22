# Acceptance on the pinned file

Measured on 2026-12-22 on the workstation by the coordinating agent, following [quickstart](../quickstart.md#acceptance-on-the-pinned-file).

## Setup

- Workstation: 16 cores, 31 GiB RAM, WSL2. PostgreSQL `postgres:19.0@sha256:f8f9045d…a80c6` in Docker, database collation `en_US.utf8`.
- Before: product code of `d59653e` (018), release build. After: `623ed7a` (020, all 35 tasks), release build.
- Dictionary: `raw-wiktextract-data.jsonl.gz`, SHA-256 `5ff2c072f8099f2d2ce484bd6957bf179f046d2ad37bc36555edf8bb84cb5291`.
  Imported as `enwiktionary-2026-10-01` by 018 and as `enwiktionary-2026-10-01-r2` by 020.
- Wordfreq `large_en.msgpack.gz` 1,494,836 bytes, SHA-256 `dffae806…8b05c`. WordNet `WNdb-3.0.tar.gz` 10,518,425 bytes, SHA-256
  `658b1ba1…46dc8`. Both match [research.md](../research.md).
- Pinned list: first 1,000 `[a-z]+` words of `en_50k.txt`, SHA-256 `be4f6ba5…46014` (matches).
- Lookups go through `KnowledgeLookupRuntime::lookup` with source `wiktionary-en-wiktextract`, 8 in parallel, each list twice (first
  and repeated). The harness was a temporary ignored test and is not committed.

## Results

| Measure | Result | Limit | Verdict |
|---|---|---|---|
| SC-001 lookup correctness | 13,853 of 13,922 unmarked forms return their meaning: 99.50%. `ru` 8,904/8,904, `sr-Cyrl` 2,217/2,227, `sr-Latn` 2,732/2,791 | ≥ 99% | Pass |
| SC-002 Serbian scripts | `sr-Latn` 23,375 meanings, `sr-Cyrl` 16,837 | Latn ≥ Cyrl | Pass |
| SC-003 018 measure (`en` → `ru` and `fr`) | 95.5% before, 95.5% after | ≥ 95% | Pass |
| SC-004 p95 repeated lookup | `en` 207 → 136 ms, `ru` 46 → 28 ms, `sr-Cyrl` 133 → 14 ms | ≤ +20% | Pass |
| SC-005 identity | 18,656 lexemes, 28,192 concepts, 50,530 senses: none missing or changed. 212 senses withdrawn (188 `sr-Cyrl`, 24 `sr-Latn`, all ijekavian) | Equal except counted withdrawals | Pass |
| SC-006 durations | `import` 154 s (018: 157 s); `activate` 3.4 s; `frequency` 2.4 s and 1.4 s; `rank` 23.7 s; `coverage` 2.3 s | 60 / record / 10 / 10 min | Pass, see finding 1 |
| SC-007 storage | New tables 322 MB (`queue_units` 244 MB, `sense_counts` 42 MB, `form_frequencies` 34 MB), new indexes 9 MB | ≤ +200 MB | **Fail** |

First lookups, p95 before → after: `en` 506 → 510 ms, `ru` 111 → 100 ms, `sr-Cyrl` 259 → 45 ms.

SC-001 counts each distinct (language, unmarked form, meaning) of the list's meanings in the active version. Unmarked means
U+0300, U+0301, U+0304, U+030F and U+0311 removed after a vowel or `r`. A form counts when the lookup returns the concept of that meaning.
Before the change, 1,598 of 5,295 unmarked Russian forms were found at all.

The 56 `sr-Cyrl` timing forms that 020 no longer finds come from the 018 version and are all ijekavian forms that 020 drops (`бољети`,
`посљедњи`, `цјѐлов`). None of them is in the new version under any key.

### Import report of 020

`sr-Cyrl` 24,025 and `sr-Latn` 33,877 translations (018: 24,681 and 9,222). Dropped: `unmapped_variant` 3,715 (018: 30,011),
`sr_out_of_scope_label` 816, `sr_ekavian_pair` 2,003, duplicates 4,201. Derived `sr_derived_latin` 563. Other languages are unchanged.

### Queue and coverage

The queue has 995,308 positioned and 493,232 folded units. Its head is `the, to, and, of, a, in, i, is, that, for`; position 16 is `00`.

| | Top 1,000 | Top 3,000 | Top 10,000 |
|---|---|---|---|
| Words in the dictionary | 989 | 2,981 | 9,879 |
| Words with a translated meaning | 880 | 2,620 | 8,111 |
| Meanings with a translation | 5,768 / 23,169 | 13,582 / 55,531 | 29,745 / 129,541 |
| Fully translated meanings | 913 | 2,131 | 4,216 |
| Meanings with a rank | 35 | 102 | 300 |
| Not verified Serbian forms | 345 | 852 | 1,615 |

## Findings

1. **Activation right after import can hang.** The first `activate` ran 19.7 minutes in the 018 query `FOLLOW_EDITED_SQL` and was
   cancelled. Autovacuum analysed the new L0 rows 8 seconds after the plan was made from statistics without them. After `ANALYZE` the same
   activation took 3.4 s. The query predates 020; 020 makes it the first full re-import. The runbook should run `ANALYZE` on the L0 tables
   before `activate`, or activation should do it.
2. **`coverage` scanned all of L0 for every unit.** New tables declare `lookup_key` `COLLATE "C"`, while L0 uses the database default.
   The comparison takes `"C"` and cannot use the L0 index, so `coverage --top 1000,3000,10000` did not finish in 10 minutes.
   With `COLLATE pg_catalog."default"` on `u.lookup_key` in `coverage_store.rs`, it takes 2.3 s. The measured coverage used that local
   change, which is not committed. No other query joins the new tables to L0 on a key.
3. **SC-007 fails.** The queue holds one unit for every English headword and Wordfreq word, 1.49 million rows. The limit came from an
   estimate in the plan.
4. **Homographs already stored are not completed.** All 69 SC-001 misses return some meanings of the form but not the expected one,
   for example `свет`, `тело`, `biti`. Lookup is storage-first: when the stored meanings already cover the requested languages, it does
   not read the other L0 rows that share the search key. This is 018 behaviour. The spec says search returns both homographs.
5. **Unverified Serbian forms are overcounted.** The list contains ekavian forms such as `реше́ње`, because confirming labels are not
   stored (known follow-up).
6. **Rolling back the image needs care.** The 018 `migrate` refuses a database that has 6008 and 6009 (`set_ignore_missing(false)`), and
   Compose starts the app only after `migrate` succeeds. The 018 code itself serves lookups on the migrated database with the 020 version
   active, without errors. The runbook's rollback section has to say how the previous image starts without its `migrate`.

## Not done here

The rollback rehearsal on the test stand needs owner approval.

## Owner decisions

- 2026-12-22: the owner raised the SC-007 limit to 350 MB. Feature 021 records the new limit; this plan stays unchanged.
- 2026-12-22: the owner accepted findings 1, 2, 4, 5 and 6 as follow-up feature 021.
