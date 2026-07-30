namespace Lewo.Contracts.AuthenticatedLanguageProfileOnboarding.V1;

/** Current catalogue projection for one selected option, including readable legacy selections. */
model SelectedLanguageOptionView {
  optionId: LanguageOptionId;
  tag: LanguageTag;

  @minLength(4)
  @maxLength(4)
  script?: string;

  @minLength(2)
  @maxLength(3)
  region?: string;

  direction: TextDirection;
  supportStatus: "supported" | "unsupported_for_new_selection";
  displayName: LocalizedCopy;

  @maxLength(128)
  nativeName?: string;
}

/** Canonical product language profile. Target-language ordering has no semantic meaning. */
model LanguageProfileView {
  /**
   * Server-issued pseudonymous partition identifier for this owner.
   * Not ProductUserId and not authorization authority.
   */
  accountBindingId: AccountBindingId;
  languageSetId: LanguageSetId;
  version: uint32;
  acceptedCatalogVersion: uint32;
  nativeLanguage: SelectedLanguageOptionView;
  learningLanguage: SelectedLanguageOptionView;

  @minItems(1)
  @maxItems(5)
  @TypeSpec.JsonSchema.uniqueItems
  targetLanguages: SelectedLanguageOptionView[];

  updatedAt: utcDateTime;
}

/** Request bound to the operation authorization issued with its ScreenDocument. */
model ProfileMutationRequest {
  operationId: OperationId;
  screenDocumentId: ScreenDocumentId;
  onboardingSessionId: OnboardingSessionId;
  correlationId: CorrelationId;

  /** Absent only when the user has no current profile. */
  observedVersion?: uint32;

  nativeLanguageOptionId: LanguageOptionId;
  learningLanguageOptionId: LanguageOptionId;

  @minItems(1)
  @maxItems(5)
  @TypeSpec.JsonSchema.uniqueItems
  targetLanguageOptionIds: LanguageOptionId[];
}

alias ProfileValidationIssueCode =
  | "native_language_required"
  | "learning_language_required"
  | "native_language_is_target"
  | "target_language_required"
  | "target_language_limit_exceeded"
  | "duplicate_target_language"
  | "unsupported_language"
  | "writing_system_required";

model ProfileValidationIssue {
  code: ProfileValidationIssueCode;
  field: FieldPath;
  messageId: MessageId;

  @maxItems(16)
  arguments?: MessageArgument[];
}

model ProfileMutationAccepted {
  kind: "accepted";
  changed: true;
  operationId: OperationId;
  terminalAt: utcDateTime;
  profile: LanguageProfileView;

  /** True only for the first accepted LanguageSet for this ProductUser. */
  createdFirstLanguageSet: boolean;
}

model ProfileMutationUnchanged {
  kind: "unchanged";
  changed: false;
  operationId: OperationId;
  terminalAt: utcDateTime;
  profile: LanguageProfileView;
}

@TypeSpec.JsonSchema.oneOf
union ProfileMutationResult {
  accepted: ProfileMutationAccepted,
  unchanged: ProfileMutationUnchanged,
}
