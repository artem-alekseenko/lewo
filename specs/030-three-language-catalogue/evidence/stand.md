# Stand run of feature 030

On 2026-12-26 the owner approved the deployment of the branch to `test.lewo.app` with the import and activation of
`enwiktionary-2026-10-01-r6`, and after the import report approved the activation with the difference described below. File `5ff2c072…`,
image `sha256:7ba468fb…`, branch `test` at `e12d1d52`, deployment run 51909194404.

| Step | Result |
|---|---|
| Release | catalogue version 1 `retired`, version 2 `active`; `/ready` 200 |
| `import` | exit 0, 11,121,531 lines, 210 batches; the time was not measured |
| `activate` | exit 0, 8 s; `r5` superseded, its rows are kept until 2026-12-31 |
| `rank` | exit 0, 158 s; 995,252 positioned units, 493,215 folded |
| `coverage --top 1000,3000,10000` | lists `ru`, `sr-Cyrl` and `sr-Latn` only |
| Leftover query | all seven counts are 0 (SC-004) |
| Stored forms without a search key | 0 |

## Import report against `r5`

| | `r5` | `r6` |
|---|---|---|
| Translations `ru` | 142,845 | 142,845 |
| Translations `sr-Cyrl` | 24,025 | 24,025 |
| Translations `sr-Latn` | 33,877 | 33,877 |
| Other languages | 9 | none |
| English entry senses | 1,947,261 | 1,881,477 |
| of them from definitions | 1,792,109 | 1,792,109 |
| of them from headings of translation tables | 153,590 | 87,872 |
| `unmapped_code` | | 3,395,794 |

The last two English rows count distinct meanings; the rows above them count stored rows.

The kept translation rows of the two versions are identical: a comparison of meaning, language, keys, form, labels and derivation finds
0 differing rows. No kept translation lost its English meaning, and `r6` has no meaning that `r5` lacks.

`r6` stores 65,784 fewer English entry senses (65,714 distinct meanings of 56,157 words). Every one of them is a sense that the import adds
from the heading of a translation table when no definition has the same text. Under rule 5 these headings had translations only in the
removed languages; under rule 6 nothing refers to them, so no row is added. 73 words had only such senses and are no longer in the
dictionary, for example `phosphylation` with the "meaning" `Translations`. The specification first required equal numbers of English entry
senses. The owner accepted the difference on 2026-12-26, and AC-US2-001, AC-US2-003 and SC-002 were corrected.

The queue was not compared with a queue of `r5`: `rank` deletes the build of the previous version. Against the queue recorded for feature
020 it has 56 fewer positioned and 17 fewer folded units, 73 in total.

## Coverage

| First units | Words in the dictionary | Words with a translated meaning | `ru` words | `sr-Cyrl` words | `sr-Latn` words |
|---|---|---|---|---|---|
| 1,000 | 989 | 859 | 856 | 700 | 759 |
| 3,000 | 2,981 | 2,537 | 2,532 | 1,863 | 2,043 |
| 10,000 | 9,879 | 7,661 | 7,634 | 4,395 | 5,057 |

## Words

| Word | Meanings `r5` | Meanings `r6` | With `ru` | With `sr-Latn` |
|---|---|---|---|---|
| `dog` | 43 | 43 | 5 | 1 |
| `colour` | 3 | 3 | 0 | 0 |
| `color` | 45 | 45 | 11 | 1 |
| `tarp` | 3 | 3 | 0 | 0 |
| `tarpaulin` | 8 | 7 | 2 | 1 |
| `собака` | 3 | 3 | | |

The numbers of meanings with `ru` and `sr-Latn` are equal in both versions. `colour` and `tarp` take their translations from `color` and
`tarpaulin` through the alternative links. `tarpaulin` lost one heading sense without a Russian or Serbian translation.

Not checked: the lookup page and the onboarding screen in the browser. The stand asked for a login. The words were compared in the database
rows of the two versions. Forms of removed languages were absent from the stand before the activation, so the stand did not exercise the
withdrawal of such forms; the test of T034 covers it.

The logs are in `/root/lewo-030/` on the stand host.
