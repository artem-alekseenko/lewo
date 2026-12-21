# Data Model: Vocabulary Core (018)

Canonical domain concepts (Rust `domain` layers) are separate from:

- persistence rows: PostgreSQL schemas `knowledge` and `learning`;
- generated wire types: TypeSpec v1;
- web view models.

There is no AI representation in this feature. Rule versions:

- `lexeme-normalization/1` (research R4);
- `wiktextract-mapping/1` (R2, R3);
- `knowledge-combining/1` (ADR 0003 section 4).

## Module `knowledge` (shared, no user data)

### Domain

| Concept | Identity | Fields | Invariants / spec refs |
|---|---|---|---|
| `LanguageTag` | catalogue BCP 47 tag | validated through the `language_profile` catalogue interface | FR-001 |
| `LookupKey` | (LanguageTag, key string) | produced by `lexeme-normalization/1` | DM-005 |
| `Lexeme` | (LanguageTag, normalized form, SubjectType, LexicalCategory?) | display form | DM-001, DM-005 |
| `Concept` | `ConceptId` (UUIDv7) | status `candidate`, support count (derived) | DM-001 |
| `Sense` | `SenseId` (UUIDv7) | `LexemeId`, `ConceptId`, gloss (en, ≤ 1,000 chars), status `candidate` or `withdrawn` | DM-001, DM-007 |
| `Provenance` | (record, source id, source version) | licence (SPDX), attribution URL, retrieved at, rule versions | FR-013 |
| `SourceDeclaration` | (source id, declaration version) | licence, storage permission, kind, languages, privacy class, quota policy, attribution template | FR-011 |
| `QuotaPolicy` | — | unit, limit, period, scope, margin (default 0.9) | FR-011 |
| `CombinedResult` | — | concepts with senses, support counts and missing languages | DM-008 |

Allowed values:

- `SubjectType`: `word`, `expression`, `grammar_pattern`. `grammar_pattern` is never
  produced in 018.
- `LexicalCategory`: a closed, versioned list (`noun`, `verb`, `adjective`, `adverb`,
  `pronoun`, `preposition`, `conjunction`, `numeral`, `interjection`, `particle`,
  `other`). Unknown source values map to `other`.

**Transitions**:

- A `Sense` goes from `candidate` to `withdrawn` when its last provenance entry is
  removed by revalidation.
- An unreferenced `withdrawn` sense is deleted at the next source activation.
- A `Concept` has no transitions of its own in 018.

**Determinism**: The same source versions, rule versions and inputs produce the same
combined result (DM-008). Identifiers are reused through natural-key upserts.

### Persistence (schema `knowledge`, migrations band 6xxx)

| Table | Key | Notes |
|---|---|---|
| `source_declarations` | (source_id, declaration_version) | seeded by migration for `wiktionary-en-wiktextract` |
| `source_versions` | source_version_id | source_id, label, file digest, status (`imported`, `active`, `superseded`, `deleted`), imported_at, activated_at, delete_after |
| `l0_entry_senses` | (source_version_id, sense_key) | lang, lookup key, display form, POS, gloss, concept key, base form |
| `l0_translations` | (source_version_id, concept_key, lang, lookup key) | display form, variant tags, position in the source entry |
| `lexemes` | lexeme_id; unique (lang, normalized form, subject type, category) | |
| `concepts` | concept_id; unique (source_id, concept key) | |
| `senses` | sense_id; unique (lexeme_id, concept_id) | gloss, status |
| `provenance_entries` | (record_kind, record_id, source_id) | source_version_id, licence, attribution_url, retrieved_at, rule versions |
| `lookup_records` | lookup_record_id | source_version_id, lang, lookup key, requested langs, outcome, created_at; deleted after 60 days |
| `source_quota_ledger` | (source_id, period_start) | used, reserved, exhausted_until |
| `sense_references` | (sense_id, unit_id) | from `learning` outbox events (research R8) |
| `inbox_processed_events` | event_id | idempotent consumption |

Roles:

- `lewo_knowledge` (runtime): read L0; read and write L1, L2, the quota ledger and
  references.
- `lewo_knowledge_import` (operator): write L0 and source versions; revalidate L2.

There are no foreign keys to other schemas.

### Public interface (Rust application ports exposed to `api_runtime` and `learning`)

- `lookup(LookupRequest{lang, form, requested_langs}) -> LookupResult` (FR-002, FR-003).
- `resolve_selection(ConceptId, [SenseId]) -> SelectionCheck`. This confirms that the
  records are served and belong to the `Concept` (FR-004).
- `senses_for_concept(ConceptId, langs) -> [SenseView]` (detail and FR-019).
- `data_sources() -> [SourceSummary]` (FR-020).
- `apply_reference_event(event)` (research R8).
- Operator: `import_snapshot`, `activate_version`, `run_retention`.

## Module `learning` (personal)

### Domain

| Concept | Identity | Fields | Invariants |
|---|---|---|---|
| `LearningUnit` | `LearningUnitId` (UUIDv7) | owner `ProductUserId`, `ConceptId`, `LanguageSetId` + version, typed language, selections (language → `SenseId`), created at (server) | DM-002, DM-003, DM-004 |
| `UnitStatus` | derived | `Ready` if every language of the version is selected, else `Draft` | DM-003 |
| `VocabularyOperation` | `OperationId` (client UUID) | owner, kind (`save`, `confirm`, `delete`), payload digest, result, expires at (+7 days) | FR-006 |

**Transitions** (server commit time, DM-009):

- `save` creates a unit with status derived from its selections;
- `confirm(language, SenseId)` adds a selection;
- `delete` removes the unit.

**Limits**:

- at most 10,000 units per owner (FR-010);
- one unit per (owner, `ConceptId`) — a duplicate save returns the existing unit (Edge
  Cases).

### Persistence (schema `learning`, migrations band 7xxx)

| Table | Key | Notes |
|---|---|---|
| `learning_units` | unit_id; unique (owner, concept_id) | language_set_id, language_set_version, typed_lang, created_at |
| `unit_selections` | (unit_id, lang) | sense_id; languages are the `LanguageSet` version's languages |
| `vocabulary_operations` | (owner, operation_id) | payload digest, result, expires_at |
| `learning_audit_records` | audit_id | kind, owner link (unlinked on deletion), no typed forms |
| `learning_outbox` | event_id | `LearningUnitCreatedV1` and `LearningUnitDeletedV1` |

Role `lewo_learning`: CRUD on its own tables, with deletion and retention privileges as in
the existing modules.

### Public interface

- Save, confirm, delete, list and detail for an authenticated owner. These validate
  through the `knowledge` port and the `language_profile` port (FR-021).
- Export contribution: all units with selections (FR-022).
- Deletion contribution: delete units, selections and operations; unlink audit; emit
  `LearningUnitDeletedV1` per unit.

## Mappings

| Domain | Wire (v1) | UI |
|---|---|---|
| `Concept` + `Sense`s | `Meaning {conceptId, typed: SenseView, cue, translations: {lang: [SenseView]}, preselected: {lang: senseId}, missingLanguages, supportCount}` | radio group per meaning; select per language |
| `Provenance` | `Attribution {sourceName, entryUrl, licenceId, licenceUrl, changeNotice}` | link next to text |
| `LearningUnit` | `VocabularyEntry {entryId, conceptId, status, languageSetVersion, selections, missingLanguages, createdAt}` | list row and detail |

## Absent impact

- `Review`, `Probe`, `SkillState` and `ReviewSchedule` are not affected; they belong to 019.
- Usage examples are not stored in 018.
