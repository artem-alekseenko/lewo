/**
 * Vocabulary v1 wire types (T039).
 *
 * Mirrors the generated JSON Schema in
 * `specs/018-vocabulary-core/contracts/generated/json-schema/` (TypeSpec source
 * `contracts/v1/models.tsp`). Values typed here are only produced after AJV
 * validation against those schemas in `infrastructure/vocabulary_validate.ts`.
 *
 * Open enums (`LookupOutcome`, `LexicalCategory`, `VocabularyErrorCode`) keep a
 * `string` fallback: clients ignore unknown values (contracts/README.md).
 */

/** Open string type for forward-compatible enum values. */
type OpenString<Known extends string> = Known | (string & {});

export type LanguageTag = string;
export type ConceptId = string;
export type SenseId = string;
export type EntryId = string;
export type OperationId = string;
export type LanguageSetVersion = number;

export type LookupOutcome = OpenString<
  "found" | "partial" | "not_found" | "source_unavailable"
>;

export type SubjectType = "word" | "expression" | "grammar_pattern";

export type LexicalCategory = OpenString<
  | "noun"
  | "verb"
  | "adjective"
  | "adverb"
  | "pronoun"
  | "preposition"
  | "conjunction"
  | "numeral"
  | "interjection"
  | "particle"
  | "other"
>;

export type SenseStatus = "candidate" | "withdrawn";

export type EntryStatus = "ready" | "draft";

/** `Attribution.json`: source attribution shown next to every sense (FR-013). */
export type Attribution = {
  readonly sourceId: string;
  readonly sourceName: string;
  readonly entryUrl: string;
  readonly licenceId: string;
  readonly licenceUrl: string;
  readonly changeNotice: string;
};

/** `SenseView.json`. */
export type SenseView = {
  readonly senseId: SenseId;
  readonly language: LanguageTag;
  readonly displayForm: string;
  readonly status: SenseStatus;
  readonly attribution: readonly Attribution[];
};

/** `Cue.json`: native-language cue that identifies a meaning. */
export type Cue = {
  readonly language: LanguageTag;
  readonly text: string;
};

/** `Meaning.json`. */
export type Meaning = {
  readonly conceptId: ConceptId;
  readonly subjectType: SubjectType;
  readonly lexicalCategory: LexicalCategory;
  readonly typed: SenseView;
  readonly cue: Cue;
  readonly glossEn: string;
  readonly translations: Readonly<Record<LanguageTag, readonly SenseView[]>>;
  readonly preselected: Readonly<Record<LanguageTag, SenseId>>;
  readonly missingLanguages: readonly LanguageTag[];
  readonly supportCount: number;
};

/** `v1/lookup-request.schema.json`. */
export type LookupRequest = {
  readonly language: LanguageTag;
  readonly form: string;
  readonly operationId?: OperationId;
};

/** `v1/lookup-result.schema.json`. */
export type LookupResult = {
  readonly outcome: LookupOutcome;
  readonly meanings: readonly Meaning[];
  readonly languageSetVersion: LanguageSetVersion;
};

/** `v1/create-vocabulary-entry-request.schema.json`. */
export type CreateVocabularyEntryRequest = {
  readonly operationId: OperationId;
  readonly languageSetVersion: LanguageSetVersion;
  readonly typedLanguage: LanguageTag;
  readonly conceptId: ConceptId;
  readonly selections: Readonly<Record<LanguageTag, SenseId>>;
};

/** `v1/vocabulary-entry.schema.json`. */
export type VocabularyEntry = {
  readonly entryId: EntryId;
  readonly conceptId: ConceptId;
  readonly status: EntryStatus;
  readonly languageSetVersion: LanguageSetVersion;
  readonly typedLanguage: LanguageTag;
  readonly selections: Readonly<Record<LanguageTag, SenseView>>;
  readonly missingLanguages: readonly LanguageTag[];
  readonly createdAt: string;
};

/** `v1/vocabulary-entry-detail.schema.json` (FR-019). */
export type VocabularyEntryDetail = VocabularyEntry & {
  readonly glossEn: string;
  readonly lexicalCategory: LexicalCategory;
  readonly subjectType: SubjectType;
  /** Served senses that can complete a missing language of a Draft entry. */
  readonly availableForMissing: Readonly<Record<LanguageTag, readonly SenseView[]>>;
};

/** `v1/vocabulary-entry-list.schema.json`: one page, newest first (FR-007). */
export type VocabularyEntryList = {
  readonly entries: readonly VocabularyEntry[];
  /** Absent on the last page. */
  readonly nextCursor?: string;
};

/** `v1/confirm-vocabulary-sense-request.schema.json`. */
export type ConfirmVocabularySenseRequest = {
  readonly operationId: OperationId;
  readonly language: LanguageTag;
  readonly senseId: SenseId;
};

/** `SourceSummary.json`: an enabled source with its active version (FR-020). */
export type SourceSummary = {
  readonly sourceId: string;
  readonly sourceName: string;
  readonly activeVersionLabel: string;
  readonly activatedAt: string;
  readonly licenceId: string;
  readonly licenceUrl: string;
  readonly changeNotice: string;
};

/** `v1/data-source-list.schema.json`. */
export type DataSourceList = {
  readonly sources: readonly SourceSummary[];
};

export type VocabularyErrorCode = OpenString<
  | "invalid_input"
  | "invalid_cursor"
  | "not_found"
  | "language_not_in_set"
  | "onboarding_incomplete"
  | "operation_conflict"
  | "language_set_changed"
  | "knowledge_changed"
  | "no_translations"
  | "vocabulary_limit_reached"
  | "language_not_missing"
  | "rate_limited"
  | "temporarily_unavailable"
>;

/** `v1/vocabulary-api-error.schema.json` (001/004 error envelope). */
export type VocabularyApiError = {
  readonly code: VocabularyErrorCode;
  readonly messageId: string;
  readonly correlationId: string;
  readonly context?: {
    readonly field?: string;
    readonly maxAllowed?: number;
    readonly retryable?: boolean;
  };
};
