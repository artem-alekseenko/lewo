# Data Model: Regional Spelling Variants

## Column

| Table | Column | Meaning |
|---|---|---|
| `knowledge.l0_entry_senses` | `alternative_rule text NULL` | Rule that produced `alternative_of`; 1 to 64 characters, only together with `alternative_of` |

| Value | Rule | Example |
|---|---|---|
| `alt-of/1` | 025 FR-001 | `tarp` → `tarpaulin` |
| `spelling-alt-of/1` | Structured link, template and tags pass | `favorite` → `favourite` |
| `spelling-gloss/1` | No `alt_of`; target read from the definition | `honour` → `honor` |

NULL with a link means a version imported under `wiktextract-mapping/4`. The definition is already stored in `gloss`.

## Spelling template

The whole definition (the last gloss of the sense) must match, case-sensitive:

```text
definition = labels [" standard"] " spelling of " target tail
           | "Standard spelling of " target tail
           | oxford [" standard"] " form of " target tail
labels     = region { (", " | " and " | ", and ") region }
oxford     = labels where at least one region names Oxford
tail       = [" (“" explanation "”)"] ["."]            without alt_of
           | end, or a character that cannot continue a word, then any text      with alt_of
```

`region` is one of: `Non-Oxford British English`, `Non-Oxford British`, `Oxford British English`, `Oxford British`, `British English`,
`British`, `UK`, `American`, `US`, `Canadian`, `Canada`, `Commonwealth`, `Ireland`, `Australian`, `Australia`, `New Zealand`,
`South Africa`, `India`, `Malaysia`, `Singapore`, `Hong Kong`, `Philippines`.

A target read from the definition holds no quotation mark, bracket, colon, semicolon or comma. "Form" alone is not proof of a spelling
("Standard form of sanitary napkin"); with Oxford it always names the `-ise`/`-ize` choice.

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

`spelling_alt_of`, `spelling_gloss` (derived); `spelling_refused_tag`, `spelling_missing_target`, `spelling_other_category` (dropped). A
sense counts once, in this order of checks: template, letter case, tags, target. A definition outside the template is not counted.
