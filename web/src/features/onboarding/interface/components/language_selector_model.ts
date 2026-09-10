/**
 * Catalogue-backed language selector views (T197), guided-fallback composition
 * parse (T198), and compact primary selector parse/in-place validation (T199).
 *
 * Primary guided selection is `language_role_selector` / `guided`. Independently
 * supportable required fallbacks include `learning_language_selector_fallback` /
 * `default` (and native/target `default` fallbacks) so FR-SCR-007..009 can render
 * without the guided selector. Compact required-section fallback composes those
 * three baseline selectors as `guided_language_profile_selection_fallback` /
 * `guided`. Compact primary (`compact_language_profile_selector` / `compact`)
 * selects all roles on one screen (FR-EXP-003). Normalized domain validation
 * remains T206; form persistence is T205; action dispatch is T204.
 */

import {
  formatLanguageOptionLabel,
  type MessageArgument,
} from "@/shared/i18n";
import {
  readAdvanceAction,
  readConfirmRoleAction,
  readLocalizedCopy,
  type AdvanceActionView,
  type ConfirmRoleActionView,
  type LocalizedCopyView,
} from "./semantic_copy";

export type LanguageRole = "native" | "learning" | "target";

export type SelectionMode = "single" | "multiple_up_to_five";

export type LanguageSelectorComponentType =
  | "language_role_selector"
  | "native_language_selector_fallback"
  | "learning_language_selector_fallback"
  | "target_language_selector_fallback";

export const LANGUAGE_ROLES: readonly LanguageRole[] = [
  "native",
  "learning",
  "target",
];

export const MAX_TARGET_LANGUAGES = 5;

export type LanguageOptionView = {
  readonly optionId: string;
  readonly tag: string;
  readonly direction: "ltr" | "rtl";
  readonly supportedRoles: readonly LanguageRole[];
  readonly supportStatus: "supported" | "unsupported_for_new_selection";
  readonly requiresExplicitScript: boolean;
  readonly displayName: LocalizedCopyView;
  readonly nativeName?: string;
};

export type LanguageCatalogView = {
  readonly snapshotId: string;
  readonly languages: readonly LanguageOptionView[];
};

export type LanguageSelectorView = {
  readonly componentType: LanguageSelectorComponentType;
  readonly variant: "guided" | "default";
  readonly componentId: string;
  readonly role: LanguageRole;
  readonly prompt: LocalizedCopyView;
  readonly catalogSnapshotId: string;
  readonly selectionMode: SelectionMode;
  readonly maxSelections: number;
  readonly confirmAction: ConfirmRoleActionView;
  readonly options: readonly LanguageOptionView[];
};

export type GuidedLanguageProfileSelectionFallbackView = {
  readonly componentType: "guided_language_profile_selection_fallback";
  readonly variant: "guided";
  readonly componentId: string;
  readonly nativeLanguageSelector: unknown;
  readonly learningLanguageSelector: unknown;
  readonly targetLanguagesSelector: unknown;
};

export type ConfirmRolePayload = {
  readonly action: ConfirmRoleActionView;
  readonly role: LanguageRole;
  readonly selectedOptionIds: readonly string[];
};

export type CompactLanguageProfileSelectorView = {
  readonly componentType: "compact_language_profile_selector";
  readonly variant: "compact";
  readonly componentId: string;
  readonly heading: LocalizedCopyView;
  readonly nativeLanguagePrompt: LocalizedCopyView;
  readonly learningLanguagePrompt: LocalizedCopyView;
  readonly targetLanguagesPrompt: LocalizedCopyView;
  readonly catalogSnapshotId: string;
  readonly maxTargetLanguages: typeof MAX_TARGET_LANGUAGES;
  readonly advanceAction: AdvanceActionView;
  readonly nativeOptions: readonly LanguageOptionView[];
  readonly learningOptions: readonly LanguageOptionView[];
  readonly targetOptions: readonly LanguageOptionView[];
};

export type CompactAdvancePayload = {
  readonly action: AdvanceActionView;
  readonly nativeOptionId: string;
  readonly learningOptionId: string;
  readonly targetOptionIds: readonly string[];
};

export type CompactValidationIssueCode =
  | "native_language_required"
  | "learning_language_required"
  | "native_language_is_target"
  | "target_language_required"
  | "target_language_limit_exceeded"
  | "duplicate_target_language"
  | "unsupported_language";

export type CompactValidationField =
  | "nativeLanguage"
  | "learningLanguage"
  | "targetLanguages";

export type CompactValidationIssue = {
  readonly code: CompactValidationIssueCode;
  readonly field: CompactValidationField;
  readonly messageId: string;
  readonly fallbackText: string;
  readonly arguments?: readonly MessageArgument[];
};

export type OptionLabelView = {
  readonly name: string;
  readonly autonym?: string;
};

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isLanguageRole(value: unknown): value is LanguageRole {
  return (
    typeof value === "string" &&
    (LANGUAGE_ROLES as readonly string[]).includes(value)
  );
}

function isBoundedId(value: unknown, maxLength: number): value is string {
  return typeof value === "string" && value.length >= 1 && value.length <= maxLength;
}

function readSupportedRoles(value: unknown): LanguageRole[] | undefined {
  if (!Array.isArray(value) || value.length < 1 || value.length > 3) {
    return undefined;
  }
  const roles: LanguageRole[] = [];
  for (const item of value) {
    if (!isLanguageRole(item) || roles.includes(item)) {
      return undefined;
    }
    roles.push(item);
  }
  return roles;
}

function readLanguageOption(value: unknown): LanguageOptionView | undefined {
  if (!isRecord(value)) {
    return undefined;
  }
  const optionId = value.optionId;
  const tag = value.tag;
  const baseLanguage = value.baseLanguage;
  const direction = value.direction;
  const supportedRoles = readSupportedRoles(value.supportedRoles);
  const supportStatus = value.supportStatus;
  const requiresExplicitScript = value.requiresExplicitScript;
  const displayName = readLocalizedCopy(value.displayName);
  if (!isBoundedId(optionId, 128) || !isBoundedId(tag, 35)) {
    return undefined;
  }
  if (typeof baseLanguage !== "string" || baseLanguage.length < 2) {
    return undefined;
  }
  if (direction !== "ltr" && direction !== "rtl") {
    return undefined;
  }
  if (supportedRoles === undefined) {
    return undefined;
  }
  if (
    supportStatus !== "supported" &&
    supportStatus !== "unsupported_for_new_selection"
  ) {
    return undefined;
  }
  if (typeof requiresExplicitScript !== "boolean" || displayName === undefined) {
    return undefined;
  }
  const nativeName = value.nativeName;
  if (nativeName !== undefined && typeof nativeName !== "string") {
    return undefined;
  }
  if (typeof nativeName === "string" && nativeName.length > 128) {
    return undefined;
  }
  return {
    optionId,
    tag,
    direction,
    supportedRoles,
    supportStatus,
    requiresExplicitScript,
    displayName,
    ...(nativeName === undefined || nativeName.length === 0
      ? {}
      : { nativeName }),
  };
}

export function readLanguageCatalog(
  value: unknown,
): LanguageCatalogView | undefined {
  if (!isRecord(value)) {
    return undefined;
  }
  const snapshotId = value.snapshotId;
  const languages = value.languages;
  if (!isBoundedId(snapshotId, 128) || !Array.isArray(languages)) {
    return undefined;
  }
  if (languages.length < 1 || languages.length > 512) {
    return undefined;
  }
  const parsed: LanguageOptionView[] = [];
  const seen = new Set<string>();
  for (const item of languages) {
    const option = readLanguageOption(item);
    if (option === undefined || seen.has(option.optionId)) {
      continue;
    }
    seen.add(option.optionId);
    parsed.push(option);
  }
  if (parsed.length === 0) {
    return undefined;
  }
  return { snapshotId, languages: parsed };
}

export function optionsForNewSelection(
  catalog: LanguageCatalogView,
  role: LanguageRole,
): LanguageOptionView[] {
  return catalog.languages.filter(
    (option) =>
      option.supportStatus === "supported" &&
      option.supportedRoles.includes(role),
  );
}

export function optionLabel(
  option: LanguageOptionView,
  locale?: string,
): OptionLabelView {
  return formatLanguageOptionLabel({
    displayName: option.displayName,
    nativeName: option.nativeName,
    locale,
  });
}

function catalogMatchingSnapshot(
  catalogValue: unknown,
  catalogSnapshotId: string,
): LanguageCatalogView | undefined {
  const catalog = readLanguageCatalog(catalogValue);
  if (catalog === undefined || catalog.snapshotId !== catalogSnapshotId) {
    return undefined;
  }
  return catalog;
}

function readSelectorRecord(
  value: unknown,
): Record<string, unknown> | undefined {
  if (!isRecord(value)) {
    return undefined;
  }
  return value;
}

function readCommonSelectorFields(
  record: Record<string, unknown>,
):
  | {
      componentId: string;
      prompt: LocalizedCopyView;
      catalogSnapshotId: string;
      confirmAction: ConfirmRoleActionView;
    }
  | undefined {
  const componentId = record.componentId;
  const prompt = readLocalizedCopy(record.prompt);
  const catalogSnapshotId = record.catalogSnapshotId;
  const confirmAction = readConfirmRoleAction(record.confirmAction);
  if (
    typeof componentId !== "string" ||
    componentId.length === 0 ||
    prompt === undefined ||
    !isBoundedId(catalogSnapshotId, 128) ||
    confirmAction === undefined
  ) {
    return undefined;
  }
  return { componentId, prompt, catalogSnapshotId, confirmAction };
}

function buildSelectorView(
  fields: {
    componentType: LanguageSelectorComponentType;
    variant: "guided" | "default";
    role: LanguageRole;
    selectionMode: SelectionMode;
    maxSelections: number;
    componentId: string;
    prompt: LocalizedCopyView;
    catalogSnapshotId: string;
    confirmAction: ConfirmRoleActionView;
  },
  catalogValue: unknown,
): LanguageSelectorView | undefined {
  const catalog = catalogMatchingSnapshot(
    catalogValue,
    fields.catalogSnapshotId,
  );
  if (catalog === undefined) {
    return undefined;
  }
  return {
    ...fields,
    options: optionsForNewSelection(catalog, fields.role),
  };
}

export function readLanguageRoleSelector(
  component: unknown,
  catalog: unknown,
): LanguageSelectorView | undefined {
  const record = readSelectorRecord(component);
  if (record === undefined) {
    return undefined;
  }
  const common = readCommonSelectorFields(record);
  const role = record.role;
  const selectionMode = record.selectionMode;
  if (
    record.componentType !== "language_role_selector" ||
    record.variant !== "guided" ||
    common === undefined ||
    !isLanguageRole(role) ||
    (selectionMode !== "single" && selectionMode !== "multiple_up_to_five")
  ) {
    return undefined;
  }
  return buildSelectorView(
    {
      componentType: "language_role_selector",
      variant: "guided",
      role,
      selectionMode,
      maxSelections: selectionMode === "single" ? 1 : MAX_TARGET_LANGUAGES,
      ...common,
    },
    catalog,
  );
}

export function readNativeLanguageSelectorFallback(
  component: unknown,
  catalog: unknown,
): LanguageSelectorView | undefined {
  const record = readSelectorRecord(component);
  if (record === undefined) {
    return undefined;
  }
  const common = readCommonSelectorFields(record);
  if (
    record.componentType !== "native_language_selector_fallback" ||
    record.variant !== "default" ||
    common === undefined
  ) {
    return undefined;
  }
  return buildSelectorView(
    {
      componentType: "native_language_selector_fallback",
      variant: "default",
      role: "native",
      selectionMode: "single",
      maxSelections: 1,
      ...common,
    },
    catalog,
  );
}

export function readLearningLanguageSelectorFallback(
  component: unknown,
  catalog: unknown,
): LanguageSelectorView | undefined {
  const record = readSelectorRecord(component);
  if (record === undefined) {
    return undefined;
  }
  const common = readCommonSelectorFields(record);
  if (
    record.componentType !== "learning_language_selector_fallback" ||
    record.variant !== "default" ||
    record.role !== "learning" ||
    common === undefined
  ) {
    return undefined;
  }
  return buildSelectorView(
    {
      componentType: "learning_language_selector_fallback",
      variant: "default",
      role: "learning",
      selectionMode: "single",
      maxSelections: 1,
      ...common,
    },
    catalog,
  );
}

export function readTargetLanguageSelectorFallback(
  component: unknown,
  catalog: unknown,
): LanguageSelectorView | undefined {
  const record = readSelectorRecord(component);
  if (record === undefined) {
    return undefined;
  }
  const common = readCommonSelectorFields(record);
  if (
    record.componentType !== "target_language_selector_fallback" ||
    record.variant !== "default" ||
    record.maxTargetLanguages !== MAX_TARGET_LANGUAGES ||
    common === undefined
  ) {
    return undefined;
  }
  return buildSelectorView(
    {
      componentType: "target_language_selector_fallback",
      variant: "default",
      role: "target",
      selectionMode: "multiple_up_to_five",
      maxSelections: MAX_TARGET_LANGUAGES,
      ...common,
    },
    catalog,
  );
}

export function readGuidedLanguageProfileSelectionFallback(
  component: unknown,
  catalog: unknown,
): GuidedLanguageProfileSelectionFallbackView | undefined {
  const record = readSelectorRecord(component);
  if (record === undefined) {
    return undefined;
  }
  const componentId = record.componentId;
  const nativeLanguageSelector = record.nativeLanguageSelector;
  const learningLanguageSelector = record.learningLanguageSelector;
  const targetLanguagesSelector = record.targetLanguagesSelector;
  if (
    record.componentType !== "guided_language_profile_selection_fallback" ||
    record.variant !== "guided" ||
    typeof componentId !== "string" ||
    componentId.length === 0
  ) {
    return undefined;
  }
  if (
    readNativeLanguageSelectorFallback(nativeLanguageSelector, catalog) ===
      undefined ||
    readLearningLanguageSelectorFallback(learningLanguageSelector, catalog) ===
      undefined ||
    readTargetLanguageSelectorFallback(targetLanguagesSelector, catalog) ===
      undefined
  ) {
    return undefined;
  }
  return {
    componentType: "guided_language_profile_selection_fallback",
    variant: "guided",
    componentId,
    nativeLanguageSelector,
    learningLanguageSelector,
    targetLanguagesSelector,
  };
}

export function readCompactLanguageProfileSelector(
  component: unknown,
  catalog: unknown,
): CompactLanguageProfileSelectorView | undefined {
  const record = readSelectorRecord(component);
  if (record === undefined) {
    return undefined;
  }
  const componentId = record.componentId;
  const heading = readLocalizedCopy(record.heading);
  const nativeLanguagePrompt = readLocalizedCopy(record.nativeLanguagePrompt);
  const learningLanguagePrompt = readLocalizedCopy(record.learningLanguagePrompt);
  const targetLanguagesPrompt = readLocalizedCopy(record.targetLanguagesPrompt);
  const catalogSnapshotId = record.catalogSnapshotId;
  const advanceAction = readAdvanceAction(record.advanceAction);
  if (
    record.componentType !== "compact_language_profile_selector" ||
    record.variant !== "compact" ||
    typeof componentId !== "string" ||
    componentId.length === 0 ||
    heading === undefined ||
    nativeLanguagePrompt === undefined ||
    learningLanguagePrompt === undefined ||
    targetLanguagesPrompt === undefined ||
    !isBoundedId(catalogSnapshotId, 128) ||
    record.maxTargetLanguages !== MAX_TARGET_LANGUAGES ||
    advanceAction === undefined
  ) {
    return undefined;
  }
  const matched = catalogMatchingSnapshot(catalog, catalogSnapshotId);
  if (matched === undefined) {
    return undefined;
  }
  return {
    componentType: "compact_language_profile_selector",
    variant: "compact",
    componentId,
    heading,
    nativeLanguagePrompt,
    learningLanguagePrompt,
    targetLanguagesPrompt,
    catalogSnapshotId,
    maxTargetLanguages: MAX_TARGET_LANGUAGES,
    advanceAction,
    nativeOptions: optionsForNewSelection(matched, "native"),
    learningOptions: optionsForNewSelection(matched, "learning"),
    targetOptions: optionsForNewSelection(matched, "target"),
  };
}

const COMPACT_ISSUE_COPY: {
  readonly [Code in CompactValidationIssueCode]: {
    readonly field: CompactValidationField;
    readonly fallbackText: string;
  };
} = {
  native_language_required: {
    field: "nativeLanguage",
    fallbackText: "Choose a native language.",
  },
  learning_language_required: {
    field: "learningLanguage",
    fallbackText: "Choose a learning language.",
  },
  native_language_is_target: {
    field: "targetLanguages",
    fallbackText: "The native language cannot also be a target language.",
  },
  target_language_required: {
    field: "targetLanguages",
    fallbackText: "Choose at least one target language.",
  },
  target_language_limit_exceeded: {
    field: "targetLanguages",
    fallbackText: "Choose at most {n} target languages.",
  },
  duplicate_target_language: {
    field: "targetLanguages",
    fallbackText: "Target languages must be unique.",
  },
  unsupported_language: {
    field: "nativeLanguage",
    fallbackText: "Choose a supported language option.",
  },
};

function compactIssue(
  code: CompactValidationIssueCode,
  field: CompactValidationField,
  argumentsList?: readonly MessageArgument[],
): CompactValidationIssue {
  const copy = COMPACT_ISSUE_COPY[code];
  return {
    code,
    field,
    messageId: `validation.${code}`,
    fallbackText: copy.fallbackText,
    ...(argumentsList === undefined || argumentsList.length === 0
      ? {}
      : { arguments: argumentsList }),
  };
}

export function compactProfileValidationIssues(input: {
  readonly nativeOptionId: string | undefined;
  readonly learningOptionId: string | undefined;
  readonly targetOptionIds: readonly string[];
  readonly nativeOptionIds: ReadonlySet<string>;
  readonly learningOptionIds: ReadonlySet<string>;
  readonly targetOptionIdsAllowed: ReadonlySet<string>;
  readonly maxTargetLanguages: number;
}): CompactValidationIssue[] {
  const issues: CompactValidationIssue[] = [];
  const nativeOptionId = input.nativeOptionId;
  const learningOptionId = input.learningOptionId;
  const uniqueTargets = new Set(input.targetOptionIds);

  if (nativeOptionId === undefined) {
    issues.push(compactIssue("native_language_required", "nativeLanguage"));
  } else if (!input.nativeOptionIds.has(nativeOptionId)) {
    issues.push(compactIssue("unsupported_language", "nativeLanguage"));
  }

  if (learningOptionId === undefined) {
    issues.push(compactIssue("learning_language_required", "learningLanguage"));
  } else if (!input.learningOptionIds.has(learningOptionId)) {
    issues.push(compactIssue("unsupported_language", "learningLanguage"));
  }

  if (input.targetOptionIds.length === 0) {
    issues.push(compactIssue("target_language_required", "targetLanguages"));
  } else {
    if (uniqueTargets.size !== input.targetOptionIds.length) {
      issues.push(compactIssue("duplicate_target_language", "targetLanguages"));
    }
    if (input.targetOptionIds.length > input.maxTargetLanguages) {
      issues.push(
        compactIssue("target_language_limit_exceeded", "targetLanguages", [
          { kind: "integer", name: "n", value: input.maxTargetLanguages },
        ]),
      );
    }
    if (input.targetOptionIds.some((id) => !input.targetOptionIdsAllowed.has(id))) {
      issues.push(compactIssue("unsupported_language", "targetLanguages"));
    }
    if (
      nativeOptionId !== undefined &&
      input.nativeOptionIds.has(nativeOptionId) &&
      uniqueTargets.has(nativeOptionId)
    ) {
      issues.push(compactIssue("native_language_is_target", "targetLanguages"));
    }
  }

  return issues;
}

export function toggleSelectedOption(
  selectionMode: SelectionMode,
  selectedOptionIds: readonly string[],
  optionId: string,
  allowedOptionIds: ReadonlySet<string>,
  maxSelections: number,
): string[] {
  if (!allowedOptionIds.has(optionId)) {
    return [...selectedOptionIds];
  }
  if (selectionMode === "single") {
    return [optionId];
  }
  if (selectedOptionIds.includes(optionId)) {
    return selectedOptionIds.filter((id) => id !== optionId);
  }
  if (selectedOptionIds.length >= maxSelections) {
    return [...selectedOptionIds];
  }
  return [...selectedOptionIds, optionId];
}

export function selectedIdsInCatalogOrder(
  options: readonly LanguageOptionView[],
  selectedOptionIds: readonly string[],
): string[] {
  const selected = new Set(selectedOptionIds);
  return options
    .map((option) => option.optionId)
    .filter((optionId) => selected.has(optionId));
}

export function selectionIsConfirmable(
  selectionMode: SelectionMode,
  selectedOptionIds: readonly string[],
  maxSelections: number,
): boolean {
  const count = selectedOptionIds.length;
  if (selectionMode === "single") {
    return count === 1;
  }
  return count >= 1 && count <= maxSelections;
}
