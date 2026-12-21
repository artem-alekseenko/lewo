# ADR 0001 (feature 020): Frequency Data

- **Status**: Proposed (2026-12-21), waits for the owner
- **Related**: Constitution Principles XIV and XV; [ADR 0004](../../../docs/adr/0004-first-dictionary-source.md);
  [research](../research.md) R4 to R6

## Requirement

Later filling steps need words in order of use. ADR 0004 admits one dictionary and no frequency data. Principle XIV asks
for an ADR for a new external source.

## Decision

1. **Sources.** Wordfreq 3.1.1, English list `large`: licence of the data CC BY-SA 4.0. WordNet 3.0 tag counts and definitions: WordNet
   License, which permits storage and use with its notice.
2. **Not a dictionary source.** They give no meanings or translations, are not registered as `KnowledgeSource` and never
   confirm a record. They sit in their own tables.
3. **Import.** An operator exports each source once with a script to one TSV file, pins its SHA-256 and loads it with
   `knowledge_import`. The application downloads nothing.
4. **Retention.** One version per source; a new import replaces it. Derived rows belong to one dictionary version and are deleted
   when an order for a newer one is built.
5. **Derived values are labelled.** A lemma value is calculated by LEWO. A meaning link names its rule. Unknown is absent.
6. **Attribution.** "About the data" lists both sources.

## Alternatives

- Read the Wordfreq package file in Rust: needs a new decoder dependency for one yearly import.
- SUBTLEX or Google Ngrams directly: more licence questions, and Wordfreq already combines such lists.
- Frequency from an LLM: forbidden by the owner.
- Count of translations as frequency: rejected by the owner earlier.

## Consequences

- No new Rust dependency and no new role. Python is needed only by the operator who exports the files.
- Reversal: drop the tables; lookup falls back to the present order.
