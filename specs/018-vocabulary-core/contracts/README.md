# Vocabulary contracts (v1)

Canonical source: a TypeSpec project in this directory (`main.tsp`, `v1/*.tsp`). It has
the same layout, pins and emitter options as `specs/004-registration-account-policy/contracts`:

- TypeSpec 1.14.0 and Node from the root `.nvmrc`;
- OpenAPI 3.1 written to `generated/openapi/vocabulary.v1.openapi.yaml`;
- JSON Schema written to `generated/json-schema/`;
- `operation-id-strategy: explicit-only`;
- sealed object schemas.

The TypeSpec project is authored by a task in `tasks.md`. This README is the design input
for that task. Generated files are never edited by hand.
`scripts/contracts/verify-generated.sh` gains this project as the third entry.

## Operations (base path `/api/v1/vocabulary`)

| Operation id | Method and path | Request | Success | Errors |
|---|---|---|---|---|
| `lookupVocabulary` | `POST /lookups` | `{language, form, operationId?}` (language ∈ current set; form 1–100 scalars after NFC) | `200 LookupResult` | `invalid_input`, `language_not_in_set`, `onboarding_incomplete`, `rate_limited`, `temporarily_unavailable` |
| `createVocabularyEntry` | `POST /entries` | `{operationId, languageSetVersion, typedLanguage, conceptId, selections: {lang: senseId}}` | `201 VocabularyEntry`; replay returns `200` with the same body | `operation_conflict`, `language_set_changed`, `knowledge_changed`, `no_translations`, `vocabulary_limit_reached`, `invalid_input`, `rate_limited` |
| `listVocabularyEntries` | `GET /entries?cursor&limit≤50` | — | `200 {entries, nextCursor?}` | `invalid_cursor` |
| `getVocabularyEntry` | `GET /entries/{entryId}` | — | `200 VocabularyEntryDetail` | `not_found` |
| `confirmVocabularySense` | `POST /entries/{entryId}/selections` | `{operationId, language, senseId}` | `200 VocabularyEntry` | `not_found`, `operation_conflict`, `knowledge_changed`, `language_not_missing` |
| `deleteVocabularyEntry` | `DELETE /entries/{entryId}` with header `Lewo-Operation-Id` | — | `204` (also for a repeat or an already deleted entry) | `operation_conflict` |
| `listDataSources` | `GET /data-sources` | — | `200 {sources: [SourceSummary]}` | — |

Lookup is `POST` so that typed text stays out of URLs, proxy logs and history. It is
counted as a read for rate limits (CL-002). When `LEWO_VOCABULARY_ENABLED` is off, every
operation returns `404 not_found`.

## Models

- `LookupResult`:
  - `outcome`: `found`, `partial`, `not_found` or `source_unavailable`; open enum;
  - `meanings: Meaning[] (≤ 20)`;
  - `languageSetVersion`.
- `Meaning`:
  - `conceptId`, `subjectType`, `lexicalCategory` (open enum);
  - `typed: SenseView`;
  - `cue: {language, text}`;
  - `glossEn`;
  - `translations: Record<lang, SenseView[]>`;
  - `preselected: Record<lang, senseId>`;
  - `missingLanguages: lang[]`;
  - `supportCount`.
- `SenseView`: `senseId`, `language`, `displayForm`, `status` (`candidate`, `withdrawn`),
  `attribution: Attribution[]`.
- `Attribution`: `sourceId`, `sourceName`, `entryUrl`, `licenceId` (SPDX), `licenceUrl`,
  `changeNotice`.
- `VocabularyEntry`: `entryId`, `conceptId`, `status` (`ready`, `draft`),
  `languageSetVersion`, `typedLanguage`, `selections: Record<lang, SenseView>`,
  `missingLanguages`, `createdAt` (server time, RFC 3339).
- `VocabularyEntryDetail`: `VocabularyEntry` plus `glossEn`, `lexicalCategory`,
  `subjectType`, and `availableForMissing: Record<lang, SenseView[]>` (FR-019).
- `SourceSummary`: `sourceId`, `sourceName`, `activeVersionLabel`, `activatedAt`,
  `licenceId`, `licenceUrl`, `changeNotice`.
- Errors use the existing error envelope of 001/004 with the codes listed above.

## Compatibility

- This is a new major `v1`; there are no existing consumers.
- Additive fields only within v1. Clients ignore unknown fields and unknown values of the
  open enums `lexicalCategory`, `outcome` and error `code`.

## Fixtures (`fixtures/v1/`, classified in `manifest.json`)

- **schema-valid**: a lookup with 3 languages, including RTL `he`; partial and not-found
  outcomes; Ready and Draft entries; a source list.
- **schema-invalid**: an empty form; a form of 101 scalars; an unknown field; a missing
  `operationId`; more than 7 selections.
- **schema-valid, application-invalid**: a language outside the set; a sense of another
  concept; a stale `languageSetVersion`.
