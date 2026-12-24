# Data Model: Preservation of Independent Lexical Senses

No stored entity, table, column or identifier changes. The types below live only during a lookup.

## Form link

What a local source says about one sense of a form. It replaces the separate answers for base words and full words.

| Field | Meaning | Source |
|---|---|---|
| kind | `inflection` or `alternative` | `l0_entry_senses.base_form` or `alternative_of` |
| word | The base word or full word | the same column |
| gloss | English gloss of the linking sense | `gloss` |

Order inside each kind: the word that most senses name, then the one named earliest in the file, then source order. This is the order of
today's two reads. A row with both columns gives two links.

## Structural note

A meaning of a form is a structural note when **all** of these hold:

1. it has no translation in the result;
2. its English gloss equals the gloss of a form link of the same form;
3. that gloss is, from its first to its last character, `<relation> of <word><tail>`, where `<word>` is the word of that link.

| Part | Allowed text |
|---|---|
| relation, `inflection` | plural; singular; past; simple past; past participle; simple past and past participle; present participle; gerund; present participle and gerund; third-person or second-person singular simple present indicative; second-person singular simple past indicative; comparative form; superlative form |
| relation, `alternative` | alternative form; alternative spelling; abbreviation; initialism; acronym; clipping; ellipsis |
| tail | nothing; a quoted gloss in brackets ` (“…”)`; `: more <word>`; `: most <word>`; each with or without a final full stop |

The first letter of the relation may be upper or lower case. Everything else is an **own meaning**. The gloss is never used to guess a
relation: the source must state it, and the wording can only confirm that nothing else is said.

| Gloss | Result | Reason |
|---|---|---|
| "plural of colour" | note | all conditions |
| "Alternative form of conn (“direct a ship”)." | note | quoted gloss only names the sense of the other word |
| "Abbreviation of Toronto: the largest city in Ontario" | own | explains itself |
| "comparative form of new: more new, more recent." | own | adds "more recent" |
| "Diminutive of Alejandra" | own | relation not in the list |
| "plural of that" with translations (`those`) | own | has a translation |
| "Commonwealth and Ireland standard spelling of color." | own | the source file states no link today; 027 adds the link and this wording |

## Joined result

| Group | Content | Notes left out |
|---|---|---|
| answered | Result of the word that answered | no: it is that word's result as today |
| led | Own meanings of the base word that led to it | yes |
| earlier | Own meanings of the earlier result | yes |
| own | Own meanings of the typed form | yes |

A `Concept` stays in the first group that holds it. FR-004 orders the groups, FR-006 limits them.

## Logical identity for comparisons

Meaning: typed word (display form), lexical category, English gloss. Translation: meaning identity, language, display form. Inside one database
`ConceptId`, `SenseId` and the number of provenance records are compared too.
