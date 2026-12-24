namespace Lewo.Contracts.Vocabulary.V1;

/** Source attribution shown next to every sense (FR-013). */
model Attribution {
  sourceId: SourceId;
  sourceName: string;
  entryUrl: url;
  licenceId: LicenceId;
  licenceUrl: url;
  changeNotice: string;
}

model SenseView {
  senseId: SenseId;
  language: LanguageTag;
  displayForm: string;
  status: SenseStatus;
  attribution: Attribution[];
}

/** Native-language cue that identifies a meaning. */
model Cue {
  language: LanguageTag;
  text: string;
}

model Meaning {
  conceptId: ConceptId;
  subjectType: SubjectType;
  lexicalCategory: LexicalCategory;
  typed: SenseView;
  cue: Cue;
  glossEn: GlossEn;
  translations: Record<SenseView[]>;
  preselected: Record<SenseId>;
  missingLanguages: LanguageTag[];
  supportCount: uint32;
}

/** Lookup is POST so typed text stays out of URLs; it counts as a read (CL-002). */
model LookupRequest {
  language: LanguageTag;
  form: TypedForm;
  operationId?: OperationId;
}

model LookupResult {
  outcome: LookupOutcome;
  @maxItems(60)
  meanings: Meaning[];
  languageSetVersion: LanguageSetVersion;
}

model CreateVocabularyEntryRequest {
  operationId: OperationId;
  languageSetVersion: LanguageSetVersion;
  typedLanguage: LanguageTag;
  conceptId: ConceptId;

  /** At most one sense per language of the set (2–7 languages). */
  @TypeSpec.JsonSchema.maxProperties(7)
  selections: Record<SenseId>;
}

model VocabularyEntry {
  entryId: EntryId;
  conceptId: ConceptId;
  status: EntryStatus;
  languageSetVersion: LanguageSetVersion;
  typedLanguage: LanguageTag;
  selections: Record<SenseView>;
  missingLanguages: LanguageTag[];

  /** Server time. */
  createdAt: utcDateTime;
}

/** Entry detail with senses that can complete a Draft entry (FR-019). */
model VocabularyEntryDetail {
  ...VocabularyEntry;
  glossEn: GlossEn;
  lexicalCategory: LexicalCategory;
  subjectType: SubjectType;
  availableForMissing: Record<SenseView[]>;
}

model VocabularyEntryList {
  @maxItems(50)
  entries: VocabularyEntry[];

  nextCursor?: Cursor;
}

model ConfirmVocabularySenseRequest {
  operationId: OperationId;
  language: LanguageTag;
  senseId: SenseId;
}

model SourceSummary {
  sourceId: SourceId;
  sourceName: string;
  activeVersionLabel: string;
  activatedAt: utcDateTime;
  licenceId: LicenceId;
  licenceUrl: url;
  changeNotice: string;
}

model DataSourceList {
  sources: SourceSummary[];
}
