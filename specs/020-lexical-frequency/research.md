# Research: Word Frequency and Dictionary Corrections

Measured on 2026-12-21 and, after the owner's correction pass, again on 2026-12-22. Pinned dump of 2026-10-01 (SHA-256
`5ff2c072f8099f2d2ce484bd6957bf179f046d2ad37bc36555edf8bb84cb5291`), code of `main` at `d59653e`. Scripts:
`docs/lexical-expansion/bench` on branch `docs/lexical-expansion-research`. No open question blocks the plan.

## R1. Where stress marks are removed

- **Decision**: only in the search key. The normalized form, which identifies a `Lexeme`, keeps them.
- **Evidence**: `lexemes_identity_key` and `revalidate::compare` use the normalized form. If it changed, every marked Russian and
  Serbian lexeme would get a new identifier, and saved senses would be withdrawn.
- **Rejected**: strip marks from identity and rewrite records; it merges `за́мок` and `замо́к`.

## R2. Equal keys and the match key

- 351 Russian and 47 Serbian meaning groups list two forms that differ only in marks (`догово́р`, `до́говор`).
- `l0_translations` allows one row per (version, concept, language, key), and combining treats equal keys as equal translations.
- **Decision**: the existing column `lookup_key` keeps the rule 1 key, now called the *match key*. Deduplication and combining keep
  using it, so both forms stay. A new nullable column holds the rule 2 search key where it differs. No key of any table changes.

## R3. Serbian

Counts on the pinned file, rules of [data-model.md](data-model.md):

| Case | Forms | Decision |
|---|---|---|
| Tag `Latin` | 25,724 | Accept |
| Tags `Ekavian` 194, `Serbia` 254, `Serbian` 141 | dropped today | Accept |
| Dialect tags, or region tags without a Serbian one | 816 | Drop |
| Ekavian counterpart for the same meaning | 2,025 | Drop |
| Kept | 57,769 | |
| Meaning groups left empty | 9 of 23,478 | Accepted |
| Meanings with Cyrillic only after the rules | 531 | Derive Latin |

- The owner removed the earlier rule that dropped a form because its counterpart appeared in another entry (167 forms). Such forms
  stay. They and other forms with `je` (4,355 in total, most of them ordinary words such as `polje`) are reported as *not verified*.
  Feature B checks them automatically.
- `je` after `l` or `n` is a counterpart only within one meaning, which is now the only rule: `vaseljena` alone stays.
- **Rejected**: a list of forbidden words (needs a linguist), dropping every `ije` (loses ordinary words), a dialect model (YAGNI).

## R4. Word frequency and the queue

- **Source**: Wordfreq 3.1.1, file `wordfreq/data/large_en.msgpack.gz` of the published package (1,494,836 bytes, SHA-256
  `dffae8066b78dce0a6667cf5f58e567054f902674667090a7ac8a8a44628b05c`), 321,180 forms. Format `cB` version 1: a header
  map and 800 lists; list *i* holds the words of -*i* centibels, so Zipf = 9 - *i*/100. Zipf values from 1.01 up.
- **Unit**: the English search key. The queue holds every Wordfreq key and every English headword key of the active version.
  The dictionary contents never remove a unit, so missing and untranslated words are in the queue.
- **Folding**: a form goes into its lemma only if every dictionary sense of the form names one and the same base word, and that base is
  a unit. Lemma value = sum of `10^zipf`. Two bases, a meaning of its own, or a base that is itself folded: the form stays a unit.
  Lemma values are lower bounds, because the shares of `saw` or `left` are unknown.
- **Order**: lemma value descending, then the key in byte order; units without any value follow in byte order.

## R5. Meaning counts and `wordnet-link/1`

WordNet 3.0 (`WNdb-3.0.tar.gz`, 10,518,425 bytes, SHA-256 `658b1ba191f5f98c2e9bae3e25c186013158f30ef779f191d2a44e5d25046dc8`)
has counts for 35,478 of 206,941 senses. The counts are SemCor observations, not general frequency of meanings.

**Rule `wordnet-link/1`**, for one English word and part of speech: compare a WordNet definition (text before the first `; "`) with every
dictionary meaning of that word and part of speech, translated or not. Link them if they share at least two stems, the Jaccard index is at
least 0.4, each is the single best match of the other, and the second-best dictionary meaning has at most half the index. Everything else is
unresolved. One meaning on each side is *not* a reason to link; the owner removed that rule.

- Tokens: maximal runs of `a`–`z` in the lower-cased text. Stem: remove one final `ing`, `ed`, `es`, `s` or `e`, tried in that order.
- Stop words: `a an the of to in or and for by with on at as is be that which from it its something someone somebody one used being
  having not any etc`, compared after stemming.
- Parts of speech: WordNet `n` noun, `v` verb, `a` and `s` adjective, `r` adverb; dictionary `noun`, `verb`, `adjective`, `adverb`.
  Other categories have no WordNet counterpart.

**Linked prefix**: sort all counted senses of the word, over all parts of speech, by count. The prefix runs from the top while each
sense is linked and its count differs from the next one. Only prefix meanings are ordered; a rare linked meaning can never pass an
unlinked frequent one.

**Result for the first 3,000 Wordfreq words**: 352 of 8,637 counted senses linked (4%). Of 1,724 words with counts and several
translated meanings, 84 get a prefix (5%); 76 words stop at a tie of the top counts. The accuracy is **not measured**: no labels
exist, and neither people nor LLM may make them.

**`concept_key`** is the English normalized form, category and gloss (`mapping.rs`, `concept_key`). A rank keyed by it therefore
belongs to one English word and meaning, and counts of different English words cannot mix.

## R6. File formats

- **Decision**: the importer reads the two original files. A small decoder for the `cB` subset of MessagePack (arrays, maps, strings,
  small integers) and a ustar reader for regular files suffice; gzip is already a dependency.
- **Rejected**: a Python export script. Its tests could not run in the Temporal validation: task checks accept only two existing
  `python3 -m unittest` modules, and building the image does not run Python tests. A MessagePack crate: a new dependency for
  about 100 lines of decoding.

## R7. Search speed in Russian and Serbian

`senses_by_lookup_key` loads all stored senses of a language when the key differs from the normalized form (today `ar`, `he`, `sr`).
**Decision**: store the search key of every `lexemes` row and index it. Rows written by the previous image have none and are
found by the present scan until activation fills them.

## R8. Validity of computed frequency

- **Decision**: one build row per dictionary version stores both source digests and the rule versions. Readers join it and compare
  version with the active one, digests with `frequency_sources` and rules with constants of the running code.
- A frequency import with a new digest deletes all builds in its own transaction, so a new source and an old build are never visible
  together. The same digest is a no-op and keeps the build.
- Frequency import and queue building take one advisory lock, `knowledge.frequency`. Building reads the active version only after taking
  it, and deletes builds of other versions only. So a late build cannot delete a newer current one. Activation keeps its own lock and does
  not wait; a build finished for the old version is simply stale (FM-008). A build needs both sources (FM-009).
- **Rejected**: a version history of builds (YAGNI).

## R9. Previous image and rollback

- All statements of the 018 image name the columns they write and read; the only `p.*` (revalidation_store.rs) is inside a subquery whose
  named columns are used. Inserts into `l0_translations` use `ON CONFLICT DO NOTHING`
  on the unchanged primary key; lexemes and provenance use their unchanged named constraints.
- The previous image therefore writes the match key as before and leaves the new columns empty. The new image treats empty search keys
  as "equal to the match key", so rows written by either image stay readable by both.
- Migrations are forward-only. **Rollback**: deploy the previous image; nothing is deleted. Derived Latin rows stay in L0 and are served
  as ordinary rows. A sense first stored by the previous image from a derived row has no derivation mark; the next activation by the new
  image adds it (FR-008). This window is accepted and named in the runbook. To return fully to 018 behaviour, import and activate the pinned file with the previous image; activation withdraws
  derived and newly accepted forms by the existing rule.
- **Proof**: an integration test runs the previous image's statements on the new schema, and the quickstart rehearses the rollback on the
  test stand. Applying a migration alone is not proof.

## R10. Accepted ADRs

- **ADR 0001 item 1**: identity is (language, NFC form, subject type, category), further normalization is versioned. Unchanged; rule 2 is a
  new version of the search key only.
- **ADR 0003 section 4**: combining compares normalized forms, with Serbian Cyrillic–Latin mapping for matching; support count is the
  number of independent sources. The match key keeps this. A derived Latin row comes from the same source, so it adds no support.
  Deriving a display form is new; feature ADR 0001 records it with its provenance. Not a contradiction.
- **ADR 0003 section 1**: the `KnowledgeSource` port answers a word with meanings and translations. Frequency sources answer no word and
  confirm nothing, so they are not adapters of that port; they are admitted by their own ADR as the section requires.
- **ADR 0003 sections 7 and 8**: the frequency layer has a retention rule (data-model.md), and activation revalidates derivation marks like
  any other provenance value.
- **ADR 0004**: attribution says the text is "extracted and normalized"; a transliteration is an adaptation under the same CC BY-SA 4.0
  licence. Frequency sources are not dictionary sources; feature ADR 0001 admits them.

## R11. Attribution

`listDataSources` reads active dictionary versions. Frequency sources are added to the same list in the existing shape. No contract change.
