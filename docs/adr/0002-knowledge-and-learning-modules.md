# ADR 0002: Knowledge and Learning Modules

- **Status**: Accepted (2026-12-20)
- **Date**: 2026-12-19
- **Decision owners**: Product owner; backend and product architecture
- **Related**: Constitution 2.0.0 Principles I, V, IX, XII, XIV, XV;
  [ADR 0001](0001-vocabulary-domain-model.md);
  [ADR 0005](0005-modular-monolith-boundaries.md) (formerly
  `specs/001-language-profile-onboarding/adrs/0001-modular-monolith-boundaries.md`);
  `specs/001-language-profile-onboarding/adrs/0002-postgresql-identity-profile-and-idempotency.md`

## Context and evidence

The backend is a Rust modular monolith. Each domain module is a Cargo crate with
`domain`, `application`, `infrastructure` and `interface` layers and owns one PostgreSQL
schema and database role (`backend/migrations/<schema>/`, `deploy/postgres/`).
Architecture tests enforce the boundaries (`backend/crates/lewo_tests/tests/architecture_*.rs`).
Production is a single VPS with one application container, PostgreSQL and an
OpenTelemetry collector. There is no Redis, queue or object store.

Constitution 2.0.0 separates the shared knowledge base from user-owned learning state.
User deletion must not delete shared knowledge (Principle I). The owner decided that no
cache layer beyond PostgreSQL is needed now (D5).

## Decision

1. **New module `knowledge`** owns, in schema `knowledge`:
   - `Lexeme`, `Sense`, `Concept`, usage examples and their candidate or canonical status;
   - provenance records;
   - from feature 020, the record of external provider requests used for storage-first
     lookup (Principle XV).

   Its public interface:
   - looks up knowledge by language and written form;
   - returns `Sense`s of a `Concept`;
   - records user-entered candidates;
   - deletes or anonymizes everything a given user contributed.
2. **New module `learning`** owns `LearningUnit` and, from feature 019, `Review`,
   `Probe`, `SkillState` and `ReviewSchedule`, in schema `learning`.
   - It references knowledge only by opaque `ConceptId` and `SenseId` values obtained
     through the `knowledge` interface.
   - It has no cross-schema foreign keys and no reads of `knowledge` tables.
   - It reads the user's `LanguageSet` version through the `language_profile`
     interface.
3. **Deletion.** When an account is deleted:
   - `learning` deletes every row owned by the user;
   - `knowledge` deletes the user's unpromoted candidates;
   - promoted knowledge keeps no user reference, so nothing in it changes.

   Both steps follow the deletion windows of specification 001 CL-001 until
   specification 005 replaces them.
4. **Persistence.** PostgreSQL only.
   - Lexeme lookup uses a B-tree index on (language tag, normalized form).
   - Fuzzy and full-text search, Redis and vector stores are out of scope. Adding them
     requires measured latency or load evidence under Principle XIV.
5. **Patterns reused from existing modules.** Client-generated operation identifiers
   with idempotent mutations, an audit record per mutation, an outbox for cross-module
   events, and per-schema database roles with grant scripts. Each new HTTP surface has
   its TypeSpec contract in the feature that introduces it.

## Consequences

- Two new crates, two schemas, two database roles, migrations and grant scripts.
  Architecture tests are extended to cover the new crates.
- `learning` must tolerate a referenced candidate being removed: the affected language
  of the `LearningUnit` returns to `Draft`.
- Retention periods for provider responses and candidates are still undecided. They
  are fixed by the storage-first ADR before feature 020 (decision D4).

## Rejected alternatives

- **One `vocabulary` module that owns both knowledge and learning state.** This mixes
  shared and personal data in one owner and makes per-user deletion and later sharing
  (Principle XVI) harder to verify.
- **Extend `language_profile`.** That module owns profile configuration. Vocabulary has
  a different lifecycle, growth rate and deletion rule.
- **Redis cache in front of PostgreSQL now.** No measured need yet (D5, Principle XIV).
