namespace Lewo.Contracts.AuthenticatedLanguageProfileOnboarding.V1;

alias ScreenActionType =
  | "advance"
  | "go_back"
  | "confirm_role"
  | "submit_language_profile"
  | "exit_onboarding";

alias ScreenComponentType =
  | "role_explanation"
  | "language_role_selector"
  | "compact_language_profile_selector"
  | "guided_language_profile_selection_fallback"
  | "language_profile_confirmation"
  | "language_profile_submission"
  | "text_notice_fallback"
  | "native_language_selector_fallback"
  | "learning_language_selector_fallback"
  | "target_language_selector_fallback"
  | "profile_summary_fallback"
  | "submission_fallback"
  | "progress_indicator"
  | "validation_summary";

@minLength(1)
@maxLength(64)
@pattern("^[a-z][a-z0-9_]*$")
scalar ExtensionComponentType extends string;

@minLength(1)
@maxLength(32)
@pattern("^[a-z][a-z0-9_]*$")
scalar ExtensionVariant extends string;

alias ScreenVariant =
  | "default"
  | "guided"
  | "compact";

model ExtensionCapability {
  componentType: ExtensionComponentType;

  @minItems(1)
  @maxItems(4)
  @TypeSpec.JsonSchema.uniqueItems
  versions: uint16[];

  @minItems(1)
  @maxItems(8)
  @TypeSpec.JsonSchema.uniqueItems
  variants: ExtensionVariant[];
}

/** Capabilities used by the server to select one compatible semantic document. */
model ClientCapabilities {
  contractMajor: ContractMajor;
  platform: ClientPlatform;

  @minLength(1)
  @maxLength(64)
  applicationVersion: string;

  requestedPresentationLocale: LanguageTag;

  @minItems(1)
  @maxItems(8)
  @TypeSpec.JsonSchema.uniqueItems
  documentSchemaVersions: SchemaVersion[];

  @minItems(1)
  @maxItems(32)
  @TypeSpec.JsonSchema.uniqueItems
  supportedComponents: ScreenComponentType[];

  @minItems(1)
  @maxItems(16)
  @TypeSpec.JsonSchema.uniqueItems
  supportedActions: ScreenActionType[];

  @minItems(1)
  @maxItems(16)
  @TypeSpec.JsonSchema.uniqueItems
  supportedVariants: ScreenVariant[];

  @maxItems(8)
  @TypeSpec.JsonSchema.uniqueItems
  supportedExtensions?: ExtensionCapability[];

  @minItems(1)
  @maxItems(16)
  @TypeSpec.JsonSchema.uniqueItems
  supportedLocales: LanguageTag[];
}

model ResolveScreenDocumentRequest {
  /** Created by the client; an exact retry resolves the same server-issued session/document. */
  operationId: OperationId;
  capabilities: ClientCapabilities;
}

alias ActionEmphasis = "primary" | "secondary" | "quiet";

/** Semantic action only. There is no URL, script, or navigation program. */
model ScreenAction<Action extends string> {
  actionId: SemanticId;
  actionType: Action;
  label: LocalizedCopy;
  emphasis: ActionEmphasis;
}

model RoleExplanationComponent {
  componentType: "role_explanation";
  variant: "guided";
  componentId: SemanticId;
  heading: LocalizedCopy;
  body: LocalizedCopy;
  advanceAction: ScreenAction<"advance">;
}

model LanguageRoleSelectorComponent<Role extends string> {
  componentType: "language_role_selector";
  variant: "guided";
  componentId: SemanticId;
  role: Role;
  prompt: LocalizedCopy;
  catalogSnapshotId: CatalogSnapshotId;
  selectionMode: "single" | "multiple_up_to_five";
  confirmAction: ScreenAction<"confirm_role">;
}

model CompactLanguageProfileSelectorComponent {
  componentType: "compact_language_profile_selector";
  variant: "compact";
  componentId: SemanticId;
  heading: LocalizedCopy;
  nativeLanguagePrompt: LocalizedCopy;
  learningLanguagePrompt: LocalizedCopy;
  targetLanguagesPrompt: LocalizedCopy;
  catalogSnapshotId: CatalogSnapshotId;
  maxTargetLanguages: 5;
  advanceAction: ScreenAction<"advance">;
}

model LanguageProfileConfirmationComponent {
  componentType: "language_profile_confirmation";
  variant: "default";
  componentId: SemanticId;
  heading: LocalizedCopy;
  nativeLanguageLabel: LocalizedCopy;
  learningLanguageLabel: LocalizedCopy;
  targetLanguagesLabel: LocalizedCopy;
  confirmAction: ScreenAction<"advance">;
  backAction: ScreenAction<"go_back">;
}

model LanguageProfileSubmissionComponent {
  componentType: "language_profile_submission";
  variant: "default";
  componentId: SemanticId;
  heading: LocalizedCopy;
  body: LocalizedCopy;
  submitAction: ScreenAction<"submit_language_profile">;
  exitAction: ScreenAction<"exit_onboarding">;
}

/** Baseline text fallback that every compatible v1 client must render. */
model TextNoticeFallbackComponent {
  componentType: "text_notice_fallback";
  variant: "default";
  componentId: SemanticId;
  heading: LocalizedCopy;
  body: LocalizedCopy;
  advanceAction: ScreenAction<"advance">;
}

model NativeLanguageSelectorFallbackComponent {
  componentType: "native_language_selector_fallback";
  variant: "default";
  componentId: SemanticId;
  prompt: LocalizedCopy;
  catalogSnapshotId: CatalogSnapshotId;
  confirmAction: ScreenAction<"confirm_role">;
}

/**
 * Baseline learning-language selection for the v1 capability set.
 * Independent of `language_role_selector` / `guided`. Contains only the prompt,
 * catalogue snapshot reference, semantic role, and allowlisted confirmation
 * action. No layout, script, URL, platform view, or unrestricted action.
 */
model LearningLanguageSelectorFallbackComponent {
  componentType: "learning_language_selector_fallback";
  variant: "default";
  componentId: SemanticId;
  role: "learning";
  prompt: LocalizedCopy;
  catalogSnapshotId: CatalogSnapshotId;
  confirmAction: ScreenAction<"confirm_role">;
}

model TargetLanguageSelectorFallbackComponent {
  componentType: "target_language_selector_fallback";
  variant: "default";
  componentId: SemanticId;
  prompt: LocalizedCopy;
  catalogSnapshotId: CatalogSnapshotId;
  maxTargetLanguages: 5;
  confirmAction: ScreenAction<"confirm_role">;
}

model GuidedLanguageProfileSelectionFallbackComponent {
  componentType: "guided_language_profile_selection_fallback";
  variant: "guided";
  componentId: SemanticId;
  nativeLanguageSelector: NativeLanguageSelectorFallbackComponent;
  learningLanguageSelector: LearningLanguageSelectorFallbackComponent;
  targetLanguagesSelector: TargetLanguageSelectorFallbackComponent;
}

model ProfileSummaryFallbackComponent {
  componentType: "profile_summary_fallback";
  variant: "default";
  componentId: SemanticId;
  heading: LocalizedCopy;
  confirmAction: ScreenAction<"advance">;
  backAction: ScreenAction<"go_back">;
}

model SubmissionFallbackComponent {
  componentType: "submission_fallback";
  variant: "default";
  componentId: SemanticId;
  body: LocalizedCopy;
  submitAction: ScreenAction<"submit_language_profile">;
  exitAction: ScreenAction<"exit_onboarding">;
}

/** Typed primary/fallback pair for the guided role explanation. */
model RoleExplanationSection {
  sectionType: "role_explanation";
  sectionId: SemanticId;
  primary: RoleExplanationComponent;
  fallback: TextNoticeFallbackComponent;
}

model NativeLanguageSelectionSection {
  sectionType: "native_language_selection";
  sectionId: SemanticId;
  primary: LanguageRoleSelectorComponent<"native">;
  fallback: NativeLanguageSelectorFallbackComponent;
}

model LearningLanguageSelectionSection {
  sectionType: "learning_language_selection";
  sectionId: SemanticId;
  primary: LanguageRoleSelectorComponent<"learning">;
  fallback: LearningLanguageSelectorFallbackComponent;
}

model TargetLanguagesSelectionSection {
  sectionType: "target_languages_selection";
  sectionId: SemanticId;
  primary: LanguageRoleSelectorComponent<"target">;
  fallback: TargetLanguageSelectorFallbackComponent;
}

model CompactLanguageProfileSelectionSection {
  sectionType: "compact_language_profile_selection";
  sectionId: SemanticId;
  primary: CompactLanguageProfileSelectorComponent;

  /** Compact delivery falls back to the complete known guided role selectors. */
  fallback: GuidedLanguageProfileSelectionFallbackComponent;
}

model LanguageProfileConfirmationSection {
  sectionType: "language_profile_confirmation";
  sectionId: SemanticId;
  primary: LanguageProfileConfirmationComponent;
  fallback: ProfileSummaryFallbackComponent;
}

model LanguageProfileSubmissionSection {
  sectionType: "language_profile_submission";
  sectionId: SemanticId;
  primary: LanguageProfileSubmissionComponent;
  fallback: SubmissionFallbackComponent;
}

@TypeSpec.JsonSchema.oneOf
union RequiredScreenSection {
  roleExplanation: RoleExplanationSection,
  nativeLanguageSelection: NativeLanguageSelectionSection,
  learningLanguageSelection: LearningLanguageSelectionSection,
  targetLanguagesSelection: TargetLanguagesSelectionSection,
  compactLanguageProfileSelection: CompactLanguageProfileSelectionSection,
  languageProfileConfirmation: LanguageProfileConfirmationSection,
  languageProfileSubmission: LanguageProfileSubmissionSection,
}

model ProgressIndicatorComponent {
  componentType: "progress_indicator";
  variant: "default";
  componentId: SemanticId;
  currentStep: uint8;
  totalSteps: uint8;
  accessibleLabel: LocalizedCopy;
}

model ValidationSummaryComponent {
  componentType: "validation_summary";
  variant: "default";
  componentId: SemanticId;
  heading: LocalizedCopy;

  @maxItems(16)
  @TypeSpec.JsonSchema.uniqueItems
  issues: ProfileValidationIssue[];
}

@TypeSpec.JsonSchema.oneOf
union KnownOptionalScreenSection {
  progressIndicator: ProgressIndicatorComponent,
  validationSummary: ValidationSummaryComponent,
}

/**
 * Forward-compatible text-only extension. Clients skip unsupported component/version/variant
 * tuples. No action, URL, navigation, script, markup, or opaque data field is available.
 */
model OptionalExtensionScreenSection {
  extensionId: SemanticId;
  componentType: ExtensionComponentType;
  extensionVersion: uint16;
  variant: ExtensionVariant;
  skippable: true;
  copy: LocalizedCopy;
}

model AssignedExperimentDelivery {
  kind: "assigned";
  experimentKey: ExperimentKey;
  experimentVersion: ExperimentVersion;
  assignmentId: AssignmentId;
  variant: "guided" | "compact";
  assignedAt: utcDateTime;
}

model GuidedWithoutAssignmentDelivery {
  kind: "guided_without_assignment";
  variant: "guided";
  reason:
    | "not_eligible"
    | "eligibility_unknown"
    | "eligibility_unavailable"
    | "client_incompatible"
    | "existing_profile"
    | "excluded_by_policy"
    | "experiment_inactive";
}

@TypeSpec.JsonSchema.oneOf
union ExperimentDelivery {
  assigned: AssignedExperimentDelivery,
  guidedWithoutAssignment: GuidedWithoutAssignmentDelivery,
}

model ScreenAllowlists {
  version: uint32;

  @minItems(1)
  @maxItems(32)
  @TypeSpec.JsonSchema.uniqueItems
  components: ScreenComponentType[];

  @minItems(1)
  @maxItems(16)
  @TypeSpec.JsonSchema.uniqueItems
  variants: ScreenVariant[];

  @minItems(1)
  @maxItems(16)
  @TypeSpec.JsonSchema.uniqueItems
  actions: ScreenActionType[];

  @maxItems(8)
  @TypeSpec.JsonSchema.uniqueItems
  extensions?: ExtensionCapability[];
}

/**
 * A server-resolved, cache-bounded semantic UI document.
 * When `currentProfile` is present, `accountBindingId` MUST equal
 * `currentProfile.accountBindingId` (application invariant).
 */
model ScreenDocument {
  contractMajor: ContractMajor;
  documentVersion: uint32;
  schemaVersion: SchemaVersion;
  screenDocumentId: ScreenDocumentId;
  operationId: OperationId;
  onboardingSessionId: OnboardingSessionId;
  correlationId: CorrelationId;
  /**
   * Server-issued pseudonymous partition identifier for the authenticated owner.
   * Not ProductUserId and not authorization authority.
   */
  accountBindingId: AccountBindingId;
  issuedAt: utcDateTime;

  /** Screen content expiry; server time is authoritative. */
  expiresAt: utcDateTime;

  /** Separately issued mutation authorization expiry, exactly seven days after issue. */
  operationExpiresAt: utcDateTime;

  /** Cache bound, no later than 24 hours after issue and never later than document expiry. */
  cacheUntil: utcDateTime;
  locale: LanguageTag;
  direction: TextDirection;
  allowlists: ScreenAllowlists;
  catalog: LanguageCatalogSnapshot;
  currentProfile?: LanguageProfileView;
  experimentDelivery: ExperimentDelivery;

  /** Present only when experimentDelivery is assigned; enforced as a cross-field invariant. */
  timingAnchor?: TimingAnchor;

  /** Ordered only as an accessible interaction sequence, never as pixel layout. */
  @minItems(1)
  @maxItems(12)
  @TypeSpec.JsonSchema.uniqueItems
  requiredSections: RequiredScreenSection[];

  @maxItems(8)
  @TypeSpec.JsonSchema.uniqueItems
  optionalSections?: KnownOptionalScreenSection[];

  @maxItems(8)
  @TypeSpec.JsonSchema.uniqueItems
  extensions?: OptionalExtensionScreenSection[];
}
