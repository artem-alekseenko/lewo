# Research: Vocabulary Core (018)

Each item: Decision, Rationale, Alternatives considered, Remaining risk and verification.
Accepted cross-feature decisions (ADR 0001–0004) are not reopened here.

## R1. Snapshot input format and decompression

- **Decision**: The importer reads the pinned English-edition file
  `raw-wiktextract-data.jsonl.gz` from a local path. It decompresses the file as a stream
  with the `flate2` crate, using its pure-Rust `miniz_oxide` backend. It computes SHA-256
  over the compressed bytes and compares the result with the operator-supplied digest
  before activation is allowed.
- **Rationale**: The file is 2.9 GB compressed and 24.8 GB uncompressed (ADR 0004). Reading
  `.gz` directly avoids 25 GB of temporary disk on the VPS. A digest of the downloaded
  artifact is what the operator can pin.
- **Alternatives**:
  - Require the operator to decompress the file first: rejected because of the disk use.
  - Pipe `zcat` into stdin: rejected because the digest would then cover a stream the
    operator cannot easily pin, and shell piping adds operator error.
  - Use the deprecated per-language post-processed files: rejected because they lack the
    English translation tables that carry `Concept`s.
- **Risk / verification**: `flate2` is a new production dependency. It is recorded in
  [adrs/0001](adrs/0001-dictionary-snapshot-import.md) and checked by `cargo deny`. Import
  time and peak memory are measured on the pinned file (R5).

## R2. Mapping Wiktextract to Lexeme / Sense / Concept

- **Decision** (mapping rule `wiktextract-mapping/1`):
  - An English entry sense or translation group with a `sense` gloss becomes a `Concept`.
    Its key is (English word, part of speech, normalized gloss).
  - The English `Sense` refers to that `Concept`. Each translation in the group becomes a
    `Sense` of a target-language `Lexeme` that refers to the same `Concept`.
  - A translation without a `sense` field is attached only if the English entry has
    exactly one sense for that part of speech. Otherwise it is dropped and counted in the
    import report.
  - Non-English lookup works through a reverse index (language, normalized form) →
    translation rows → `Concept` keys. Glosses always come from the English sense.
  - An English sense with `form_of` keeps the first word it names as its base form. Lookup
    uses it only when the typed form has no native-language translation (added 2026-12-21, FR-002).
- **Rationale**: Translation tables are the only multilingual alignment in the source.
  This matches ADR 0004 option A and ADR 0001 (equivalence as shared `Concept`).
- **Alternatives**:
  - Fuzzy matching of `sense` text to English glosses: rejected because it is not
    deterministic enough to audit.
  - Using non-English language sections as `Concept` anchors: rejected because they have
    no cross-language links.
- **Risk / verification**: The README says `sense` is free text that "may not match any
  gloss exactly". The Concept key therefore uses the translation-group `sense` text itself,
  not a gloss match. The fixture test (spec Test Strategy, FR-017) and the coverage
  baseline (SC-003) measure the loss.

## R3. Language and script/region mapping

- **Decision** (mapping table versioned inside `wiktextract-mapping/1`):

  | Catalogue tag | Wiktextract `code` / `tags` rule |
  |---|---|
  | `en`, `fr`, `it`, `ru`, `ar`, `he` | `code` equal to the language subtag |
  | `pt-BR` / `pt-PT` | `code=pt`. A `Brazil` or `Portugal` tag selects the variant. An untagged form serves both. |
  | `sr`, `sr-Cyrl`, `sr-Latn` | `code=sh` (Serbo-Croatian) with `Cyrillic` or `Roman` tag. A form without a tag is classified by script detection. `sr` serves the form in the script the user chose at onboarding (catalogue `requiresScriptSelection`). |
  | `zh`, `zh-Hans`, `zh-Hant` | `code=cmn` or `zh`, with `Simplified-Chinese` or `Traditional-Chinese` tag. The pinned file has no such tags: an untagged form lists its scripts as `詞典 /词典`, where the last part is simplified and the others are traditional. A single form serves both. `zh` serves the simplified form. |

- **Rationale**: These are the catalogue options. The tags are the source's own
  classification. No AI or transliteration library is involved, except the deterministic
  Serbian Cyrillic–Latin table that is used only for lookup keys (spec DM-005).
- **Alternatives**: Collapse variants to the base language: rejected because the catalogue
  distinguishes them and users chose them.
- **Risk / verification**: The exact tag spellings must be confirmed against the pinned
  file. A mapping task extracts the distinct (`code`, `tags`) pairs for these languages
  from the pinned file and freezes the table before the mapping code is written.
  Unknown pairs are counted, not guessed.
- **Correction (2026-12-21)**: The pinned 2026-10-01 file showed that Chinese rows carry no
  script tag. The rule was corrected before any version was activated, so no stored record
  used the earlier text and the version stays `wiktextract-mapping/1`.

## R4. Normalization rule `lexeme-normalization/1`

- **Decision**: NFC (existing `unicode-normalization` dependency), then trim, then
  Unicode default case folding for `en`, `fr`, `it`, `pt`, `ru` and `sr`. No folding for
  `ar`, `he` and `zh`. Arabic tashkeel and Hebrew niqqud are stripped for the lookup key
  only; the display form keeps them. Serbian lookup keys are transliterated to Latin.
- **Rationale**: Users type without diacritic marks in Arabic and Hebrew. Case must not
  split lookups.
- **Alternatives**: Locale-aware ICU folding: rejected as a large new dependency without a
  measured need (Principle XIV).
- **Risk / verification**: Unit fixtures for each language (spec Test Strategy DM-005).

## R5. L0 size and import duration

- **Decision**: L0 stores only filtered rows:
  - `l0_entry_senses`: English senses that have translations, plus entries of catalogue
    languages, with display form, lookup key, part of speech, gloss and sense key;
  - `l0_translations`: translation rows for catalogue languages.
  Rows are keyed by `source_version_id`. Loading uses `COPY` in batches of 10,000 rows.
- **Rationale**: Keeps the storage estimate within ≤ 3 GiB (spec Cost Budget) and keeps
  the import within ≤ 60 minutes.
- **Risk / verification**: No measurement exists yet. A dedicated measurement task runs
  the importer on the pinned file in the isolated test stand. It records rows, bytes,
  duration and peak resident memory in `specs/018-vocabulary-core/evidence/l0-measurement.md`.
  If the limits are exceeded, that task stops for an owner decision instead of raising
  the limits.

## R6. Storage-first lookup transaction and concurrency

- **Decision**:
  - Lookup computes the key, then reads L2.
  - Missing languages go to sources through the registry. Each call is under its own
    quota reservation.
  - Combining runs in memory. One transaction upserts L2 records with
    `INSERT … ON CONFLICT DO NOTHING` on natural keys and writes the L1 record.
  - The committed rows are reread.
  - A transaction-scoped advisory lock on the lookup key serializes concurrent misses.
- **Rationale**: Satisfies AC-US2-002 (one stored result) with PostgreSQL only (D5).
- **Alternatives**: Application-level single-flight: rejected because it does not hold
  across processes and is lost on restart.

## R7. Quota guard

- **Decision**:
  - Table `knowledge.source_quota_ledger` keyed by (source_id, period_start).
  - Reservation is one statement:
    `UPDATE … SET reserved = reserved + $cost WHERE used + reserved + $cost <= floor(limit * margin) RETURNING …`.
  - Settlement moves the reservation to `used`.
  - A quota error sets `exhausted_until = period_end`.
  - Period boundaries use PostgreSQL `now()` (server time).
- **Rationale**: Atomic under concurrency without locks held across network calls.
- **Verification**: A property test with 50 concurrent reservations never exceeds the
  margin (SC-005).

## R8. Reference counts across modules

- **Decision**: The `learning` outbox publishes `LearningUnitCreatedV1 {unit_id, sense_ids}`
  and `LearningUnitDeletedV1 {unit_id, sense_ids}`. The existing outbox-worker pattern
  delivers them to a `knowledge` port that maintains
  `knowledge.sense_references(sense_id, unit_id)`. This is idempotent per `unit_id`.
  Counts are derived from that table.
- **Rationale**: ADR 0002 forbids cross-schema reads. ADR 0003 section 8 needs references
  for withdrawn records.
- **Alternatives**: Synchronous call from `learning` into `knowledge` inside the save
  transaction: rejected because two schemas cannot share one transaction under separate
  roles, and the existing pattern is the outbox.

## R9. Feature flag

- **Decision**: Runtime setting `LEWO_VOCABULARY_ENABLED` (default `false`) in
  `api_runtime` settings. When it is off, routes are not mounted and return `not_found`.
  The web client learns availability from a field in an existing session-level response
  or from a vocabulary probe returning `not_found`.
- **Rationale**: This is the smallest mechanism. The onboarding feature configuration is
  experiment-specific and is not reused (Principle IV separates flags from experiments).
- **Verification**: An HTTP test checks that with the flag off every vocabulary route
  answers `not_found`.

## R10. Web client structure

- **Decision**: New `web/src/features/vocabulary/{domain,application,infrastructure,interface}`,
  mirroring `features/onboarding`. Generated contract types and ajv validation go through
  `web/src/shared/contracts`. The offline queue extends the existing single-queue pattern
  with vocabulary mutations.
- **Rationale**: Reuses existing patterns; no router is introduced. The vocabulary view is
  reached from the post-onboarding state.
- **Risk**: Adding a second top-level view without a router may need a small view switch.
  It is kept inside one task.

## Open items

None that block design. R3 tag spellings and R5 sizes are verified by dedicated early
tasks with stop conditions.
