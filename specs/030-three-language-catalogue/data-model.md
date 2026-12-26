# Data Model: Three-Language Catalogue

No canonical concept gets a field or a state. The feature changes which values exist.

## Catalogue file

`backend/bootstrap/language-catalogue/catalogue.json`, schema `schema.json` unchanged, `schemaVersion` 1, `catalogueVersion` 2.

| Tag | `languageOptionId` | Script | Requires script selection | Autonym | Name key |
|---|---|---|---|---|---|
| `en` | `1d58cb8a-8e79-4a42-9e51-8ce19019b980` | none | no | English | `language.en` |
| `ru` | `5e3a8df3-4fc2-46b8-ae5d-2d4c91a66e70` | none | no | Русский | `language.ru` |
| `sr` | `67a6f6bf-c311-41ac-89df-c11b0f04e6d8` | none | yes | Српски / Srpski | `language.sr` |
| `sr-Cyrl` | `7a2a1dc6-12ce-4e8f-b932-21c8a8a985d5` | `Cyrl` | no | Српски | `language.sr_cyrl` |
| `sr-Latn` | `8d13dd39-3f3c-43c9-a807-94d5c9858b95` | `Latn` | no | Srpski | `language.sr_latn` |

Every option: no region, direction `ltr`, native, learning and target supported. Each row copies its option of version 1 field for field.
`contentDigest` is computed by `lewo-language-catalogue-digest-v1` (README of the directory) and stated in the file, the README and the
bootstrap test.

The old file moves to `backend/crates/lewo_tests/fixtures/catalogue/bootstrap-v1.json` as the fixture of the publication test. Nothing
embeds it.

## Declared languages of the dictionary

`SourceDeclaration.languages` of the Wiktionary source = the tags of the embedded catalogue, in catalogue order, passed in when the source
is built. `knowledge` holds no constant with tags. `knowledge.source_declarations.languages` is dropped by migration 6014; the row and its
`declaration_version` 1 stay.

Report languages of coverage (020 FR-019, unchanged rule): declared tags without `en` and without a tag that has a script variant among
them. With the catalogue of this feature: `ru`, `sr-Cyrl`, `sr-Latn`.

## Import rule `wiktextract-mapping/6`

The rule of 027 (`wiktextract-mapping/5`) with a smaller language table:

| Source code | Tags | Rule |
|---|---|---|
| `en` (entry language) | `en` | unchanged |
| `ru` | `ru` | unchanged |
| `sh` | `sr-Cyrl`, `sr-Latn` | unchanged: script labels, ekavian pairs, derived Latin, out-of-scope dialect and region labels (020, 021) |
| any other | none | counted as `unmapped_code` |

Gone: the region labels of `pt`, the script labels and the split of `cmn` and `zh`, and the entries of `fr`, `it`, `ar` and `he`.
`unmapped_variant` is counted for Serbian only. Unchanged: concept keys, base forms, alternative links of rules 4 and 5 and their
counters, positions of translations, search keys.

## Normalisation `lexeme-normalization/2`

| Primary subtag | Profile | Result |
|---|---|---|
| `en` | case folding | unchanged |
| `ru` | case folding, stress marks removed from the search key | unchanged |
| `sr` | case folding, Latin transliteration in the key | unchanged |
| any other | none | error "unsupported language" |

The rule keeps its identifier, because no stored key of a catalogue language changes and a new identifier would make revalidation treat
every stored record as changed.

## Web language names

`web/src/shared/i18n/catalogs.ts`: in each interface locale (`en`, `ar`, `he`) the object `language` holds exactly the keys `en`, `ru`,
`sr`, `sr_cyrl` and `sr_latn`. The key of an option is the part of its `localizedNameKey` after `language.`.

## Leftover query

`deploy/scripts/language-leftovers.sql`: one `SELECT`, no parameter, no write. Allowed option identifiers and tags are those of
`language_profile.language_option_revisions` in the version with status `active`.

| `kind` | Counts rows of | Outside the catalogue when |
|---|---|---|
| `language_sets` | `language_profile.language_sets` | the native or the learning option is not an active option |
| `language_set_targets` | `language_profile.language_set_targets` | the target option is not an active option |
| `learning_units` | `learning.learning_units` | `typed_lang` is not an active tag |
| `unit_selections` | `learning.unit_selections` | `lang` is not an active tag |
| `lexemes` | `knowledge.lexemes` | `lang` is not an active tag |
| `lookup_records` | `knowledge.lookup_records` | `lang` or one of `requested_langs` is not an active tag |
| `active_translations` | `knowledge.l0_translations` of the source version with status `active` | `lang` is not an active tag |

Seven rows, columns `kind` and `count`, ordered as in the table. The statement is meant to run after the activation of a dictionary
version of rule 6: before it the active version still holds translations in other languages. Without an active catalogue every row of every table counts. The
statement returns no identifier of an account, a word or a form.

## Invariants

- **DM-001**: the five identifiers name the same tags in version 1 and version 2.
- **DM-002**: the concept key of an English sense under rule 6 equals its key under rule 5 for the same line.
- **DM-003**: every tag of a stored import row and of the declared languages is an option of the embedded catalogue.
