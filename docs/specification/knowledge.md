# Knowledge

Prefix `KNO`. This module describes the shared dictionary knowledge: its model, the sources that supply it, the free-quota guard,
the order in which a lookup uses storage and sources, combining, provenance, and the storage layers with their retention. Coverage:
[`018.md`](../../specs/031-current-state-baseline/coverage/018.md) (the rows on these subjects and the ADR of 018).

The decisions behind the module stay in the cross-feature ADRs, which this file does not repeat:
[ADR 0001 Vocabulary domain model](../adr/0001-vocabulary-domain-model.md),
[ADR 0002 Knowledge and learning modules](../adr/0002-knowledge-and-learning-modules.md),
[ADR 0003 Storage-first acquisition and provenance](../adr/0003-storage-first-acquisition-and-provenance.md) and
[ADR 0004 First dictionary source](../adr/0004-first-dictionary-source.md). Where the code differs from them, the rule below states the
code and points to an entry of [`differences.md`](../../specs/031-current-state-baseline/coverage/differences.md).

The backend code is in `backend/crates/knowledge`; its tables are in the schema `knowledge` (`backend/migrations/knowledge`). The personal
entries that refer to knowledge belong to learning.

## Model

- **KNO-001**: Knowledge is shared by all users. No table of the schema `knowledge` has a user or owner column, and no knowledge row holds
  a user identifier. Deleting a user's learning data deletes and changes no knowledge row.
- **KNO-002**: A lexeme is identified by language tag, normalized form, subject type and lexical category, which together are unique; a
  missing category counts as one value. A form that contains whitespace is an `expression`, any other form a `word`;
  `grammar_pattern` is allowed by the schema and never produced. The lexical categories are `noun`, `verb`, `adjective`, `adverb`,
  `pronoun`, `preposition`, `conjunction`, `numeral`, `interjection`, `particle` and `other`. The display form keeps the spelling of the
  source.
- **KNO-003**: Forms are normalized by the rule `lexeme-normalization/2`. A form is NFC-normalized and trimmed and must then have 1 to 100
  Unicode scalar values and no control character. The normalized form folds case. The match key, equal to the lookup key of rule 1,
  transliterates Serbian Cyrillic to Latin, so `sr-Cyrl` and `sr-Latn` forms meet; the transliteration applies to keys only. The search key
  also drops stress and tone marks in Russian and Serbian and equals the match key in English. Only the primary subtags `en`, `ru` and `sr`
  are supported; a form in any other language is refused.
- **KNO-004**: A concept is identified by its source and the source's concept key, and its status is always `candidate`; its support count
  is derived from provenance and not stored. A sense refers to exactly one lexeme and one concept, and a concept has at most one sense per
  lexeme. A sense has an English gloss of 1 to 1,000 characters and the status `candidate` or `withdrawn`.
- **KNO-005**: Every record a source supplies is stored as `candidate` and is served to every user. No code promotes a record to
  `canonical`.

## Sources

- **KNO-006**: Every source is reached through the port `KnowledgeSource` and has a versioned declaration: source id, declaration version,
  SPDX licence, storage permission `store` or `transient`, kind `dictionary` or `machine_learned`, privacy class `local` or `third_party`, an
  optional quota policy and an attribution template. The languages of a source are those of the language catalogue (LPR-001). The only
  source is `wiktionary-en-wiktextract`, declaration 1, `CC-BY-SA-4.0`, `store`, `dictionary`, `local`, without a quota; it reads the
  active L0 version in PostgreSQL.
- **KNO-007**: `LEWO_KNOWLEDGE_SOURCES` lists the enabled sources, separated by commas, in the order in which they are asked. When it is
  unset, `wiktionary-en-wiktextract` is enabled ([D-009](../../specs/031-current-state-baseline/coverage/differences.md)). An empty list, an
  entry that is not a source id, a repeated, unknown, `machine_learned` or `transient` source refuses the configuration.
- **KNO-008**: A lookup makes no outgoing network call. The crates on the lookup path declare only reviewed dependencies and name no HTTP or
  network client.

## Free quota

- **KNO-009**: A quota policy has a unit (`requests` or `characters`), a limit, a period (hourly, daily or calendar month, in UTC), a scope
  (per key or per outgoing IP) and a margin from 1 to 100 percent, 90 by default. A call costs 1 request or the number of characters of the
  lookup key. A source without a quota policy never touches the ledger.
- **KNO-010**: Before a call the cost is reserved in one statement on the ledger row of the source and the current period, whose start is
  PostgreSQL time truncated in UTC. The reservation succeeds only when used plus reserved plus cost stays within the floor of limit times
  margin and the source is not exhausted. A refused reservation or a failed ledger skips the source for this lookup, so the result lists the
  languages it lacks. After the call the reservation moves to used; a provider quota error instead marks the source exhausted until its
  period ends, and no call is sent meanwhile.

## Storage first

- **KNO-011**: A lookup reads the knowledge base first. The stored rows answer alone only when the lookup records show that every enabled
  source that supports the typed language was asked, at its active version, for this key and for every requested language that it
  supports; stored meanings alone do not decide. Otherwise each such source is asked, in registry order, only for the requested languages
  it supports and has no record for.
- **KNO-012**: The answers are combined and stored with provenance, together with one lookup record per answering source, in one
  transaction that holds an advisory lock on the language and key. Answers that a concurrent lookup has already recorded are dropped. The
  response is built by reading the committed rows, never from raw source answers. Concurrent lookups of one key therefore store one result
  and return the same identifiers.
- **KNO-013**: A source has 2 seconds to answer. A source that fails, times out or has no active version is skipped, stores nothing and
  writes no lookup record, so the next lookup asks it again. When the stored meanings then do not cover every requested language, the
  outcome is `source_unavailable` ([D-011](../../specs/031-current-state-baseline/coverage/differences.md)); the stored meanings are still
  returned.

## Combining

- **KNO-014**: Combining follows the rule `knowledge-combining/1` and is deterministic code without AI. Each source sense is matched to a
  concept by the first signal that names exactly one concept: the same source sense identifier; the same lexical category with one or more
  equal translations; back-translations that contain the pivot lexeme of the concept. A signal that names several concepts decides
  nothing, and the second and third signals never join a concept that already holds another sense of the same source. A sense that no
  signal matches creates a new concept, so conflicting results stay apart. Translations are compared by match key, never by search key.
- **KNO-015**: An equal translation from several sources is stored once, and each confirming source adds its own provenance entry; the
  number of these sources is the support count. The first source in registry order gives a concept its gloss. The same source versions,
  rule versions and input give the same concepts, senses and support counts.

## Provenance

- **KNO-016**: Every stored lexeme, concept and sense has one provenance entry per confirming source, and at most one per source. An entry
  holds the source id and declaration version, the source version, the SPDX licence, an `https` attribution URL of the source entry, the
  retrieval time, the normalization, mapping and combining rule versions and, for a derived form, the derivation rule and the form it was
  derived from.

## Storage layers and retention

- **KNO-017**: An L0 source version is `imported`, `active`, `superseded` or `deleted`, and a source has at most one `active` version.
  Lookups read only the active version. The activation that makes a version active makes the previous one `superseded`, with its L0 rows
  to be deleted 5 days after the activation.
- **KNO-018**: While `vocabulary.enabled` is on, the retention worker deletes, in batches of at most 10,000 rows, the L0 rows of a
  superseded version whose deadline has passed. A version without rows becomes `deleted`; its row stays because lookup records refer to it.
  The runtime role deletes L0 rows only through the function `knowledge.delete_expired_l0`.
- **KNO-019**: A lookup record (L1) holds the source version, language tag, lookup key, requested languages, outcome (`found`, `partial`,
  `not_found` or `source_unavailable`) and server time, and no user identifier. While `vocabulary.enabled` is on, the retention worker
  deletes it 60 days after its creation; the next lookup of that key then asks the source again.
- **KNO-020**: A knowledge record (L2) is kept while a source confirms it; it is not removed because nobody studies it. Activating a
  version revalidates every provenance entry of its source in the transaction that switches the active version: a listed unchanged sense
  gets the new version, a changed one is updated with new provenance, and every other entry of the source is removed. A sense left without
  an entry becomes `withdrawn` and is not served to new lookups. Lookups use the old version until the switch commits; an interrupted
  activation stores nothing and running it again completes it.
- **KNO-021**: A withdrawn sense that a learning unit refers to is kept. The next activation deletes every withdrawn sense without a
  reference, then every lexeme and concept left without a sense and without provenance. Knowledge learns the references from the unit
  created and unit deleted events of the learning outbox: one reference per sense and unit, each event consumed once, the unit identifier
  opaque.
- **KNO-022**: The runtime role `lewo_knowledge` reads L0 and reads and writes the lookup records, the knowledge base, the quota ledger and
  the sense references; it cannot write L0. The operator role `lewo_knowledge_import` writes L0, the source versions and the frequency data
  and revalidates the knowledge base; it reads the references and never writes them. Both roles are `NOLOGIN`. The operator runs import and
  activation with the binary `knowledge_import`, which starts no HTTP server.
