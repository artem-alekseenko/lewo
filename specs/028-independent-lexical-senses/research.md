# Research: Preservation of Independent Lexical Senses

Date: 2026-12-24. Dictionary: pinned English Wiktionary file with the 025 links, in a local database. "Pair" is one word looked up with one native
language. A prototype of the new lookup and the lookup of `main` ran over the same stored rows. The prototype is not in the repository.

## R1. Cause

`lookup_observed` treats the results of a word and of its base word as alternatives:

| Step that answers | Result today | What is lost |
|---|---|---|
| Base word | the base word's list alone | all meanings of the typed form |
| Full word of the typed form | full word, then the form's own meanings | every linked meaning, also one with its own explanation |
| Full word of a base word | full word, then the base word's own meanings | all meanings of the typed form |
| Any later step after an earlier useful result | the later list alone | the earlier result with its translations into other languages |

It is no coding error. 018 FR-002 says that lookup returns the base word's meanings "instead", and 025 FR-005 names only "the form that led to it".
Both texts had pure inflections in mind. The search starts whenever the typed form has no **native-language** translation, so an own meaning that
is translated only into another studied language is replaced too.

## R2. What stays as it is

- **L1 and L2.** Every visited word is stored under its own key before the lists are joined. Joining reads stored rows only. Row counts were
  equal before and after all prototype runs (44,643 lookup records, 249,918 lexemes, 210,048 concepts, 483,084 senses, 943,050 provenance rows).
- **Identity.** Meanings of the typed form and of the base word are different `Concept`s today and stay so. In all results `ConceptId`, `SenseId`
  and provenance count of a meaning were the same with both lookups.
- **Saved entries** hold the `ConceptId` and `SenseId`s of one chosen meaning. They do not depend on the list it was chosen from.
- **Ranks** order the meanings inside one word (020 FR-016). They are not comparable between words and are not used for that.

## R3. Size

The 19,414 words have at least one inflection link and at least one meaning without any link; 2,025 are in the first 10,000, 157 in the first 1,000.

| Lookup of `main` | Words that lose own meanings | Words that lose translations with them |
|---|---|---|
| 19,414 words, native `ru`, 10 other languages requested | 10,528 | 962 |
| 2,025 frequent words, 11 native languages, all others requested | 1,731 | 754 |

A native-language translation is never lost, because such a word needs no fallback. The 75 words of 027 are the part of this problem that new links
would add; they are listed in [affected-words.txt](affected-words.txt).

## R4. Telling a note from a meaning

The source marks the relation (`form_of`, `alt_of`), and L0 keeps it in `base_form` and `alternative_of`. The mark alone is not enough, because
some marked senses carry a meaning of their own: "Abbreviation of Toronto: the largest city in Ontario and in Canada."

| Marked senses in the file | Pure note by the rule | Kept as own meaning |
|---|---|---|
| Inflection | 536,140 | 3,142 |
| Alternative form or short form | 125,634 | 10,416 |

The rule of [data-model.md](data-model.md#structural-note) needs the mark, the complete fixed wording and the absence of a translation. Eleven
marked senses have translations (`those`, `these`, `congress`) and stay. A gloss without a mark is never a note, whatever it says. Errors
therefore go one way: a note may stay in the list, a meaning is not removed.

Rejected: dropping every marked sense (today's 025 rule; loses the explained ones); judging unmarked glosses by their text; comparing glosses of the
two words (equal text does not prove equal meaning).

## R5. The limit of 20

First variant: keep own meanings and stay at 20. The other word's meanings give way.

| 2,025 frequent words, 11 native languages, only the native one requested | Limit 20 | No loss |
|---|---|---|
| Native-language translated meanings of the other word pushed out | 1,041 in 116 words | 0 |
| Its untranslated meanings pushed out | 32,206 | 0 |

`banks` would lose "incline of an aircraft" with its translation to surnames and places of its own. So one goal of the feature would be paid for
with another. With a limit of 60 nothing was left out:

| Result size | Mean | p95 | p99 | Longest | Above 20 | Above 40 |
|---|---|---|---|---|---|---|
| 19,414 words, `main` | 8.3 | 20 | 20 | 20 | 0 | 0 |
| 19,414 words, prototype | 9.3 | 23 | 27 | 40 | 17% | 0 |
| 2,025 frequent words, all pairs, prototype | 16.4 | 27 | 34 | 50 | 43% | 7 pairs |

Own meanings never exceed 20, so at least 40 places remain for the other words.

## R6. Options

| Option | Assessment |
|---|---|
| A. Join own meanings, limit 20 | No contract change, but pushes out translated meanings (R5) |
| **B. Join own meanings, limit 60** | **Chosen by the owner.** No loss measured. One number in the contract changes |
| C. Two lists in the answer: typed word and related words | Clearest separation, but new fields, new page and texts; not needed for keeping meanings |
| D. Return the typed form's result and let the user open the base word | Breaks the owner's decision in 018 that translations appear at once |
| E. Copy the meanings at import | Creates or merges `Concept`s and changes data; contradicts ADR 0001 and 0003 |

**Order.** Translated meanings first, those of the other word before own ones; then the untranslated ones in the same way. The first meaning, which the
page chooses, did not change in any pair where `main` already had a native-language translation. A strict order by word was tried first: it put
a translated own meaning (`neighboring` for a Hebrew speaker who learns French) behind up to 20 untranslated ones of the other word.

## R7. The relation as metadata

After this feature a pure note disappears from a joined list, and with it the words "plural of". The page still names the other word for each
meaning. A field such as `relation: {kind, word}` would let the page say "plural of colour" in the user's language instead of showing an English
sentence. It needs a contract field, texts in every locale and a decision for words with several relations, and it protects no meaning. The port
of this feature already returns kind and word, so a later feature can add it without new data. The owner decided: not now (D2).

## R8. Prototype results

| Check | Result |
|---|---|
| 19,414 words, native `ru`, all languages: own meanings kept | 34,889 of 34,889; `main` drops 19,504 |
| 2,025 words, 11 native languages, all languages: own meanings kept | 78,936 of 78,936 |
| 75 words of 027 with the new links, 11 native languages: own meanings kept | 759 of 759 (all languages), 813 of 813 (native only) |
| Translations of kept meanings changed | 0 |
| Meanings of other words lost against `main` | 0, except pure notes |
| Coverage lost, `Concept` twice, first meaning changed | 0 |
| 3,360 words with the 027 links, 11 native languages, 36,960 pairs: meanings lost | 0, except pure notes; includes all 75 words |

| Path, 400 words each, alternating runs | p50 `main` / prototype | p95 `main` / prototype |
|---|---|---|
| Direct | 38 / 39 ms | 135 / 134 ms |
| Base word | 107 / 107 ms | 232 / 216 ms |
| Full word | 74 / 86 ms | 115 / 139 ms (+21%) |

The times are from a database under parallel questions and are only comparable with each other. The full-word path was above the 20% of SC-005,
because the prototype reads the links of a form several times. The design reads them once; that this is enough is expected, not measured.

**Limits of these results.** The check for lost own meanings uses the same note rule as the prototype, so it proves the joining, not the rule; the
rule rests on R4 and its tests. The final order was run on the 2,025 words with 3 native languages and on all 75 words; the other runs used
the order by word, with the same content. First lookups on an empty database were not compared; task T012 does that. For 027 the prototype also
knew the wording "US standard spelling of", which 028 does not contain.

## R9. ADRs and accepted specifications

| Document | Effect |
|---|---|
| ADR 0001, 0002, 0004 | none |
| ADR 0003 section 3 | none: stored rows are returned; how lists of several words are joined is not regulated there |
| ADR 0003 section 4 | none: "no forced merge" is followed |
| 018 FR-002 | amended: "instead" becomes "in addition"; the limit of 20 applies to one word |
| 025 FR-004, FR-005 | amended: content, order and limit of a joined list; an earlier result is kept |
| 020 FR-016 | unchanged inside each word |
| 027 | its class D2 disappears; new links need their wording in the note rule |

## R10. Risks

| Risk | Answer |
|---|---|
| Longer lists, many rare own meanings such as surnames | Untranslated own meanings are last; the first choice does not change |
| Near-equal meanings of two words appear twice ("hue …") | Already so today inside one word; merging would need a judgment about meaning |
| An open old page rejects a long list | Reload; D1 |
| The source changes its wording | Notes appear again, nothing is lost (FM-002) |
| Slower full-word path | One read of links; SC-005 is measured apart for each path |
