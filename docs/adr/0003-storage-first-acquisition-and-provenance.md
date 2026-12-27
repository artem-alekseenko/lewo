# ADR 0003: Storage-First Acquisition and Provenance

- **Status**: Accepted (2026-12-20)
- **Amended by**: [ADR 0009](0009-frequency-data.md) adds a storage layer for frequency data to section 7;
  [ADR 0010](0010-lookup-completeness.md) replaces section 3 step 2
- **Date**: 2026-12-20
- **Decision owners**: Product owner; backend and product architecture
- **Related**: Constitution 2.0.0 Principles I, VII, IX, X, XIV, XV;
  [ADR 0001](0001-vocabulary-domain-model.md) (item 6 amended here);
  [ADR 0002](0002-knowledge-and-learning-modules.md);
  [ADR 0004](0004-first-dictionary-source.md); `docs/product-gap-analysis.md` decisions
  D4, D5, D7, D8 and item 4.4; `specs/001-language-profile-onboarding` CL-001

## Context and evidence

Decision D8 moves the first external knowledge source into feature 018. A user types a
word in one language of their `LanguageSet`. The system finds meanings and translations
in a free dictionary without AI. There is no manual entry of meanings or translations.

Principle XV requires the system to:

- look up its own knowledge base before calling a provider;
- ask the provider only for missing knowledge;
- store a permitted result with provenance before use;
- give every storage layer a retention period and a revalidation or removal rule.

Decision D7 makes knowledge obtained for one user available to every user. Decision D5
keeps PostgreSQL as the only store. The owner wants several free providers over time,
each used only within its free quota. Answers from different providers must be combined
before they are stored and shown.

## Decision

### 1. Provider mechanism

- **Port.** The `knowledge` module reaches every external source through one
  provider-neutral port, `KnowledgeSource`. An adapter answers one question: given a
  (language tag, normalized form) pair and a set of target language tags, it returns
  `Sense`s and their translations. An adapter may read a local imported snapshot or call
  an online service.
- **Declaration.** Each adapter has a versioned declaration:
  - source id;
  - licence (SPDX identifier);
  - storage permission: `store` or `transient`;
  - source kind: `dictionary` or `machine_learned`;
  - supported language tags;
  - privacy class: `local`, or `third_party` if user-typed text leaves LEWO;
  - quota policy (section 2);
  - attribution template.
- **Registry.** Configuration lists the enabled sources and their order. A source is
  disabled by default. Amended by the owner on 2026-12-26: without configuration the local dictionary
  source is enabled, because `vocabulary.enabled` still keeps the feature off (KNO-007).
- **Connection rules.**
  - Each new source needs its own ADR (Principle XIV) and its own feature.
  - A `machine_learned` source is AI and follows Principle VII. It is outside feature 018.
  - A `third_party` source requires a privacy notice update before production.
  - Only `store` sources may supply the knowledge base. Under Principle XV, results of a
    `transient` source never enter it.

### 2. Free-quota guard

- **Quota policy.** A source declares its free quota as:
  - unit: requests or characters;
  - limit per period;
  - period and reset rule, for example hourly UTC or calendar month;
  - scope: per key or per outgoing IP;
  - safety margin: 90% of the limit by default.
- **Ledger.** PostgreSQL keeps a quota ledger per (source, period).
  - Before a call, the cost is reserved in one atomic statement. The reservation succeeds
    only if usage plus cost stays within the margin.
  - A failed reservation skips the source for this lookup.
  - A provider "quota exceeded" or HTTP 429 answer marks the source exhausted until the
    period resets.
- **No paid overage.** LEWO never sends a call that the free quota does not cover.
  Every call, skip and exhaustion is recorded with its source and cost unit (Principle X).
- **Sources without a quota.** A local snapshot declares no quota and skips the ledger.

### 3. Lookup order

A lookup for (language tag, normalized form, requested languages) runs as follows:

1. Read the knowledge base.
2. Decide whether the knowledge base already answers the lookup. It does if it has data
   for every requested language. It also does if a lookup record shows that every enabled
   source, at its current version, has no more data. In either case no source is called.
3. Otherwise ask the enabled sources, in registry order, only for the missing languages.
   A source whose quota guard refuses the call is skipped.
4. Combine the results (section 4).
5. Store the combined results with provenance in one transaction.
6. Return stored rows, never raw source responses.

Concurrent lookups of the same key produce one stored result. The unique key is
(source id, source version, language tag, normalized form).

### 4. Combining results from several sources

Combining is deterministic code. There is no AI judge.

1. **Normalize** every written form: NFC, then the language rules versioned under
   ADR 0001 item 1. Rules include case folding where the language has case and
   Serbian Cyrillic–Latin mapping for matching only.
2. **Match each candidate `Sense` to an existing `Concept`.** Signals, in order:
   - the same source sense identifier;
   - the same lexical category, plus one or more equal normalized translations;
   - back-translations that contain the pivot `Lexeme` of the `Concept`.
   A candidate that matches none of these creates a new `Concept`.
3. **Support count.** Equal translations from different sources are stored once. Each
   source that confirms a translation adds its own provenance record, and the number of
   independent sources is the support count.
4. **No forced merge.** Conflicting results stay as separate candidate `Sense`s or
   `Concept`s. The user chooses the meaning when creating a `LearningUnit`.
   Unresolved conflicts may later go to an AI judge under Principle VII. That judge
   belongs to a later AI feature.
5. The combining rule set has a version. Each stored record records the version that
   produced it.

### 5. Knowledge status (amends ADR 0001 item 6)

- Every record that a source supplies is stored as `candidate` with its provenance.
- Candidates from an ADR-approved `dictionary` source are served to all users. This
  replaces ADR 0001 item 6: previously only canonical knowledge was served to users
  other than its originator. Dictionary candidates hold no user data, so Principle I
  still holds.
- Promotion to `canonical` stays under ADR 0001 and Principle VII. No feature promotes
  candidates yet.

### 6. Provenance

Every knowledge-base record stores one provenance entry per confirming source, with:

- source id and declaration version;
- source version, for example the dump date, extraction date and file digest for a
  snapshot, or the API version for an online service;
- licence as an SPDX identifier;
- attribution URL of the source entry;
- retrieval time;
- import, mapping and combining rule versions.

Each entry can be removed or relicensed separately.

### 7. Storage layers and retention

| Layer | Content | Retention and removal |
|---|---|---|
| L0 Source snapshot | Imported, filtered copy of a local source (ADR 0004). Not shown to users. | The active version only. A previous version is deleted 5 days after a new version becomes active. |
| L1 Lookup records | Source, source version, language tag, normalized form, requested languages, outcome (found, partial, not found), time. No user id. | 60 days, then deleted. |
| L1q Quota ledger | Usage per source and period. | Current and previous period. Older periods are aggregated into cost metrics and deleted. |
| L2 Knowledge base | `Lexeme`, `Sense`, `Concept`, translations and provenance. | Kept as long as at least one source confirms the record. It is not removed because nobody studies it. Revalidation is in section 8. |
| L3 Personal links | A user's `LearningUnit`s, which point to L2 records, in module `learning`. | Until the user deletes the entry or the account. CL-001 deadlines apply: 30 days active stores, 90 days backups. Deleting a user removes the links only, never L2 records. |

### 8. Revalidation

Activating a new version of a source revalidates every L2 provenance entry from that
source:

- an unchanged entry gets the new source version;
- a changed entry is updated with new provenance;
- an entry the source no longer contains is removed. A record without any remaining
  provenance entry becomes `withdrawn` and is no longer returned by new lookups.

A `withdrawn` record that a `LearningUnit` refers to is kept until the last reference
is gone. An unreferenced `withdrawn` record is deleted when the next source version is
activated. An online source is revalidated when its declared version changes.

`knowledge` cannot read `learning` tables (ADR 0002). It learns about references from
`learning` outbox events: a unit was created with given `SenseId`s, or a unit was deleted.

### 9. Privacy

- L0, L1, L1q and L2 hold no user identifier.
- L2 holds no user-typed text that no source confirmed. A lookup that finds nothing
  leaves only the L1 record.
- Account deletion removes L3 rows only. ADR 0001 item 7 (user-entered candidates) is
  unused while manual entry is out of scope (D8).

## Consequences

- Feature 018 needs no AI, no paid provider and no new infrastructure.
- The knowledge base grows with the words users look up and keeps them for later users.
  This satisfies D7.
- The knowledge base never retains a record that no source confirms, except while a
  user still studies it. This gives Principle XV a removal rule without deleting
  knowledge merely because nobody studies it now.
- The provider registry, quota guard and combining rules are built once in 018 and
  exercised with test sources. Additional real sources are separate features.
- A typed word that no source knows stays in L1 for 60 days without a user link. The
  privacy notice must name this record.

## Rejected alternatives

- **Import a whole dictionary into L2.** This would make unused source data look like
  confirmed product knowledge. Revalidation and licence separation would also get larger.
- **Serve L0 directly.** This bypasses provenance per served record and the shared
  `Concept` identity that `LearningUnit`s need.
- **Delete unused knowledge after a fixed period.** Rejected by the owner. Knowledge
  nobody studies today is still useful later.
- **LLM-as-judge for combining in 018.** That would be AI, which D8 excludes from 018.
  Principle VII also requires a deterministic check before an AI judge.
- **Redis or another cache.** Rejected by D5 and Principle XIV.
