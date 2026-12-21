# ADR 0001: Vocabulary Domain Model

- **Status**: Accepted (2026-12-20)
- **Date**: 2026-12-19
- **Decision owners**: Product owner; backend and product architecture
- **Related**: Constitution 2.0.0 Principles I, VI, VII, IX, XV;
  `docs/product-gap-analysis.md` decisions D1, D4, D7;
  `specs/001-language-profile-onboarding` DM-011

## Context and evidence

LEWO has identity, account policy, a versioned `LanguageSet` per user and onboarding.
No vocabulary, meaning, translation, example or review model exists in code, contracts
or migrations (verified on `b32b35d`). Constitution 2.0.0 names the canonical concepts
`Lexeme`, `Sense`, `Concept` and `LearningUnit`, places linguistic knowledge in a
shared knowledge base and places learning state with the user.

The owner decided that knowledge obtained for one user is reused by every user who
needs the same meaning (D7). Translation between languages is rarely exact, and the
same written form can carry unrelated meanings. The model must make a chosen meaning
explicit before anything is learned.

## Decision

1. **`Lexeme`** is a dictionary unit of one language. Its identity is the tuple
   (language tag, NFC-normalized written form, subject type, lexical category).
   - Language tag: the BCP 47 language, script and region subtags of a catalogue
     language option. Validation uses the `language_profile` public interface.
   - Subject type: `word`, `expression` or `grammar_pattern`.
   - Lexical category: part of speech for words (`verb`, `noun`, …). Expressions and
     grammar patterns have none.
   - Case folding and other normalization beyond NFC are language-specific rules with
     an explicit rule version.
2. **`Concept`** is a language-independent meaning. It has an opaque identifier and no
   text of its own. Its meaning is carried by the `Sense`s that refer to it.
3. **`Sense`** is one meaning of one `Lexeme` and refers to exactly one `Concept`. It
   carries the language-specific definition, usage notes and register. Two `Sense`s of
   different languages that refer to the same `Concept` are translations of each other.
   A `Lexeme` may have many `Sense`s. A `Concept` has at most one canonical `Sense` per
   `Lexeme`.
4. **Usage example** is a sentence in one language. It is linked to the `Sense` it
   illustrates and to the written form that occurs in it.
5. **`LearningUnit`** belongs to one user. It refers to one `Concept` and to the
   `LanguageSet` version current when it was created (DM-011). For each language of
   that set it selects one `Sense` of the `Concept`. Status:
   - `Draft` while any language lacks a selected `Sense`;
   - `Ready` when every language has one.
   Review state (`Review`, `Probe`, `SkillState`, `ReviewSchedule`) attaches to the
   `LearningUnit` and is defined by a later ADR.
6. **Knowledge status.** Every `Lexeme`, `Sense`, `Concept` link and example is either
   a `candidate` or `canonical`, with provenance as required by Principle XV.
   - Only canonical knowledge is served to users other than its originator.
   - Promotion to canonical follows the staged decisions of Principle VII or an
     approved deterministic or dictionary check.
7. **User-entered knowledge.** A word and translation typed by a user (feature 018,
   no AI) becomes a candidate with source `user`. It is visible only to that user until
   promoted. Promotion removes the link to the contributing user, so canonical
   knowledge holds no personal data (Principle I).

## Consequences

- Translation equivalence is modelled as shared `Concept` membership. Partial or
  directional equivalence (one English sense covering two Russian senses) is expressed
  by separate `Concept`s. A richer relation model is deferred until evidence shows the
  need.
- A user can study a `Draft` `LearningUnit` only in the languages that already have a
  `Sense`. The review rules for `Draft` units belong to the review ADR.
- Homographs with different lexical categories are different `Lexeme`s. Homographs
  within one category are separated by `Sense`.
- The first features need no AI provider. Feature 018 can create candidates manually
  and exercise the model.

## Rejected alternatives

- **Keep `WrittenTerm` / `Meaning` / `Representation`.** Rejected by owner decision D1.
- **Per-user copies of linguistic data.** This repeats paid provider calls for every
  user and contradicts D7 and Principle XV.
- **Translations as direct `Sense`–`Sense` links without `Concept`.** This needs n²
  links across languages and gives no stable anchor for a multilingual `LearningUnit`.
