# Research: Regional Spelling Variants

Measured on 2026-12-24 on the pinned file (Wiktionary dump 2026-10-01, SHA-256 `5ff2c072f8099f2d2ce484bd6957bf179f046d2ad37bc36555edf8bb84cb5291`),
1,499,161 English entry lines. Scripts reproduced the lookup steps approximately; the acceptance numbers come from FR-008.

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

| Outcome | Senses |
|---|---|
| Stored from `alt_of` | 851 |
| Stored from the definition | 534 |
| Refused by a tag | 15 |
| Text after the target ("UK standard spelling of luster (shine, etc.).") | 11 |
| Other lexical category (`French Defense`) | 4 |
| Missing target (`standarise` → "(NNSE) standarize") | 2 |
| Letter case only (`Nato`) | 1 |

1,310 words get a link; none gets two different targets from the new rules. 15 of them also have a 025 link; five of these have a different
target there (`grey` → `grey county`), and the order of 025 puts the word named by most senses first. Two pairs name each other (`meter`/`metre`,
`tricolor`/`tricolour`). About 70 "form of" definitions are left out; they close no gap in the first 10,000 words.

## R4. The nine pairs of the brief

| Typed | In the file | Expected |
|---|---|---|
| `honour`, `organisation`, `colour`, `grey`, `behaviour`, `realise` | Definition only | Link by `spelling-gloss/1` |
| `favorite`, `kilometer` | `alt_of`, tags `US` (`standard`) | Link by `spelling-alt-of/1` |
| `favourite`, `kilometre`, `honor`, `color`, `gray` … | Own translations | Unchanged |
| `defence` | Eight own meanings, no translation, no link to `defense` | Stays without translation |

`defence` is word 2,733 of the queue and stays a gap in all 11 languages. A link would be a guess from similar letters.

## R5. Forecast

First 10,000 queue words, 11 report languages, (word, language) pairs with a translation:

| | New pairs | Words |
|---|---|---|
| Structured links only | 144 | |
| Definition only | 195 | |
| Both | 339 of 20,560 gaps | 36 |

First 1,000: 0. First 3,000: 3 in each language. No pair is lost. In 8 languages, with variants counted once, this is 247. The research of
2026-12-23 said 251: it counted `dee` → `democrat`, which is no spelling, and followed more than three links per word. The denominators
differ too (14,105 and 13,805 gaps), because that script did not apply the limit of three.

Words: favorite, organisation, realise, colour, grey, honour, behaviour, favour, tire, neighbors, humor, colours, offence, jewelry, neighbor,
organised, recognised, utilize, licence, recognise, harbour, traveler, neighbourhood, aluminum, catalog, coloured, kilometer, rumour, criticise,
flavour, analyse, neighboring, favorable, utilized, apologise, armour.

Remaining 20,221 gaps: translated, but not into this language 11,387; a link exists and its target is untranslated 3,895; own entry without a
translation table 3,465; not in the dictionary 1,331; inflection of an untranslated word 143.

## R6. Where the target is checked

The file is read once and a target can follow its word. The import role holds `SELECT, INSERT, DELETE` on the L0 tables and no `UPDATE`.

**Decision**: rows with a new link (about 1,400) wait until the last line; the session then reads which targets exist, and the rows are inserted
with or without the link. **Rejected**: an `UPDATE` afterwards (needs a new privilege); all headwords in memory (about 100 MB on a server with a
memory guard); checking only at lookup (stores links to absent words and cannot compare the lexical category).

## R7. Depth

025 follows: typed form → base word → full word. The gain above needs nothing deeper. 18 new links point to a word that has a link itself;
none of them hides a gap in the first 10,000. The contract stays.

## R8. Fixture

`backend/crates/lewo_tests/fixtures/wiktextract/spelling_pairs.jsonl`: 54 real entry lines for the nine pairs and for `enquiry`, `pyjamas`,
`colours`, `meter`, `metre` and `standarise`, trimmed to the fields the mapping reads, at most four senses without links, and at most one `fr` and
one `ru` translation for each of three meanings. Text from English Wiktionary, CC BY-SA 4.0, shortened.
