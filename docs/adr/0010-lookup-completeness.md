# ADR 0010: A Stored Answer Is Complete Only After the Source Was Asked

- **Old path**: `specs/021-lexical-frequency-fixes/adrs/0001-lookup-completeness.md` (ADR 0001 of feature 021)
- **Status**: Accepted by the owner (2026-12-22)
- **Related**: [ADR 0003](0003-storage-first-acquisition-and-provenance.md) section 3;
  020 evidence (`specs/020-lexical-frequency/evidence/pinned-file.md`) finding 4; research of feature 021
  (`specs/021-lexical-frequency-fixes/research.md`) R3

## Requirement

ADR 0003 section 3 step 2 treats the knowledge base as answering a lookup when it has data for every requested language. Meanings
reach the knowledge base by more than one path: an English lookup stores the Serbian, Russian and other forms of its meaning. A
later lookup of such a form then finds one stored meaning that covers all requested languages, and the source is never asked for the
other meanings of the same key. On the pinned file, 69 of 13,922 checks of 020 SC-001 failed only for this reason. The accepted
020 specification says that search returns every word under one search key.

## Decision

1. **Amendment of ADR 0003 section 3 step 2.** The knowledge base answers a lookup without a source call only if, for every
   requested language, each enabled source that supports the typed language has an L1 lookup record at its active version for the
   typed language and key that includes that language. Stored data alone no longer decides.
2. **What is asked.** Step 3 asks each such source for the requested languages that have no such record, whether or not stored
   meanings cover them. Results are combined and stored as before (sections 4 to 6).
3. **Once per version.** The L1 record of the call makes the next lookup of the key storage-only until retention removes it
   (section 7) or a new source version is activated.
4. **Failure.** If the call fails or the quota guard refuses it, stored meanings are returned and no record is written, as today.
5. Everything else in ADR 0003 stays.

## Consequences

- Every word a learner types costs one more L0 read per active version, measured within 020 SC-004 limits (spec SC-005).
- More meanings can be returned for one key, within the existing limit of 20.
- A paid source in the future would be called once per key and version even when stored data cover it. Its quota guard still applies.

## Rejected alternatives

- **Compare stored meanings with L0 on every lookup.** A source-specific read on every lookup; the L1 record already says whether a
  source was asked.
- **Store all meanings of every translated form during the English lookup.** Many writes for forms nobody looks up.
- **Leave as is.** Contradicts the accepted 020 requirement that search returns every word under one key.
