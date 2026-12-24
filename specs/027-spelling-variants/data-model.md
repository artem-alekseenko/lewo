# Data Model: Regional Spelling Variants

## Column

| Table | Column | Meaning |
|---|---|---|
| `knowledge.l0_entry_senses` | `alternative_rule text NULL` | Rule that produced `alternative_of`; 1 to 64 characters, only together with `alternative_of` |

| Value | Rule | Example |
|---|---|---|
| `alt-of/1` | 025 FR-001 | `tarp` → `tarpaulin` |
| `spelling-alt-of/1` | Structured link; template, tags and checks pass | `favorite` → `favourite` |
| `spelling-gloss/1` | No `alt_of`; target read from the definition | `honour` → `honor` |

NULL with a link means a version imported under `wiktextract-mapping/4`. The definition is already stored in `gloss`.

## Spelling template

The whole definition (the last gloss of the sense, trimmed) must match one grammar, case-sensitive. The grammar is the same with and without
`alt_of`; nothing else may follow the target.

```text
definition  = head target [explanation] ["."]
head        = labels [" standard"] " spelling of "
            | "Standard spelling of "
            | oxford [" standard"] " form of "
labels      = region { (", " | " and " | ", and ") region }
oxford      = labels where at least one region names Oxford
target      = one or more characters, none of “ ” " ( ) [ ] : ; ,   no space at either end, last character not "."
explanation = " (“" one or more characters except “ ” "”)"
```

The full stop is optional: 11 of 1,376 matching definitions end without it.

`region` is one of: `Non-Oxford British English`, `Non-Oxford British`, `Oxford British English`, `Oxford British`, `British English`,
`British`, `UK`, `American`, `US`, `Canadian`, `Canada`, `Commonwealth`, `Ireland`, `Australian`, `Australia`, `New Zealand`,
`South Africa`, `India`, `Malaysia`, `Singapore`, `Hong Kong`, `Philippines`.

The template is used twice: the import reads the target with it, and the note rule of 028 asks whether a definition says nothing but the link
(FR-011). For the note rule the target must be the word of the link and the condition for "Oxford … form of" has already been checked at import.

### Condition for "Oxford … form of"

"Form" is no proof of a spelling ("Standard form of sanitary napkin"), and the word Oxford is not either. A `form of` definition passes only
when both hold:

1. a label names Oxford;
2. the match keys of the headword and the target differ, and become equal when each `z` directly after `i` or `y` is replaced by `s` in both.

This covers `-ise`/`-ize`, `-yse`/`-yze` and their derived forms (`baptiser`, `fractionalisation`, `unhybridised`, `parameterisable`). The
condition only narrows a relation that the source states; it never creates one. It refuses `vapourize` → `vaporize`, which also differs in
`our`/`or`. Definitions with `spelling of` need no such condition, because they state the relation themselves.

## Structured links

"Name" is the match key of `lexeme-normalization/2`.

| `alt_of` of the sense | Result |
|---|---|
| 025 FR-001 gives a link | That link, unchanged, also when `alt_of` lists several words |
| Absent, and the sense has no tag `alt-of` | Target read from the definition, `spelling-gloss/1` |
| Absent, but the sense has the tag `alt-of` | Refused as malformed: the source names a relation and lost its target |
| Empty list | Refused as malformed |
| An item without `word`, with a blank word or a word that normalization rejects | Refused as malformed, also next to valid items |
| Several items with one name | One target |
| Several names | Refused as ambiguous |
| One name that differs from the target of the definition | Refused as mismatch |
| Not a list, `null`, or a `word` that is not text | The line is malformed and the import stops, as before this feature |

A refused structured link never falls back to `spelling-gloss/1`. To tell an absent field from an empty list, the decoded field becomes
optional; `null` stays an error.

## Tags

A sense passes when each tag is in one of these groups:

| Group | Tags |
|---|---|
| Link and region | `alt-of`, `standard`, `Standard`, `US`, `UK`, `British`, `English`, `Non-Oxford`, `Oxford`, `Canada`, `Commonwealth`, `Ireland`, `Australia`, `New-Zealand`, `South-Africa`, `India` |
| Grammar | `countable`, `uncountable`, `usually`, `comparable`, `not-comparable`, `singular`, `plural`, `plural-only`, `plural-normally`, `no-plural`, `transitive`, `intransitive`, `ambitransitive` |
| Only when a label names `Non-Oxford` | `nonstandard`: the extractor reads "Non-Oxford … standard" as this tag |

Any other tag refuses the link, also next to accepted ones. This covers `obsolete`, `archaic`, `dated`, `rare`, `uncommon`, `misspelling`,
`pronunciation-spelling`, `contraction`, `slang`, `morpheme` and tags unknown today.

## Import counters

A **candidate** is a stored sense without a 025 link whose definition starts with a complete `head`. Each candidate increments exactly one
counter: the first check that fails, in the order of the table, or the stored link. Every other sense, for example "A small dog.", "Dated
spelling of X" or "US form of X" without Oxford, is not a candidate and is not counted. Expected values are for the pinned file.

| Order | Counter | Report group | Meaning | Expected |
|---|---|---|---|---|
| 1 | `spelling_malformed_link` | dropped | Malformed structured link | 0 |
| 2 | `spelling_ambiguous_link` | dropped | Several names in `alt_of` | 2 |
| 3 | `spelling_unsupported_ending` | dropped | The text after `head` is not `target [explanation] ["."]` | 17 |
| 4 | `spelling_target_mismatch` | dropped | `alt_of` names another word than the definition | 0 |
| 5 | `spelling_oxford_form` | dropped | `form of` without the `-ise`/`-ize` condition | 4 |
| 6 | `spelling_refused_tag` | dropped | Tag outside the list | 14 |
| 7 | `spelling_same_word` | dropped | The target differs from the headword in letter case only | 1 |
| 8 | `spelling_missing_target` | dropped | The target is no English headword of the file | 0 |
| 9 | `spelling_other_category` | dropped | The target has no sense in the same lexical category | 4 |
| 10 | `spelling_existing_link` | dropped | FR-009: a translated 025 target with another match key exists | 6 |
| – | `spelling_alt_of` | derived | Stored by `spelling-alt-of/1` | 837 |
| – | `spelling_gloss` | derived | Stored by `spelling-gloss/1` | 533 |

Checks 1–7 run in the mapping, 8–10 at the end of the import. "Dropped" here means that the link is dropped; the sense itself is always stored.

## Import limits

| Limit | Value | Reason |
|---|---|---|
| Held rows with a candidate | 10,000 | Seven times the 1,380 of the pinned file that reach the final checks and equal to one storage batch (`IMPORT_BATCH_ROWS`). About 5 MB at usual lengths; at most about 200 MB if every column had its maximum length, below the 600 MB that `rank` may take on the same host |
| Pairs in one target query | 1,000 | Bounded statement size; at most ten queries for each check |

One more held row than the limit stops the import with an error that names the limit. The import is one transaction, so no version appears.

## Logical identity for comparisons

Row, version, concept and sense identifiers and times differ between imports. Comparisons use:

- **meaning**: (display form of the word, lexical category, English gloss);
- **translation**: (meaning, language tag, display form);
- **fallback target**: (kind `inflection` or `alternative`, word), as `form_links` of 028 returns it.
