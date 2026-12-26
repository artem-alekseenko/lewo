# ADR 0004: First Dictionary Source

- **Status**: Accepted (2026-12-20)
- **Amended by**: [ADR 0001 of feature 030](https://github.com/artem-alekseenko/lewo/blob/before-031-baseline/specs/030-three-language-catalogue/adrs/0001-three-language-catalogue.md) amends the language list (catalogue version 2: `en`, `ru`, `sr`)
- **Date**: 2026-12-20
- **Decision owners**: Product owner; backend and product architecture
- **Related**: Constitution 2.0.0 Principles I, IX, XIII, XIV, XV;
  [ADR 0001](0001-vocabulary-domain-model.md); [ADR 0003](0003-storage-first-acquisition-and-provenance.md);
  `docs/product-gap-analysis.md` decisions D7, D8 and item 4.4;
  `backend/bootstrap/language-catalogue/v1.json`

## Context and evidence

Feature 018 needs a free, non-AI source of meanings and translations (D8). The source
must cover every catalogue language. Catalogue v1 has 14 options for 9 languages: `ar`,
`en`, `fr`, `he`, `it`, `pt-BR`, `pt-PT`, `ru`, `sr` (`sr-Cyrl`, `sr-Latn`), and `zh`
(`zh-Hans`, `zh-Hant`). Its licence must permit storage (Principle XV, ADR 0003 section 1).
Adding an external provider requires an ADR (Principle XIV).

Facts checked on 2026-12-20:

- **Wiktionary** text is dual-licensed under CC BY-SA 4.0 and GFDL
  (`en.wiktionary.org/wiki/Wiktionary:Copyrights`).
- **Wiktextract** (kaikki.org) publishes machine-readable English Wiktionary under the
  same licences. Its code is MIT-licensed. The raw English-edition file
  `raw-wiktextract-data.jsonl.gz` is 2.9 GB compressed and 24.8 GB uncompressed. The
  current file is from the 2026-10-01 dump. It is refreshed about weekly.
- English-edition sense counts: Italian 720k, Portuguese 528k, Russian 493k, French 461k,
  Chinese 393k, Arabic 257k, Serbo-Croatian 92k, Hebrew 24k. Translation tables on
  English entries carry a free-text `sense` gloss per translation group.
- **Wikidata Lexemes** are CC0. A `Sense` can link to a Wikidata item through P5137
  ("item for this sense"), which fits `Concept` directly. Coverage is uneven: the last
  published count (2020) was 234k lexemes in total, with Russian largest at about 101k.
  Sense-to-item links numbered about 26k.
- **Yandex Dictionary API** is free with an API key. Its terms forbid saving the data
  except for temporary caching. They require the line "Powered by Yandex.Dictionary"
  next to every result.
- **FreeDictionaryAPI.com** serves Wiktionary data parsed with Wiktextract, under
  CC BY-SA 4.0. It includes translations and is free without a key, at 1,000 requests
  per hour per IP. It asks for visible attribution to the service. It publishes no
  separate terms page.
- **dictionaryapi.dev** is English only and has no translations. Its data licence is
  not stated, and the repository is tagged as a Google Dictionary scraper.
- **Glosbe** closed its public API "until further notice" after a DDoS attack.
- **Microsoft Translator** dictionary lookup is free up to 2 million characters a month
  (F0). Results are machine-learned: confidence is the "probability in the training
  data". It pivots through English and lacks `sr-Cyrl`, `pt-PT` and `zh-Hant`.
  Microsoft states that it does not store submitted text.

## Options

### A. English Wiktionary through Wiktextract, imported locally (recommended)

- **Licence**: CC BY-SA 4.0. The obligations are listed below.
- **Coverage**: all 9 languages. The English translation tables also cover Hebrew and
  Serbo-Croatian, which have few senses of their own in the English edition.
- **Cost**: free. Each source update costs a one-time import: download about 3 GB and
  filter to catalogue languages outside the request path.
- **How it is obtained**: an operator imports a pinned file into L0 (ADR 0003). There
  are no calls at request time.
- **Privacy**: typed words never leave LEWO servers.
- **Model fit**: one English sense that has a translation table becomes one `Concept`.
  - Its English gloss and the translations under that gloss become `Sense`s of their
    languages.
  - A non-English word is found through the reverse index of those tables. Its own
    entry and glosses come from its language section.
  - Pivoting through English loses meanings that English does not separate. ADR 0001
    accepts this ("partial or directional equivalence ... separate `Concept`s").
- **Known risks** (to be measured in the plan, not assumed):
  - Mapping the dictionary's language variants to catalogue tags: Portuguese regional
    labels, Serbo-Croatian Cyrillic and Latin forms, Chinese simplified and traditional
    forms.
  - Some translation groups have no `sense` gloss.
  - The size of the filtered L0 snapshot is not yet known.

### B. Wikidata Lexemes, imported locally

- **Licence**: CC0. There are no attribution or share-alike obligations.
- **Coverage**: too sparse for 018. Many catalogue languages have few lexemes, and few
  senses link to items. Many look-ups would find nothing, or find meanings without
  translations.
- **Cost, access, privacy**: the same as A. The dump is smaller.
- **Model fit**: the best of the three, because P5137 is a ready `Concept` link.
- **Verdict**: not enough alone. It is a good second source later. Its CC0 records can
  sit next to CC BY-SA records because ADR 0003 keeps provenance per record.

### C. Online APIs

- **Yandex Dictionary**: rejected. Its terms forbid storage, so ADR 0003 classifies it
  as `transient` and Storage First cannot use it.
- **dictionaryapi.dev**: rejected. The data licence is unknown and the data is English only.
- **Glosbe**: rejected. There is no public API.
- **Microsoft Translator**: deferred. The owner classified it as AI (`machine_learned`).
  It may join with the first AI feature under Principle VII and decision D2.
- **FreeDictionaryAPI.com**: deferred. Its data and licence equal option A, so it adds
  little beyond freshness. It would also send typed words to a third party. It is a
  candidate for the follow-up feature that adds online sources through the ADR 0003
  mechanism.

## Decision

Use option A. The first `KnowledgeSource` adapter reads a locally imported, pinned
English-Wiktionary Wiktextract snapshot. It is registered as source
`wiktionary-en-wiktextract`, licence `CC-BY-SA-4.0`, storage permission `store`.
Its records enter the knowledge base as `candidate` records visible to all users
(ADR 0003 section 5). An operator imports a new snapshot by command when needed.
Weekly upstream updates are not followed automatically.

### Licence obligations under option A

1. **Attribution.** Every screen and API response that shows dictionary-derived text
   carries the source, a link to the entry page and a link to the licence. The HTTP
   contract carries these fields, so native clients can show them (Principle XIII).
   An "About the data" page lists sources and versions.
2. **Indication of changes.** Attribution states that the text was extracted and
   normalized from Wiktionary.
3. **ShareAlike.** Showing the text to users is "sharing" under CC BY-SA 4.0.
   Dictionary-derived records (glosses and translations), and any adaptation of them, are
   offered to users under CC BY-SA 4.0. LEWO code, the UI, learning data and other sources'
   records are separate works and are not affected. Provenance per record keeps them apart.
4. **No additional restrictions.** The terms of service must not forbid users from reusing
   dictionary-derived text under its licence.
5. **GFDL** is not used. Only CC BY-SA 4.0 is relied on.

## Owner decisions (2026-12-20)

- Option A is the only source in feature 018. It is used together with the generic
  provider mechanism of ADR 0003.
- The licence obligations above are accepted as written.
- Records enter the knowledge base as `candidate`, visible to all users (ADR 0003
  section 5), not as `canonical`.
- Microsoft Translator is AI and is deferred to the AI stage.
- Results from several sources are combined by deterministic code. An LLM judge may
  come later.

## Consequences

- An import tool and L0 tables are added to the `knowledge` module. The import runs
  as an operator command in the application image, not in the request path. Its run time
  and the size of the filtered data are measured in the 018 plan.
- No new production dependency at request time and no outgoing HTTP for lookups.
- The privacy notice gains a short section on dictionary lookups and the L1 record.
  It does not need the AI changes required by D2.
- Licence attribution becomes a contract field and a UI requirement for every client.
