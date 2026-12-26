# ADR 0001 (feature 030): Three Languages and One Place for Their List

- **Status**: Accepted by the owner (2026-12-25)
- **Related**: [ADR 0004](../../../docs/adr/0004-first-dictionary-source.md) "Context and evidence"; 018 research R3;
  [research](../research.md) R1 to R6

## Requirement

ADR 0004 chose the dictionary source for a catalogue of 14 options in 9 languages, and 018 research R3 fixed the table that maps the source
to them. Since then every dictionary feature has carried Portuguese regions, Chinese scripts, Arabic and Hebrew through its rules, tests
and measurements, while the difficulties of the work came from Serbian and from missing translations. The planned filling of gaps by a
model multiplies its calls and checks by the number of languages. The list of languages is repeated in five places of the backend and once
in the web application ([research R1](../research.md#r1-where-the-list-is-repeated)).

## Decision

1. **Three languages.** LEWO offers Russian, English and Serbian. Serbian stays ekavian in Cyrillic and Latin (020). The catalogue holds
   the options `en`, `ru`, `sr`, `sr-Cyrl` and `sr-Latn` with their identifiers of version 1 and is published as version 2.
2. **One place.** The list is the reviewed catalogue file `backend/bootstrap/language-catalogue/catalogue.json`. The dictionary source
   takes its declared languages from it. Rules that are specific to a language (the import rule, normalisation) and the localized names in
   the web application are compared with it by tests. The stored copy in `knowledge.source_declarations` is dropped.
3. **Removed, not marked.** The other languages leave the catalogue, the import rule (`wiktextract-mapping/6`), normalisation, the web
   names, the tests and the fixtures. Their rules stay in the history of the repository. Stored dictionary forms in those languages are removed by the
   activation of the next dictionary version. Other data in those languages is found by a read-only query and removed from the test stand
   by resetting its database.
4. **What stays.** The mechanism of catalogue versions and of a selection that the current catalogue no longer supports (001); the
   interface locales `en`, `ar` and `he`; the source, its licence and the pinned file of ADR 0004.
5. **Replaced in ADR 0004.** The sentence that the source must cover every language of catalogue version 1, and the list of 14 options.
   The choice of the source and everything else in ADR 0004 stay.
6. **Later.** A protocol for adding a language is a separate feature. Until then the comparisons of decision 2 are what a new language
   must satisfy.

## Alternatives

- **Keep the options and switch off their roles.** Rejected: the onboarding screen fails as a whole when an active option supports no role,
  and the list would still be carried by every rule ([research R2](../research.md#r2-removed-options-or-switched-off-roles)).
- **Keep the rules of the other languages behind the list.** Rejected by the owner: every change of the import rule would still be checked
  against them.
- **Delete profiles and saved words of removed languages by code.** Rejected: language sets are immutable history with restricting
  references, and such data exists only on the test stand ([research R5](../research.md#r5-existing-data)).

## Consequences

- The previous image cannot start after version 2 is published: its catalogue step refuses the retired version 1. A rollback is a new
  release with a higher catalogue version.
- A database that had version 1 keeps it as retired history with its 14 options. No user sees it.
- The dictionary is imported again from the pinned file under rule 6. Rows of the superseded version stay for the 5 days of retention.
- The import report of rule 6 has a larger `unmapped_code` and translations in three tags only.
- Adding a language later means a new catalogue version, its import and normalisation rules and its web names; the comparison tests name
  what is missing.
