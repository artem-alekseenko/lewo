# Data Model: Word Frequency and Dictionary Corrections

All tables are in schema `knowledge`. Migrations: `6008_search_keys.sql`, `6009_frequency.sql`.

## Rule versions

| Rule | Version | Change |
|---|---|---|
| Normalization | `lexeme-normalization/2` | Search key without stress and tone marks for `ru` and `sr` |
| Mapping | `wiktextract-mapping/2` | Serbian labels, pairs and derived Latin |
| Combining | `knowledge-combining/1` | Unchanged; compares match keys |
| Derivation | `sr-cyrl-latn/1` | Serbian Cyrillic to Latin display form |
| Meaning link | `wordnet-link/1` | New, research R5 |

A form has four strings: display form, normalized form (identity), match key (search key of rule 1), search key (rule 2). For all
languages except `ru` and `sr` the last two are equal.

## Changed tables

**`l0_translations`**: primary key `(source_version_id, concept_key, lang, lookup_key, display_form)`. New column `derivation text NULL`,
allowed value `sr-cyrl-latn/1`.

**`lexemes`**: new column `lookup_key text NULL` (1 to 512 characters), index `(lang, lookup_key)`. New rows always have it.
Activation fills it for all rows from the normalized form. A row without it is found through the normalized form.

## New tables

| Table | Columns | Key |
|---|---|---|
| `frequency_sources` | `source_id` (`wordfreq-en`, `wordnet-3`), `source_name`, `version_label`, `file_digest`, `licence_spdx`, `licence_url`, `change_notice`, `imported_at` | `source_id` |
| `form_frequencies` | `source_id`, `lookup_key`, `zipf numeric(4,2)` in 0.01 to 9 | `(source_id, lookup_key)` |
| `sense_counts` | `source_id`, `sense_key`, `lookup_key`, `pos`, `gloss`, `tag_count integer NULL` above 0 | `(source_id, sense_key)` |
| `word_ranks` | `source_version_id`, `lookup_key`, `display_form`, `form_zipf NULL`, `lemma_zipf NULL`, `position integer NULL` | `(source_version_id, lookup_key)` |
| `concept_frequencies` | `source_version_id`, `concept_key`, `tag_count`, `link_rule`, `orders_meanings boolean` | `(source_version_id, concept_key)` |

- `NULL` means unknown. Zero is not allowed.
- If several forms have one search key, the highest Zipf value is kept, not a sum: Wordfreq is already case-folded, so this is only a
  guard.
- `orders_meanings` is true for all links of a word and part of speech whose most frequent WordNet meaning is linked. A concept linked
  to several WordNet meanings is impossible under the rule.
- Retention: import replaces the rows of its source. Building an order deletes `word_ranks` and `concept_frequencies` of all other
  dictionary versions.

**Grants**: `lewo_knowledge_import` SELECT, INSERT, UPDATE, DELETE on the five tables. `lewo_knowledge` SELECT on `frequency_sources` and
`concept_frequencies` only.

## Serbian rules

**Labels** (after neutral grammar tags):

| Tags | Result |
|---|---|
| none, `Cyrillic`, `Latin`, `Roman`, `Ekavian`, `Serbia`, `Serbian` | Keep |
| `Ijekavian`, `Ikavian`, `Kajkavian`, `Chakavian`, `Croatia`, `Croatian`, `Bosnia`, `Bosnian`, `Montenegro`, `Montenegrin` without a Serbian one | Drop, count `sr_out_of_scope_label` |
| the same together with `Ekavian`, `Serbia` or `Serbian` | Keep |
| any other tag | Drop, count `unmapped_variant` (as today) |

**Counterparts** of a form, on the search key in Latin letters:

- *Strong*: replace one or all occurrences of `ije` or `je` by `e`; `je` directly after `l` or `n` is not replaced.
- *Weak*: the same, but `je` after `l` or `n` is replaced too (`ljekar`, `lekar`).

A form is dropped if a strong or weak counterpart is listed for the same meaning (count `sr_ekavian_pair`). A form with a strong
counterpart anywhere in the file is dropped everywhere (count `sr_ekavian_pair_elsewhere`). Labels do not feed the second rule.

**Case table** (unit test):

| Listed for one meaning | Stored |
|---|---|
| `mleko`, `mlijeko` | `mleko` |
| `млеко`, `млијеко` | `млеко` and derived `mleko` |
| `lekar`, `ljekar` | `lekar` |
| `polje` / `jezik` / `putovanje` / `prijem` alone | kept |
| `vaselena`, `vaseljena`; another meaning with `vaseljena` alone | `vaselena`; `vaseljena` kept there |
| `mlijeko` tagged `Ijekavian` alone | nothing |
| `hleb` tagged `Serbia`, `kruh` tagged `Croatia` | `hleb` |
| `вода`, `voda` | both, no derived row |
| `жѝвот` | `жѝвот` and derived `žìvot` |

**Derived Latin**: `Љубав` gives `Ljubav`, `ЉУБАВ` gives `LJUBAV`, `Њ` alone gives `Nj`. A digraph is upper case only if the next or
the previous letter is upper case. Marks stay on the vowel. Any letter outside the Serbian alphabet: no derived form. Digits, spaces and
punctuation pass unchanged.

## Order of meanings in lookup

Missing languages, then native translation present (both as today), then, for English words with ordering meanings: known count from high to low,
then unknown. Then support count, source order and identifier as today.

## Coverage report

Target languages: `fr it pt-BR pt-PT ru ar he sr-Cyrl sr-Latn zh-Hans zh-Hant`. Words are the first N positions of `word_ranks`.

| Level | Number |
|---|---|
| Word | present; at least one translated meaning; at least one complete meaning; all translated meanings complete |
| Meaning | translated meanings; complete meanings; with known frequency |
| Language | words with a translation; meanings with a translation; derived `sr-Latn` forms |
| Notes | Serbian forms with `ije` or `je` and no evidence; "Correctness is not measured" |
