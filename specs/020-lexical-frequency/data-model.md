# Data Model: Word Frequency and Dictionary Corrections

All tables are in schema `knowledge`. Migrations: `6008_search_keys.sql`, `6009_frequency.sql`. Both only add nullable columns,
indexes and tables.

## Rule versions

| Rule | Version | Change |
|---|---|---|
| Normalization | `lexeme-normalization/2` | Search key without stress and tone marks for `ru` and `sr` |
| Mapping | `wiktextract-mapping/2` | Serbian labels, same-meaning pairs, derived Latin |
| Combining | `knowledge-combining/1` | Unchanged; compares match keys |
| Derivation | `sr-cyrl-latn/1` | Serbian Cyrillic to Latin display form |
| Queue | `frequency-queue/1` | Units, folding and order of research R4 |
| Meaning link | `wordnet-link/1` | Research R5 |

A form has four strings: display form, normalized form (identity), match key (rule 1 search key, stored as `lookup_key`) and
search key (rule 2). For all languages except `ru` and `sr` the last two are equal.

## Changed tables (6008)

| Table | New column | Meaning |
|---|---|---|
| `l0_translations` | `search_key text NULL` | Rule 2 key; set only where it differs from `lookup_key`. Partial index `(source_version_id, lang, search_key)` |
| `l0_translations` | `derivation text NULL`, `derived_from text NULL` | `sr-cyrl-latn/1` and the Cyrillic display form; both or neither |
| `lexemes` | `search_key text NULL` | Rule 2 search key, always written by the new image; `NULL` means not computed yet. Index `(lang, search_key)`, partial index `(lang) WHERE search_key IS NULL` |
| `provenance_entries` | `derivation text NULL`, `derived_from text NULL` | Same as in L0, for the derived sense |

No primary key, unique constraint or existing column changes. L0 rows are found by `lookup_key = key OR search_key = key`; rows of the
previous image have no search key and behave as before. Lexemes are found by `search_key = key`, plus the rows of the language without a
key, filtered in Rust as today. Activation sets `lexemes.search_key` for every row, so after it no row needs the fallback.

Key names: `lookup_key` always means the match key (rule 1) in L0, and `search_key` always means the rule 2 key. `lookup_records.lookup_key`
(L1) holds the key of the request, which is now the rule 2 key; older L1 records expire after 60 days as today.

## New tables (6009)

| Table | Columns | Key |
|---|---|---|
| `frequency_sources` | `source_id` (`wordfreq-en`, `wordnet-3`), `source_name`, `version_label`, `file_digest`, `licence_spdx`, `licence_url`, `change_notice`, `imported_at` | `source_id` |
| `form_frequencies` | `source_id`, `lookup_key`, `zipf numeric(4,2)` in 0.01 to 9 | `(source_id, lookup_key)` |
| `sense_counts` | `source_id`, `sense_key`, `lookup_key`, `pos`, `gloss`, `tag_count integer NULL` above 0 | `(source_id, sense_key)` |
| `frequency_builds` | `source_version_id`, `wordfreq_digest`, `wordnet_digest`, `normalization_rule`, `queue_rule`, `link_rule`, `built_at` | `source_version_id` |
| `queue_units` | `source_version_id`, `lookup_key`, `display_form`, `form_zipf NULL`, `lemma_zipf NULL`, `position integer NULL`, `folded_into text NULL` | `(source_version_id, lookup_key)`; unique `(source_version_id, position)` |
| `meaning_ranks` | `source_version_id`, `concept_key`, `english_key`, `wordnet_sense_key`, `tag_count`, `prefix_rank integer NULL` | `(source_version_id, concept_key)`; unique `(source_version_id, wordnet_sense_key)` |

- `NULL` means unknown. Zero is not allowed.
- A unit has exactly one of a position and a `folded_into` (CHECK).
- `frequency_builds.source_version_id` references `source_versions` with `ON DELETE CASCADE`; `queue_units` and `meaning_ranks` reference
  `frequency_builds` the same way.
- If several Wordfreq words give one search key, the highest Zipf value is kept, not a sum: Wordfreq is already case-folded, so this is
  a guard only.

**Currency**: a build is *current* when its version is the active one, both digests equal `frequency_sources.file_digest`, and its rule
versions equal the constants of the running code. Queue, report and lookup read only current builds (FR-017). `rank` stops when a source is not loaded (FM-009).

**Retention** (a layer of ADR 0003 section 7): source rows, the current file only; an import with a new digest replaces them and deletes
all builds in the same transaction. Builds, the active dictionary version only: building deletes builds of other versions, and deleting a
dictionary version (5 days after it is superseded) deletes its build.

**Grants**: `lewo_knowledge_import` SELECT, INSERT, UPDATE, DELETE on the six tables. `lewo_knowledge` SELECT on `frequency_sources`,
`frequency_builds` and `meaning_ranks` only.

**Locks**: frequency import and queue building take `pg_advisory_xact_lock` on `knowledge.frequency`. Queue building reads the active
version after taking it. Activation is unchanged and does not take it.

## Serbian rules

**Labels** (after neutral grammar tags):

| Tags | Result |
|---|---|
| none, `Cyrillic`, `Latin`, `Roman`, `Ekavian`, `Serbia`, `Serbian` | Keep |
| any of `Ijekavian`, `Ikavian`, `Kajkavian`, `Chakavian` | Drop, count `sr_out_of_scope_label` |
| `Croatia`, `Croatian`, `Bosnia`, `Bosnian`, `Montenegro`, `Montenegrin` without `Ekavian`, `Serbia` or `Serbian` | Drop, same count |
| the same with `Ekavian`, `Serbia` or `Serbian` | Keep |
| any other tag | Drop, count `unmapped_variant` (as today) |

**Counterparts** of a form, on its rule 2 search key in Latin letters (marks removed): replace one or all occurrences of `ije` or `je` by
`e`. A form is dropped if a counterpart is listed for the same meaning (count `sr_ekavian_pair`). Nothing outside that meaning counts.

**Case table** (unit test):

| Listed | Stored |
|---|---|
| `mleko`, `mlijeko` for one meaning | `mleko` |
| `mléko`, `mlijéko` for one meaning | `mléko` |
| `млеко`, `млијеко` | `млеко` and derived `mleko` |
| `lekar`, `ljekar` | `lekar` |
| `polje` / `jezik` / `putovanje` / `prijem` alone | kept |
| `vaselena`, `vaseljena`; another meaning with `vaseljena` alone | `vaselena`; `vaseljena` kept there |
| `tijelo` alone; another meaning with `telo`, `tijelo` | `tijelo` kept there; `telo` |
| `mlijeko` tagged `Ijekavian` and `Serbia` | nothing |
| `hleb` tagged `Serbia`, `kruh` tagged `Croatia` | `hleb` |
| `вода`, `voda` | both, no derived row |
| `жѝвот` | `жѝвот` and derived `žìvot` |

**Derived Latin**: `Љубав` gives `Ljubav`, `ЉУБАВ` gives `LJUBAV`, `Њ` alone gives `Nj`. A digraph is upper case only if the next or
the previous letter is upper case. Marks stay on the vowel. Any letter outside the Serbian alphabet: no derived form. Digits, spaces and
punctuation pass unchanged. The derived row and later the sense provenance carry `sr-cyrl-latn/1` and the Cyrillic display form.
Activation compares them like other provenance values (ADR 0003 section 8): a sense that becomes listed loses the mark, and one that becomes
derived gets it.

## Order of meanings in lookup

Missing languages, then native translation present (both as today), then, for an English word with a current build: `prefix_rank`
ascending, meanings without one after. A rank applies only when its `english_key` equals the key of the English word whose meanings are
shown, the typed word or the base word that lookup resolved; meanings reached through other headwords are not ranked. Then support count, source order and identifier as today.

`prefix_rank`: the counted WordNet senses of the English word, over all parts of speech, sorted by count descending. Ranks 1, 2, …
are given from the top while the sense is linked and its count is not equal to the next count. Unlinked senses, a tie or a sense
without a count end the prefix.

| Case | Effect |
|---|---|
| Several parts of speech | One prefix over all of them, because the counts come from one source for one word |
| Equal top counts | No prefix; order as before |
| Top sense unlinked | No prefix; order as before |
| Sense without count | Never ranked |

## Coverage report

**Units** `U`: the first N units of the current queue. **Languages** `T`: the language list of the dictionary source declaration
(`wiktionary_source.rs`), whose tags are catalogue options checked through `LanguageCatalogue`, without `en` and without a tag that has a
script variant in the list (`sr`, `zh`). The `language_profile` catalogue cannot be listed from `knowledge`, and only declared languages can have rows. **Known meanings** `M`: distinct concepts of English senses
of units in `D`, in the active version. A meaning that the dictionary does not list is not counted.

| Metric | Numerator | Denominator |
|---|---|---|
| Words in the dictionary | units with an English sense (`D`) | `U` |
| Words with a translated meaning | units in `D` with a meaning that has a row in any `T` language | `D` |
| Meanings without translation | meanings in `M` with no row in `T` | `M` |
| Meanings with a translation | meanings in `M` with a row in a `T` language | `M` |
| Filled cells | (meaning, language) pairs of `M` × `T` with a row | `M` × `T` |
| Fully translated meanings | meanings in `M` with a row in every `T` language | `M` |
| Per language *l* | meanings with a row in *l*; units with a meaning in *l* | `M`; `D` |
| Meanings with a rank | meanings in `M` with a `prefix_rank` | `M` |

Also listed: cells filled only by derived `sr-Latn` rows, and Serbian forms of `M` with `je` that no label or pair confirms ("not
verified"). The report ends with: "Completeness of the meanings the dictionary lists. Missing meanings and correctness are not measured."
