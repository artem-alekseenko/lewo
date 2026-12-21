namespace Lewo.Contracts.Vocabulary.V1;

/** Syntactically bounded tag; membership in the current LanguageSet is an application invariant. */
@minLength(2)
@maxLength(35)
scalar LanguageTag extends string;

/** Client-generated idempotency key for one vocabulary operation attempt. */
@format("uuid")
scalar OperationId extends string;

@format("uuid")
scalar ConceptId extends string;

@format("uuid")
scalar SenseId extends string;

@format("uuid")
scalar EntryId extends string;

/** LanguageSet version the client observed (001 language profile). */
scalar LanguageSetVersion extends uint32;

/** Typed form; 1–100 Unicode scalars after NFC (FR-001). */
@minLength(1)
@maxLength(100)
scalar TypedForm extends string;

/** English gloss of a sense; at most 1,000 characters (data-model Sense.gloss). */
@maxLength(1000)
scalar GlossEn extends string;

/** Opaque server-issued pagination cursor. */
@minLength(1)
@maxLength(512)
scalar Cursor extends string;

@minLength(1)
@maxLength(128)
scalar SourceId extends string;

/** SPDX licence identifier. */
@minLength(1)
@maxLength(64)
scalar LicenceId extends string;

/** Lookup outcome; open enum, clients ignore unknown values. */
union LookupOutcome {
  "found",
  "partial",
  "not_found",
  "source_unavailable",
  string,
}

/** Closed, versioned lexical category list; open enum on the wire. */
union LexicalCategory {
  "noun",
  "verb",
  "adjective",
  "adverb",
  "pronoun",
  "preposition",
  "conjunction",
  "numeral",
  "interjection",
  "particle",
  "other",
  string,
}

enum SubjectType {
  word,
  expression,
  grammar_pattern,
}

enum SenseStatus {
  candidate,
  withdrawn,
}

enum EntryStatus {
  ready,
  draft,
}
