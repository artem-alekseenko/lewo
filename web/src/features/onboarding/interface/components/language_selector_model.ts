/**
 * Catalogue-backed language selector views (T197) and guided-fallback composition
 * parse (T198).
 *
 * Primary guided selection is `language_role_selector` / `guided`. Independently
 * supportable required fallbacks include `learning_language_selector_fallback` /
 * `default` (and native/target `default` fallbacks) so FR-SCR-007..009 can render
 * without the guided selector. Compact required-section fallback composes those
 * three baseline selectors as `guided_language_profile_selection_fallback` /
 * `guided`. Form persistence is T205; action dispatch is T204.
 */

import {
  readConfirmRoleAction,
  readLocalizedCopy,
  visibleCopyText,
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

export function optionLabel(option: LanguageOptionView): OptionLabelView {
  const name = visibleCopyText(option.displayName);
  if (option.nativeName === undefined) {
    return { name };
  }
  const autonym = option.nativeName.normalize("NFC");
  if (autonym.length === 0 || autonym === name) {
    return { name };
  }
  return { name, autonym };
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
