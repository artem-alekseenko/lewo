# Research: Regional Spelling Variants

Measured on 2026-12-24 on the pinned file (Wiktionary dump 2026-10-01, SHA-256 `5ff2c072f8099f2d2ce484bd6957bf179f046d2ad37bc36555edf8bb84cb5291`),
1,499,161 English entry lines. R5 and R9–R11 come from the real lookup on local copies; the acceptance numbers come from FR-008.

## R1. Why links are skipped

172,245 senses carry `alt_of`.

| Group | Senses |
|---|---|
| Accepted by 025 | 138,172 |
| Tagged `alternative` or `abbreviation` and refused by another tag | 2,380 |
| Neither tag | 31,693 |

1. **Region tags.** "US standard spelling of favourite." has `alt_of` and the tags `US`, `standard`, but not `alternative`.
2. **A false `nonstandard`.** "Non-Oxford British English standard spelling of recognize." is tagged `UK`, `nonstandard`: the extractor reads
   "Non-… standard" as nonstandard. About 590 senses.
3. **No structured link.** `honour`, `colour`, `organisation`, `realise`, `behaviour` and `grey` hold only the definition text.

## R2. Tags of the skipped links

367 distinct tags in 3,872 combinations over all `alt_of` senses; 875 combinations among the 31,693. Largest groups among the latter:

| Tags besides `alt-of` and grammar | Senses | Decision |
|---|---|---|
| `obsolete`, `archaic`, `dated` | about 15,600 | Refused: historical |
| `misspelling`, `misconstruction` | about 7,000 | Refused: errors |
| none ("Alternative letter-case form of It") | 2,940 | No link: the match key is equal, or the form is another word (`Me`, `my`) |
| `pronunciation-spelling`, `contraction`, `colloquial` | about 2,800 | Refused: speech |
| `nonstandard` without Oxford ("Nonstandard spelling of you") | about 250 | Refused |
| `rare`, `uncommon`, `informal` | about 1,000 | Refused: style |
| `UK` + `nonstandard`, all "Non-Oxford" | about 590 | Accepted by template |
| `US`, `UK`, `standard`, `Canada`, … | about 300 | Accepted by template when "spelling" |

**Decision**: tags alone cannot tell a spelling from other relations: an empty tag set holds letter case, `US` holds "Alternative
letter-case form of Democratic". The definition template decides and tags can only refuse. **Rejected**: a list of accepted tag
combinations; it is long, and "UK standard form of pajamas" and "Standard form of sanitary napkin" show the same tags for different relations.

## R3. Result of the rule

All endings after the target. The accepted rows count the 1,376 senses that pass every other check, the refused rows all candidates:

| Ending | Senses | Decision |
|---|---|---|
| `.` | 1,349 | Accepted |
| Nothing | 10 | Accepted: the same definition without its full stop |
| ` (“explanation”)`, with or without `.` | 17 | Accepted: the quoted gloss of the target, a fixed form of the Wiktionary template |
| `: text` ("tyre: The rubber covering on a wheel.", "gray-blue: synonym of blue-gray.") | 8 | Refused: free text that can add another relation ("Alternative letter-case form of …") |
| ` (text)` without quotation marks ("luster (shine, etc.)", "fibrize (alternative form of fiberize)") | 4 | Refused: free text, one of four names another relation |
| `, text` ("100 metres, a sporting race event.", "theorize, particularly") | 3 | Refused: free text; two are cut sentences whose `alt_of` also lists `particularly` |
| Label before the target ("(NNSE) standarization", "(UK and Commonwealth) seborrheic", "(US): three-way switch") | 4 | Refused: the target is not the word itself |

| Outcome | Senses |
|---|---|
| Pass template, tags, target and category | 1,376 (842 from `alt_of`, 534 from the definition), 1,303 words |
| Refused | 42, by the counters of [data-model.md](data-model.md#import-counters) without `spelling_existing_link` |
| Then refused by FR-009 (R9) | 6 senses of 4 words |
| Stored | 1,370 senses of 1,299 words |

No word gets two different targets from the new rules. "Form of" without Oxford (67 senses) is no candidate; it closes no gap in the first
10,000 words. Two pairs name each other (`meter`/`metre`, `tricolor`/`tricolour`).

The first version of the rule accepted any text after a structured target. The closed ending costs `tire`, `theorise`, `hypocenter` and
`100 meters`; the Oxford condition costs `vapourize`, `vapourizable` and `unanaesthetised`. Of these only `tire` is among the first 10,000
words; it loses 3 (word, language) pairs.

**Oxford form.** 49 senses. 45 differ only in `is`/`iz` or `ys`/`yz` and pass. Four differ in more letters and are refused; one of them is
also tagged `rare`.

**Shape of `alt_of`** in all 172,245 senses that have it: always a list, never empty; one item in 169,055, several in 3,190. One sense has a
blank item (`-eigh`, a 025 link). 27 senses have the tag `alt-of` without the field; none of them matches the template. Two candidates list
several names (`theorise`, `hypocenter`). So the refusals of malformed links protect against a later file and change nothing today.

## R4. The nine pairs of the brief

| Typed | In the file | Expected |
|---|---|---|
| `honour`, `organisation`, `colour`, `grey`, `behaviour`, `realise` | Definition only | Link by `spelling-gloss/1` |
| `favorite`, `kilometer` | `alt_of`, tags `US` (`standard`) | Link by `spelling-alt-of/1` |
| `favourite`, `kilometre`, `honor`, `color`, `gray` … | Own translations | Unchanged |
| `defence` | Eight own meanings, no translation, no link to `defense` | Stays without translation |

`defence` is word 2,733 of the queue and stays a gap in all 11 languages. A link would be a guess from similar letters.

## R5. Forecast

Measured with the real `lookup` on two copies of a local database that already held the pinned file: A with the 025 links, B with the new links
added by SQL. Product code was not changed. First 10,000 queue words, 11 report languages:

| | New pairs | Words |
|---|---|---|
| `spelling-alt-of/1` | 141 | |
| `spelling-gloss/1` | 195 | |
| Both | 336 | 35 |

First 1,000: 0. First 3,000: 3 in each language, 33 pairs. No covered pair is lost. FR-009 changes none of these numbers. The scripts used before said 339 pairs and 36
words; the difference is `tire`. The study of 2026-12-23 said 251 for 8 languages: it also counted `dee` → `democrat`, which is no spelling, and
followed more than three links per word.

Words: favorite, organisation, realise, colour, grey, honour, behaviour, favour, neighbors, humor, colours, offence, jewelry, neighbor,
organised, recognised, utilize, licence, recognise, harbour, traveler, neighbourhood, aluminum, catalog, coloured, kilometer, rumour, criticise,
flavour, analyse, neighboring, favorable, utilized, apologise, armour.

This is still a forecast: the acceptance numbers come from the import that the feature delivers.

## R6. Where the target is checked

The file is read once and a target can follow its word. The import role holds `SELECT, INSERT, DELETE` on the L0 tables and no `UPDATE`.

**Decision**: rows with a new link (about 1,400, at most 10,000) wait until the last line; the session then reads which targets exist, and the
rows are inserted with or without the link. Their number and the query size are bounded in [data-model.md](data-model.md#import-limits). **Rejected**: an `UPDATE` afterwards (needs a new privilege); all headwords in memory (about 100 MB on a server with a
memory guard); checking only at lookup (stores links to absent words and cannot compare the lexical category).

## R7. Depth

025 follows: typed form → base word → full word. The gain above needs nothing deeper. 18 new links point to a word that has a link itself;
none of them hides a gap in the first 10,000. The contract stays.

## R8. Fixture

`backend/crates/lewo_tests/fixtures/wiktextract/spelling_pairs.jsonl`: 54 real entry lines for the nine pairs and for `enquiry`, `pyjamas`,
`colours`, `meter`, `metre` and `standarise`, trimmed to the fields the mapping reads, at most four senses without links, and at most one `fr` and
one `ru` translation for each of three meanings. Text from English Wiktionary, CC BY-SA 4.0, shortened.

## R9. A new link can push out a 025 link

025 tries first the word that most senses name and stops at the first one with a native-language translation. A new link adds senses, so it can
move ahead of a 025 link. R13 repeats this check with the lookup of 028. 15 words have both:

| Words | 025 target → new target | Result |
|---|---|---|
| `americanization`, `anglicized`, `babylonise`, `balkanise`, `bowdlerise`, `centre`, `coloured`, `colourize`, `jacobinise`, `programme` | Same word, two of them in another letter case | Same target; nothing pushed out |
| `grey` | `Grey College`, `Grey County` → `gray` | Nothing lost: the 025 targets have no translation |
| `rigor` | `rigor mortis` → `rigour` | Nothing lost only because the 025 link stands earlier in the file |
| `dike` | `deck` (also `dyke`) → `dyke` | **Loses** the translations of `deck` |
| `saber` | `lightsaber` → `sabre` | **Loses** the translations of `lightsaber` |
| `tranquility` | `Sea of Tranquility` → `tranquillity` | **Loses** the translations of `Sea of Tranquility` |

With inflections, 10 words and 68 pairs lose translations; none is among the first 10,000 words. No word has more than three distinct targets,
so the limit of three pushes nothing out on this file; the order does.

**Decision (FR-009, approved by the owner)**: do not store a new link for a word that has a 025 link to another word with a translation. It needs only reads at the end
of the import. Checked on the copy: the four words and their inflections lose nothing, and the price is 6 of 9,382 new pairs, none in the first
10,000. `grey` keeps its new link. **Rejected**: putting 025 links first in lookup (changes the lookup order); refusing every word that has a
025 link (loses `grey`).

## R10. Meanings replaced by the unchanged lookup order

This section describes the lookup before 028. The loss is gone, see [R13](#r13-measured-again-with-the-lookup-of-028).

With FR-009 applied, no native-language translation is lost anywhere. Meanings can still disappear from a result, only where the native language
had no translation before:

| Class | Words | Pairs | In the first 10,000 |
|---|---|---|---|
| Link sense ("US spelling of humour."), replaced as 025 FR-005 requires | about 700 | about 3,700 | 33 |
| Inflection note ("plural of colour") | 1,150 | about 6,100 | 7 |
| Own meaning of the word, for example `colours` "Flag denoting the nationality of a vessel" | 59 | 413 | 5: `colours`, `coloured`, `neighbors`, `neighboring`, `utilized` |

These counts are for a user whose only language is the native one. When all 11 languages are requested, 75 words lose an own meaning or a
translation into another language than the native one (25 of them translations; `neighboring`, `organised` and `coloured` in the first 10,000).

**Cause**: when a base word (`colours` → `colour`) gives a native-language translation, its result replaces that of the typed form, and the
form's own untranslated meanings are not added. That is 025 FR-004 and FR-005 as accepted, and it applies to every inflected word today; about
19,400 words have both an inflection note and an own meaning. New links only make such results appear for more words.

**Options** (the owner chose option 2 on 2026-12-24; feature 028):

1. Accept this class by name in SC-002. Register "keep the own meanings of an inflected form" as a separate lookup feature.
2. Change lookup first in a separate feature, then resume 027.
3. Refuse new links of words whose forms are affected. It needs no lookup change, but keeps only 173 of the 336 pairs and drops `colour`,
   `neighbor` and `organise`.

## R11. Side effects of lookup and isolation

Lookup writes: the first question about a form stores its concepts and senses (L2) and an L1 record for the active version. Combining looks at
concepts already stored, so the order of first questions can change how meanings are grouped. A measurement therefore depends on what was
looked up before it.

Checked on the copies: after every form of the measurement had been asked once with links and base words hidden, two full passes over 3,360
words and 11 languages in each database added no row to L1, L2 or provenance (4,731 records, 15,401 senses, 8,032 concepts, 34,954 entries before
and after). So a warm-up in a fixed order gives A and B the same stored state, and the measured pass is read-only.

`KnowledgeSource::form_links` (028) returns a kind, a word and a gloss, no rule, so a filtering wrapper cannot see `alternative_rule`. **Decision**: no
filtering wrapper. The share of a rule is measured in a clone of database B where the links of the other rule are set to NULL, with the
unchanged product source. The only wrapper is for the warm-up: it passes `lookup` through and names no base or full word.

## R12. Area of influence

A lookup result depends on links only through the links of the typed form and those of its base words (`application/lookup.rs`,
`lookup_observed`). So a new link can change only the words that have one and the forms whose base word has one: 1,303 and 2,057, together 3,360
words. The comparison of these words covers every possible regression; no scan of the whole dictionary is needed.

## R13. Measured again with the lookup of 028

Date: 2026-12-24. The lookup of `main` `351b61c`, with the template of this feature added to the note rule in a copy outside the repository.
Same local databases as before: A with the 025 links, B with the new links and FR-009, D with the new links and without FR-009. All 3,360 words
of the area, 11 native languages, 36,960 pairs.

| | A → B (FR-009) | A → D (no FR-009) |
|---|---|---|
| Covered pairs | 782 → 10,158 | 782 → 10,164 |
| New pairs in the first 1,000 / 3,000 / 10,000 words | 0 / 33 / 336 | 0 / 33 / 336 |
| Lost coverage | 0 | 0 |
| Meanings lost, only the native language requested | 0 | 580, of 10 words |
| Meanings lost, all 11 requested | 0 | 608, of the same words |
| First meaning changed where the native language was covered | 0 | 68 |
| Structural notes removed, native only / all | 10,834 / 21,294 | 11,062 / 21,538 |
| Longest result | 42 | 51 |

**FR-009 stays.** Without it `dike`, `saber`, `tranquility` and their forms lose the meanings of `deck`, `lightsaber` and `Sea of Tranquility`. 028
keeps the typed word's own meanings and an earlier useful result, not a full word that is no longer reached. The price is 6 pairs of
`tranquility` and `tranquilities`, none in the first 10,000 words.

**Area.** Computed again from the links: 1,303 words with a new link and 2,080 forms of them, together 3,360 words, the same list as in R12. 028
reads links of the same words as before, so the argument of R12 holds.

**Notes.** All 1,376 definitions with a new link match the wording of a note. Without FR-011 they would stay in the list as own meanings; nothing
would be lost, but `colour` would show "Commonwealth and Ireland standard spelling of color." No sense with a 025 link has such a wording in
this file, so FR-011 changes nothing under rule 4.

**Limits.** The links were written by SQL, not by the import of this feature. SC-001 to SC-005 still need the full run of the quickstart.
