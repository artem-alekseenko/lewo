# Research: Word Frequency and Dictionary Corrections

Measured on 2026-12-21 on the pinned dump of 2026-10-01 (SHA-256
`5ff2c072f8099f2d2ce484bd6957bf179f046d2ad37bc36555edf8bb84cb5291`), code of `main` at `d59653e`. Scripts:
`docs/lexical-expansion/bench` on branch `docs/lexical-expansion-research`. No open question blocks the plan.

## R1. Where stress marks are removed

- **Decision**: only in the search key. The normalized form, which identifies a `Lexeme`, keeps them.
- **Evidence**: `lexemes_identity_key` and `revalidate::compare` use the normalized form. If it changed, every marked Russian and
  Serbian lexeme would get a new identifier, and saved senses would be withdrawn. The search key is not stored in L2.
- **Consequence**: no data migration. L0 keys come from a new import, L2 keys are filled at activation.
- **Rejected**: strip marks from identity and rewrite records; it merges `за́мок` and `замо́к`.

## R2. Equal keys

- 351 Russian and 47 Serbian meaning groups list two forms that differ only in marks (`догово́р`, `до́говор`).
- Today `l0_translations` allows one row per key, and combining treats equal keys as equal translations. With rule 2 one of the forms
  would vanish and its saved sense would be withdrawn.
- **Decision**: keep the present behaviour through a *match key*, equal to the search key of rule 1. The import removes repeats by match
  key, and combining compares match keys. The primary key of `l0_translations` also gets the display form.

## R3. Serbian

| Case | Forms | Decision |
|---|---|---|
| Tag `Latin` | 25,724 | Accept |
| Tags `Ekavian` 194, `Serbia` 254, `Serbian` 141 | dropped today | Accept |
| Tags of other standards and dialects, without a Serbian one | 810 | Drop |
| Ekavian counterpart for the same meaning | 2,027 | Drop |
| Counterpart beside it elsewhere in the file | 167 | Drop |
| Kept | 57,606 | |
| Meaning groups left empty | 63 of 23,478 | Accepted |
| Groups with Cyrillic only | 513 | Derive Latin |

- About 2,700 occurrences of `je` have no counterpart; most are ordinary words (`polje`, `jezik`, `putovanje`). So letters alone prove nothing.
- After `l` or `n` the pattern is weaker: `vaseljena` and `vaselena` are both used in Serbian. Such a pair counts for its own meaning only.
- Forms without evidence stay. Some are ijekavian or Croatian; code cannot tell. The report counts them.
- **Rejected**: a list of forbidden words (needs a linguist), dropping every `ije` (loses ordinary words), a dialect model (YAGNI).

## R4. Word frequency

- **Decision**: Wordfreq 3.1.1, list `en large`, 321,180 forms, Zipf 1.01 and up. English only.
- Zipf is log10 of occurrences per billion. Sums use `10^zipf`.
- A form counts for a lemma only if the dictionary names exactly one base word and gives the form no meaning of its own. The shares of
  `saw` or `left` are unknown, so they are not split. Lemma values are lower bounds.
- A form that only inflects one base word is not a queue item of its own.

## R5. Meaning frequency and `wordnet-link/1`

WordNet 3.0 has counts for 35,478 of 206,941 meanings. The rest are unknown.

Rule, for one English word and part of speech (WordNet satellite adjectives count as adjectives):

1. If WordNet has one meaning and the dictionary has one meaning, which is translated, link them.
2. Otherwise compare definitions as sets of lower-case word stems without stop words. Link two meanings if they share at least two stems, the
   Jaccard index is at least 0.4, each is the single best match of the other, and the second-best dictionary meaning has at most half the
   index.
3. Everything else is unresolved.

Result for the first 3,000 words: 534 of 8,726 counted meanings linked (6%); the most frequent meaning linked for 188 of 2,198 words with
several translated meanings (9%). Spot reading shows sensible pairs, but the accuracy is **not measured**: no labels exist, and neither people nor LLM may
make them in this feature.

**Decision for order**: use counts only if the most frequent meaning of the word is linked. Otherwise a rare linked meaning would jump over
an unlinked main one.

## R6. File formats

- **Decision**: a small export script writes one sorted UTF-8 TSV per source; the importer reads only TSV.
- The Wordfreq package file is MessagePack. A Rust decoder would be a new production dependency for a yearly task.

## R7. Speed of search in Russian and Serbian

`senses_by_lookup_key` loads all stored senses of a language when the key differs from the normalized form. With rule 2 this would also
hit Russian. **Decision**: store the key in `lexemes` with an index. Rows without a key are still found the old way until the next activation.

## R8. Attribution

`listDataSources` reads active dictionary versions. Frequency sources are added to the same list in the existing shape. No contract change.
