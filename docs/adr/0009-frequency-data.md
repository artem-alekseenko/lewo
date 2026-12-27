# ADR 0009: Frequency Data and Derived Serbian Latin

- **Old path**: `specs/020-lexical-frequency/adrs/0001-frequency-data.md` (ADR 0001 of feature 020)
- **Status**: Accepted by the owner (2026-12-22); proposed 2026-12-21, revised 2026-12-22
- **Related**: Constitution Principles XIV and XV; [ADR 0003](0003-storage-first-acquisition-and-provenance.md);
  [ADR 0004](0004-first-dictionary-source.md); research of feature 020 (`specs/020-lexical-frequency/research.md`) R3 to R10

## Requirement

Later filling steps need English words in order of use. ADR 0004 admits one dictionary and no frequency data. Principle XIV asks
for an ADR for a new external source. Serbian Latin is missing for many meanings that have Cyrillic forms, and storing a
transliteration is a kind of record ADR 0003 does not name.

## Decision

1. **Sources.** Wordfreq 3.1.1, English list `large` (data licence CC BY-SA 4.0), and WordNet 3.0 sense counts and definitions
   (WordNet License, which permits storage and use with its notice). Both files are pinned by SHA-256 (research R4, R5).
2. **Not dictionary sources.** They give no meanings or translations, are not registered as `KnowledgeSource` and never confirm a
   record. They sit in their own tables. WordNet counts are observations of that source for one English word.
3. **Import.** The operator downloads the original files and loads them with `knowledge_import`, which checks the digest and reads
   them without export step or new dependency. The application downloads nothing.
4. **Validity.** A built queue records the dictionary version, both digests and the rule versions; only a build that matches all of
   them is used. A changed source deletes builds in its import transaction.
5. **Retention.** A new storage layer of ADR 0003 section 7: the current file per source only, replaced by an import with a new digest.
   Builds exist for the active dictionary version only and are deleted with it or when a newer one is built.
6. **Derived values are labelled.** A lemma value is calculated by LEWO. A meaning link names its rule. Unknown is absent.
7. **Derived Serbian Latin.** Where a meaning has Cyrillic forms only, the import stores the Latin spelling by rule `sr-cyrl-latn/1`.
   The row and the sense provenance name the rule and the Cyrillic form. It comes from the same source under the same licence, adds
   no support, and is an adaptation covered by "extracted and normalized" (ADR 0004). Activation revalidates the mark (ADR 0003 section 8).
   ADR 0003 section 4 is unchanged.
8. **Attribution.** "About the data" lists both frequency sources.

## Alternatives

- A Python export script to TSV: its tests cannot run in the Temporal validation (research R6).
- A MessagePack crate: a new dependency for about 100 lines of decoding.
- SUBTLEX or Google Ngrams directly: more licence questions, and Wordfreq already combines such lists.
- Frequency from an LLM: forbidden by the owner.
- Count of translations as frequency: rejected by the owner earlier.
- Latin only where the source lists it: leaves 531 meanings without `sr-Latn`.

## Consequences

- No new dependency and no new role.
- Reversal: drop the frequency tables; lookup falls back to the present order. Derived rows disappear with the next import under a
  rule without derivation.
