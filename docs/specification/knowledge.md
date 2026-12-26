# Knowledge

Prefix `KNO`. This module describes the shared dictionary knowledge: its model, the sources that supply it, the free-quota guard,
the order in which a lookup uses storage and sources, combining, provenance, the storage layers with their retention, the import,
activation and statistics of dictionary versions, and the frequency data with the processing queue and the meaning ranks. Coverage:
[`018.md`](../../specs/031-current-state-baseline/coverage/018.md) (the rows on these subjects and the ADR of 018),
[`020.md`](../../specs/031-current-state-baseline/coverage/020.md) (all rows and the ADR of 020),
[`021.md`](../../specs/031-current-state-baseline/coverage/021.md) (all rows and the ADR of 021),
[`022.md`](../../specs/031-current-state-baseline/coverage/022.md),
[`023.md`](../../specs/031-current-state-baseline/coverage/023.md),
[`024.md`](../../specs/031-current-state-baseline/coverage/024.md),
[`029.md`](../../specs/031-current-state-baseline/coverage/029.md) and
[`030.md`](../../specs/031-current-state-baseline/coverage/030.md) (the rows on the dictionary languages, the import and activation).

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

## Import

The operator steps of import, activation and ranking are in the
[knowledge import runbook](../../deploy/ansible/knowledge-import-runbook.md); this part states only the rules.

- **KNO-023**: The operator imports a compressed Wiktextract snapshot of the English Wiktionary as a new version of
  `wiktionary-en-wiktextract` with `knowledge_import`, giving a version label and the SHA-256 of the compressed file. The label has 1 to
  128 characters without a control character and is unique per source. The import is one transaction of `lewo_knowledge_import`: it
  creates the version as `imported`, inserts the rows in batches of 10,000 and commits only when the digest of the read file equals the
  given one. A digest mismatch, a malformed line or a storage error rolls back and leaves no version. Rows are only inserted, never
  updated. After the commit an audit record holds identifiers, the digest and the counts, never dictionary text.
- **KNO-024**: The rows follow the mapping rule `wiktextract-mapping/6`, the only rule in the code, which the provenance of every stored
  record names. Only lines of English entries with a word and a part of speech are read. Each English sense with a valid gloss becomes an
  entry sense whose concept key is made of the normalized headword, the lexical category and the gloss; the key depends on no
  translation and no variant label. A translation into a catalogue language becomes a translation row of a concept: with a sense label
  it belongs to the concept keyed by that label, and an entry sense with the label as gloss is added when no English sense has that key;
  without a sense label it is attached only when the entry has exactly one sense. Rows equal in meaning, language and match key are
  stored once, and a translation row holds its search key where it differs from the match key (KNO-003). The links of a sense to its
  base word, to the full word of a short form and to a spelling target are part of the rule. Every dropped item increments exactly one
  counter of the import report.
- **KNO-025**: Source language codes map to catalogue tags by a fixed table: `en` to `en`, `ru` to `ru` and Serbo-Croatian `sh` to
  `sr-Cyrl` or `sr-Latn`. Every other code is dropped and counted as `unmapped_code`. `sr` has no rows of its own. Every tag in which
  the import stores a row is therefore an option of the embedded catalogue (LPR-001), and the import of the repository fixture stores
  rows in each of `en`, `ru`, `sr-Cyrl` and `sr-Latn`.
- **KNO-026**: Only ekavian Serbian forms are kept. A Serbo-Croatian form labelled `Ijekavian`, `Ikavian`, `Kajkavian` or `Chakavian`,
  or labelled `Croatia`, `Croatian`, `Bosnia`, `Bosnian`, `Montenegro` or `Montenegrin` without `Ekavian`, `Serbia` or `Serbian`, is
  dropped as `sr_out_of_scope_label`. A form with a tag outside the script, Serbian, region and grammatical labels, with both a Cyrillic
  and a Latin script tag, or without a script tag and without a script its letters show, is dropped as `unmapped_variant`. `Cyrillic`
  selects `sr-Cyrl`; `Latin` and `Roman` select `sr-Latn`. A kept form stores its script tags and then its labels `Ekavian`, `Serbia`
  and `Serbian` in `variant_tags`. Duplicate rows of one meaning, language and match key are stored once with the union of these labels,
  within one line and across lines.
- **KNO-027**: A kept Serbian form is dropped as `sr_ekavian_pair` when one of its ekavian counterparts, compared by search key in Latin
  letters, is listed for the same meaning in either script; forms of other meanings never decide. Pairs are decided over all lines of
  the snapshot before derived rows are made. Where a meaning keeps a Cyrillic form and no Latin form, each Cyrillic row is followed by a
  derived `sr-Latn` row with the rule `sr-cyrl-latn/1` and the Cyrillic display form, counted as `sr_derived_latin`. A dropped form and
  a form with a letter outside the Serbian alphabet give no derived row.

## Activation

- **KNO-028**: The operator activates an `imported` version by its label with `knowledge_import`. Activation is one transaction under
  the advisory lock `knowledge.activation`, held exclusively; lookup writes hold it shared. It locks the version and refuses one that is
  not `imported`. Before any change it checks with `has_table_privilege` that the current role holds `MAINTAIN` on
  `knowledge.l0_entry_senses` and `knowledge.l0_translations`; without it activation stops with the error that the role lacks
  `MAINTAIN` on the L0 sense or translation table, nothing changes and the version stays `imported`. It then runs `ANALYZE` on both
  tables before revalidation (KNO-020), so an activation directly after an import plans on current statistics. After the commit an
  audit record names the activated version and the superseded one with its deletion deadline.
- **KNO-029**: A stored form whose language has no normalization profile, such as a form of a language that the catalogue no longer
  holds, does not stop an activation. It gets no search key; the new version confirms none of its senses, so they are withdrawn
  (KNO-020), and a later activation deletes the form once no learning unit refers to its senses (KNO-021).

## Statistics and storage of builds

- **KNO-030**: An import that holds entry senses with a spelling candidate refreshes the planner statistics of both L0 tables once,
  inside the import transaction, after every other row is stored and before the first check of a spelling target; `ANALYZE` also
  samples the uncommitted rows of that transaction. It checks `MAINTAIN` first, like activation: without it the import stops with the
  same error and leaves no version. The refresh changes no stored row, link or counter.
- **KNO-031**: Only `lewo_knowledge_import` holds `MAINTAIN` on `knowledge.l0_entry_senses` and `knowledge.l0_translations` and
  `TRUNCATE` on `knowledge.queue_units`. The runtime role `lewo_knowledge` holds neither, so its `ANALYZE` gathers no statistics and its
  `TRUNCATE` is refused.
- **KNO-032**: The coverage report compares the keys of the queue units, which are in the collation `C`, with the L0 keys in the
  collation of the L0 column, so it reads L0 through `l0_entry_senses_lookup_idx`. Both collations are deterministic, so the counts do
  not depend on it.
- **KNO-033**: A ranking build (`rank`) is one transaction under the advisory lock `knowledge.frequency`, which a frequency import also
  takes, so the two never run at once; activation does not take it. Holding the lock, the build reads the active dictionary version and
  stops when a frequency source is not loaded. Before it writes units it empties `knowledge.queue_units` with `TRUNCATE`, deletes the
  builds of other versions and replaces the build of its own version, so the queue table keeps the size of one build. A failed build
  rolls back and the previous units stay. A build records the dictionary version, both source digests and the rule versions, and the
  queue and the coverage report read it only while all of them are current.

## Languages of the dictionary

- **KNO-034**: The declared languages of `wiktionary-en-wiktextract` are the tags of the embedded catalogue, passed in by the
  composition. `knowledge` keeps no list of its own and stores none: `knowledge.source_declarations` has no language column. A lookup
  asks a source only for these tags. The coverage report uses the declared tags without `en` and without a tag that has a script
  variant in the list, today `ru`, `sr-Cyrl` and `sr-Latn`. Tests compare the embedded catalogue with the normalization profiles and with
  the tags an import stores, and fail for an option without its rules.
- **KNO-035**: The read-only statement `deploy/scripts/language-leftovers.sql` takes no parameter and names no language. It returns
  seven rows, one count per kind, of rows outside the active catalogue: language sets whose native or learning option is outside it,
  target rows, learning units by typed language, selections by language, lexemes by language, lookup records by typed or requested
  language, and translation rows of the active dictionary version. It returns no identifier of an account, a word or a form.

## Search keys of stored rows

- **KNO-036**: Every lexeme stores its search key (KNO-003), and an L0 translation row stores it where it differs from the match key;
  both columns are indexed. The search key is not part of the identity of a lexeme (KNO-002): forms with equal search keys and
  different normalized forms stay separate lexemes, and a lookup of that key returns each of them. An activation gives every lexeme
  whose stored search key is missing or differs from the key of the current rule the current key and changes no identifier and no
  provenance entry. No import or activation merges two lexemes or two senses.

## Frequency sources

The operator steps of `frequency`, `rank`, `queue` and `coverage` are in sections 6.2 to 6.5 of the
[knowledge import runbook](../../deploy/ansible/knowledge-import-runbook.md).

- **KNO-037**: The frequency sources are `wordfreq-en` (Wordfreq 3.1.1, English list `large`, `CC-BY-SA-4.0`) and `wordnet-3`
  (WordNet 3.0 sense counts and definitions, `LicenseRef-WordNet-3.0`). They are not knowledge sources: they are not reached through
  `KnowledgeSource`, supply no meaning or translation and confirm no record. Their rows are kept in `knowledge.frequency_sources`,
  `knowledge.form_frequencies` and `knowledge.sense_counts`, keyed by English search key, and only the current file of each source is
  kept. Frequency data, builds and ranks change no lexeme, concept, sense, provenance entry, support count or status. A WordNet count is
  an observation of that source for one English word; it is never stored or shown as the frequency of a translation or of another
  language.
- **KNO-038**: The operator loads a source with the command `frequency` of `knowledge_import`, giving the source, the original
  compressed file (`large_en.msgpack.gz` or `WNdb-3.0.tar.gz`), its SHA-256 and a version label. The import is one transaction of
  `lewo_knowledge_import` under the advisory lock `knowledge.frequency` (KNO-033). It reads the whole file and computes the digest over
  the compressed bytes. A digest unlike the given one, a malformed record, a string over 64 KiB, an archive member over 64 MiB or a
  record of the other source's kind stops it and leaves the stored rows unchanged. When the given digest equals the stored digest of
  the source, nothing changes and the command prints `unchanged`. Otherwise the source row and all its rows are replaced and every
  build is deleted in the same transaction. A form without an English search key is skipped and counted, and a Wordfreq key listed
  twice keeps the higher value. The application downloads nothing. One audit line names the source, the version label, the digest,
  the counts and the duration.

## Queue

- **KNO-039**: The command `rank` builds the queue of the active dictionary version (KNO-033). The queue holds one unit per English
  search key that Wordfreq lists or that is the key of an English headword of that version; meanings and translations, present or
  missing, never remove a unit. A form folds into a lemma only when it has dictionary senses, all of them are inflections of one and the
  same base word, the English search key of that base word is another unit and that unit does not fold itself; units whose base words
  form a cycle stay units. The form value of a unit is its Wordfreq value. The lemma value of a positioned unit is the Zipf value,
  rounded to hundredths, of the sum of the linear frequencies of the unit and its folded forms that Wordfreq lists; Zipf values are
  never added. These rules have the version `frequency-queue/1`.
- **KNO-040**: Positioned units are numbered from 1 by lemma value descending, then by search key in byte order. A missing value is
  unknown: it is stored as absent and never as zero, units without a lemma value come after all others, and `queue` prints it as
  `unknown`. A folded unit has no position and names the lemma it is folded into. The same dictionary version, source files and rule
  versions give byte-equal units and meaning ranks.

## Meaning ranks

- **KNO-041**: A WordNet sense is linked to a dictionary meaning only by the rule `wordnet-link/1`, which compares the senses and the
  English meanings of one English search key and one part of speech. A sense and a meaning are linked when they share at least two
  stems, their Jaccard index is at least 0.4, each is the single best match of the other and the second-best meaning of the sense has
  at most half the index; one meaning on each side is no reason to link. Everything else stays unresolved, and no person and no AI
  decides it. The linked prefix of a word is its counted senses by count descending over all parts of speech, taken from the top while
  each sense is linked and its count differs from the next count. A sense without a count is unknown and never ranked.
- **KNO-042**: A build stores one row in `knowledge.meaning_ranks` per linked and counted sense: the concept key of the meaning, the
  English search key, the WordNet sense key, the count and, inside the linked prefix, the place in it. The concept key holds the
  English normalized form, the category and the gloss (KNO-024), so a row belongs to exactly one English word and meaning. A link to a
  meaning without a concept key counts as unresolved.
- **KNO-043**: Lookup uses the ranks. It orders meanings by the number of missing requested languages, then a native-language
  translation first, then, for a word typed in `en` while a current build exists (KNO-044), the meanings in the linked prefix of the
  shown word by rank, then by support count and source order. Only ranks whose English search key is the key of the form whose meanings
  are shown, the typed word or the base word looked up, and only concepts of `wiktionary-en-wiktextract` count. Without a current build,
  for a word typed in another language and for a word without a linked prefix the result is byte-equal to the result without frequency
  data. Lookup reads the build and `knowledge.meaning_ranks`, never the queue units, and takes no frequency lock. The runtime role
  `lewo_knowledge` only reads the frequency sources, builds and ranks.

## Currency and reports

- **KNO-044**: A build is current while its dictionary version is active, both its digests equal the stored files and its rule versions
  equal those of the running code: `lexeme-normalization/2`, `frequency-queue/1` and `wordnet-link/1`. One query decides it and names the
  first failed condition: `no build`, `dictionary version changed`, `source changed` or `rule changed`. Without a current build `queue`
  and `coverage` exit with code 2 and print the reason, and lookup orders meanings without ranks.
- **KNO-045**: `queue --limit N` prints the first N positioned units of the current build as TSV lines of position, key, display form,
  lemma value and form value. `coverage --top` takes one or more numbers N and prints, for the first N positioned units, each metric as
  numerator and denominator: words in the dictionary, words with a translated meaning, meanings without and with a translation, filled
  cells, fully translated meanings, meanings and words per report language (KNO-034), and meanings with a rank; then the number of
  cells filled only by derived `sr-Latn` rows and the list of Serbian forms with `je` that no label or pair confirms. The report states
  that it measures the completeness of the meanings the dictionary lists and not missing meanings or correctness.
- **KNO-046**: `queue` and `coverage` take the lock `knowledge.frequency` shared, in a read-only transaction, before their first read.
  They therefore wait for a running import or build and then report the build it wrote; they do not wait for each other.
- **KNO-047**: "About the data" lists, after the enabled dictionary sources, every loaded frequency source in source id order with its
  version label, licence, licence URL and change notice; its import time stands for the activation time.

## Memory of the build

- **KNO-048**: A build reads the Wordfreq rows at once and the English headwords in pages of at most 50,000 whole keys in byte order,
  and keeps a display form only where it differs from its key. It writes the build row and the units first and releases the Wordfreq
  rows and headwords; it then reads the English meanings of the keys with WordNet senses in pages of at most 1,000 whole keys and
  computes and stores their ranks page by page. Both page sizes are non-zero by type, the ordering takes the unit facts by value and
  moves each key into its unit, and the stored rows do not depend on either page size.
- **KNO-049**: The present memory limit of `rank` is 600 MB of peak resident memory on the pinned dictionary file. The owner set it on
  2026-12-23 in place of the 400 MB target of features 023 and 024, after the build of 024 measured 557 MB; a further cut, by a compact
  form of the keys or by ordering inside PostgreSQL, was deferred until the data grow. The runbook asks for 800 MB free on the host
  before `rank`.
