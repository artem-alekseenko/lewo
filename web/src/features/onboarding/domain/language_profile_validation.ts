/**
 * Normalized local LanguageSet validation (T206).
 *
 * FR-LS-007..010 / FM-LS-001..003: empty, duplicate, and over-limit targets, native
 * among targets, catalogue role support, and required script qualification are
 * rejected with closed ProfileValidationIssue codes. Target order is not semantic;
 * a valid set is returned with uniquely sorted option IDs. The module does not
 * import Vue, a router, a global store, or AJV. Submit orchestration remains T211.
 */

import {
  isLanguageOptionId,
  MAX_TARGET_LANGUAGES,
  type LanguageProfileFormRole,
  type LanguageProfileFormSnapshot,
  type LanguageSetFormSelections,
} from "./language_profile_form";

/** Contract maxItems on ProfileValidationIssue lists. */
export const MAX_LANGUAGE_PROFILE_VALIDATION_ISSUES = 16;

export const LANGUAGE_PROFILE_VALIDATION_ISSUE_CODES = [
  "native_language_required",
  "learning_language_required",
  "native_language_is_target",
  "target_language_required",
  "target_language_limit_exceeded",
  "duplicate_target_language",
  "unsupported_language",
  "writing_system_required",
] as const;

export type LanguageProfileValidationIssueCode =
  (typeof LANGUAGE_PROFILE_VALIDATION_ISSUE_CODES)[number];

export type LanguageProfileValidationField =
  | "nativeLanguage"
  | "learningLanguage"
  | "targetLanguages";

export type LanguageProfileValidationMessageArgument = {
  readonly kind: "text";
  readonly name: string;
  readonly value: string;
};

export type LanguageProfileValidationIssue = {
  readonly code: LanguageProfileValidationIssueCode;
  readonly field: LanguageProfileValidationField;
  readonly messageId: string;
  readonly arguments?: readonly LanguageProfileValidationMessageArgument[];
};

export type LanguageProfileCatalogueOption = {
  readonly optionId: string;
  readonly supportedRoles: readonly LanguageProfileFormRole[];
  readonly supportStatus: "supported" | "unsupported_for_new_selection";
  readonly requiresExplicitScript: boolean;
};

export type LanguageProfileValidationSuccess = {
  readonly ok: true;
  readonly selection: LanguageSetFormSelections;
  readonly issues: readonly [];
};

export type LanguageProfileValidationFailure = {
  readonly ok: false;
  readonly issues: readonly LanguageProfileValidationIssue[];
};

export type LanguageProfileValidationResult =
  | LanguageProfileValidationSuccess
  | LanguageProfileValidationFailure;

type CatalogueLookupFailure = "unsupported_language" | "writing_system_required";

const FIELD_BY_ROLE: {
  readonly [Role in LanguageProfileFormRole]: LanguageProfileValidationField;
} = {
  native: "nativeLanguage",
  learning: "learningLanguage",
  target: "targetLanguages",
};

function roleArgument(
  role: LanguageProfileFormRole,
): LanguageProfileValidationMessageArgument {
  return { kind: "text", name: "role", value: role };
}

function issue(
  code: LanguageProfileValidationIssueCode,
  field: LanguageProfileValidationField,
  args?: readonly LanguageProfileValidationMessageArgument[],
): LanguageProfileValidationIssue {
  return {
    code,
    field,
    messageId: `validation.${code}`,
    ...(args === undefined || args.length === 0 ? {} : { arguments: args }),
  };
}

function indexCatalogue(
  options: readonly LanguageProfileCatalogueOption[],
): ReadonlyMap<string, LanguageProfileCatalogueOption> {
  const index = new Map<string, LanguageProfileCatalogueOption>();
  for (const option of options) {
    if (!isLanguageOptionId(option.optionId) || index.has(option.optionId)) {
      continue;
    }
    index.set(option.optionId, option);
  }
  return index;
}

function lookupForRole(
  catalogue: ReadonlyMap<string, LanguageProfileCatalogueOption>,
  optionId: string,
  role: LanguageProfileFormRole,
): CatalogueLookupFailure | undefined {
  const option = catalogue.get(optionId);
  if (option === undefined) {
    return "unsupported_language";
  }
  if (option.requiresExplicitScript) {
    return "writing_system_required";
  }
  if (option.supportStatus !== "supported") {
    return "unsupported_language";
  }
  if (!option.supportedRoles.includes(role)) {
    return "unsupported_language";
  }
  return undefined;
}

function validateSingleRole(
  catalogue: ReadonlyMap<string, LanguageProfileCatalogueOption>,
  optionId: string | undefined,
  role: Exclude<LanguageProfileFormRole, "target">,
  requiredCode: Extract<
    LanguageProfileValidationIssueCode,
    "native_language_required" | "learning_language_required"
  >,
): LanguageProfileValidationIssue | undefined {
  const field = FIELD_BY_ROLE[role];
  if (optionId === undefined) {
    return issue(requiredCode, field);
  }
  const failure = lookupForRole(catalogue, optionId, role);
  if (failure === undefined) {
    return undefined;
  }
  return issue(failure, field, [roleArgument(role)]);
}

function uniqueTargetIds(optionIds: readonly string[]): string[] {
  const unique: string[] = [];
  const seen = new Set<string>();
  for (const optionId of optionIds) {
    if (seen.has(optionId)) {
      continue;
    }
    seen.add(optionId);
    unique.push(optionId);
  }
  return unique;
}

function hasDuplicateTargets(optionIds: readonly string[]): boolean {
  const seen = new Set<string>();
  for (const optionId of optionIds) {
    if (seen.has(optionId)) {
      return true;
    }
    seen.add(optionId);
  }
  return false;
}

function collectTargetCatalogueIssues(
  catalogue: ReadonlyMap<string, LanguageProfileCatalogueOption>,
  optionIds: readonly string[],
): LanguageProfileValidationIssue[] {
  let unsupported = false;
  let writingSystem = false;
  for (const optionId of uniqueTargetIds(optionIds)) {
    const failure = lookupForRole(catalogue, optionId, "target");
    if (failure === "writing_system_required") {
      writingSystem = true;
    } else if (failure === "unsupported_language") {
      unsupported = true;
    }
  }
  const issues: LanguageProfileValidationIssue[] = [];
  if (unsupported) {
    issues.push(
      issue("unsupported_language", "targetLanguages", [roleArgument("target")]),
    );
  }
  if (writingSystem) {
    issues.push(
      issue("writing_system_required", "targetLanguages", [roleArgument("target")]),
    );
  }
  return issues;
}

/**
 * Validate a T205 draft against a published catalogue snapshot.
 *
 * Duplicate detection runs before set unique. A successful result discards input
 * target order and returns uniquely sorted option IDs.
 */
export function validateLanguageProfileDraft(
  snapshot: LanguageProfileFormSnapshot,
  catalogueOptions: readonly LanguageProfileCatalogueOption[],
): LanguageProfileValidationResult {
  const catalogue = indexCatalogue(catalogueOptions);
  const issues: LanguageProfileValidationIssue[] = [];

  const nativeIssue = validateSingleRole(
    catalogue,
    snapshot.nativeLanguageOptionId,
    "native",
    "native_language_required",
  );
  if (nativeIssue !== undefined) {
    issues.push(nativeIssue);
  }

  const learningIssue = validateSingleRole(
    catalogue,
    snapshot.learningLanguageOptionId,
    "learning",
    "learning_language_required",
  );
  if (learningIssue !== undefined) {
    issues.push(learningIssue);
  }

  const targetLanguageOptionIds = snapshot.targetLanguageOptionIds;
  if (targetLanguageOptionIds.length === 0) {
    issues.push(issue("target_language_required", "targetLanguages"));
  } else {
    if (hasDuplicateTargets(targetLanguageOptionIds)) {
      issues.push(issue("duplicate_target_language", "targetLanguages"));
    }
    if (targetLanguageOptionIds.length > MAX_TARGET_LANGUAGES) {
      issues.push(issue("target_language_limit_exceeded", "targetLanguages"));
    }
    issues.push(...collectTargetCatalogueIssues(catalogue, targetLanguageOptionIds));
    const nativeLanguageOptionId = snapshot.nativeLanguageOptionId;
    if (
      nativeLanguageOptionId !== undefined &&
      targetLanguageOptionIds.includes(nativeLanguageOptionId)
    ) {
      issues.push(issue("native_language_is_target", "targetLanguages"));
    }
  }

  const nativeLanguageOptionId = snapshot.nativeLanguageOptionId;
  const learningLanguageOptionId = snapshot.learningLanguageOptionId;
  if (
    issues.length > 0 ||
    nativeLanguageOptionId === undefined ||
    learningLanguageOptionId === undefined
  ) {
    return {
      ok: false,
      issues: issues.slice(0, MAX_LANGUAGE_PROFILE_VALIDATION_ISSUES),
    };
  }

  return {
    ok: true,
    selection: {
      nativeLanguageOptionId,
      learningLanguageOptionId,
      targetLanguageOptionIds: uniqueTargetIds(targetLanguageOptionIds).sort(),
    },
    issues: [],
  };
}
