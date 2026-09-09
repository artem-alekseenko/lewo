/**
 * Language-profile form domain state (T205).
 *
 * FR-LS-001 / CL-001: a LanguageSet has one native language, one learning language,
 * and one to five target languages. This module owns that client-local draft.
 * FR-SCR-003: selected option IDs are client-owned local state, not ScreenDocument
 * fields. The module does not import Vue, a router, or a global state library.
 *
 * Untrusted LanguageProfileView payloads are validated at the T034 contract
 * boundary before the draft is replaced. Catalogue/role/script validation remains
 * T206. Submit orchestration remains T211.
 */

import {
  parseLanguageProfileView,
  type ContractParseResult,
  type LanguageProfileView,
} from "@/shared/contracts";

/** Product-approved maximum unique target languages (FR-LS-001 / CL-001). */
export const MAX_TARGET_LANGUAGES = 5;

/** LanguageOptionId bound from the generated contract schema (T034). */
export const LANGUAGE_OPTION_ID_MAX_LENGTH = 128;

export const LANGUAGE_PROFILE_FORM_ROLES = [
  "native",
  "learning",
  "target",
] as const;

export type LanguageProfileFormRole =
  (typeof LANGUAGE_PROFILE_FORM_ROLES)[number];

export type LanguageProfileFormSnapshot = {
  readonly nativeLanguageOptionId: string | undefined;
  readonly learningLanguageOptionId: string | undefined;
  readonly targetLanguageOptionIds: readonly string[];
  readonly observedVersion: number | undefined;
};

/**
 * FR-LS-001 LanguageSet shape: one native, one learning, 1..=5 unique targets.
 * Native-is-target, catalogue support, and writing-system rules remain T206.
 */
export type LanguageSetFormSelections = {
  readonly nativeLanguageOptionId: string;
  readonly learningLanguageOptionId: string;
  readonly targetLanguageOptionIds: readonly string[];
};

export type CompactLanguageProfileFormInput = {
  readonly nativeOptionId: string | undefined;
  readonly learningOptionId: string | undefined;
  readonly targetOptionIds: readonly string[];
};

export type LanguageProfileForm = {
  snapshot(): LanguageProfileFormSnapshot;
  setNativeLanguageOptionId(optionId: string | undefined): boolean;
  setLearningLanguageOptionId(optionId: string | undefined): boolean;
  setTargetLanguageOptionIds(optionIds: readonly string[]): boolean;
  applyRoleSelection(
    role: LanguageProfileFormRole,
    selectedOptionIds: readonly string[],
  ): boolean;
  applyCompactSelection(input: CompactLanguageProfileFormInput): boolean;
  hydrateFromLanguageProfileView(
    value: unknown,
  ): ContractParseResult<LanguageProfileView>;
  languageSetSelections(): LanguageSetFormSelections | undefined;
  clear(): void;
};

type MutableFormState = {
  nativeLanguageOptionId: string | undefined;
  learningLanguageOptionId: string | undefined;
  targetLanguageOptionIds: string[];
  observedVersion: number | undefined;
};

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

export function isLanguageOptionId(value: unknown): value is string {
  return (
    typeof value === "string" &&
    value.length >= 1 &&
    value.length <= LANGUAGE_OPTION_ID_MAX_LENGTH
  );
}

function cloneSnapshot(state: MutableFormState): LanguageProfileFormSnapshot {
  return {
    nativeLanguageOptionId: state.nativeLanguageOptionId,
    learningLanguageOptionId: state.learningLanguageOptionId,
    targetLanguageOptionIds: [...state.targetLanguageOptionIds],
    observedVersion: state.observedVersion,
  };
}

function readOptionIdFromSelectedView(value: unknown): string | undefined {
  if (!isRecord(value)) {
    return undefined;
  }
  return isLanguageOptionId(value.optionId) ? value.optionId : undefined;
}

function readTargetOptionIds(value: unknown): string[] | undefined {
  if (!Array.isArray(value) || value.length < 1 || value.length > MAX_TARGET_LANGUAGES) {
    return undefined;
  }
  const optionIds: string[] = [];
  const seen = new Set<string>();
  for (const item of value) {
    const optionId = readOptionIdFromSelectedView(item);
    if (optionId === undefined || seen.has(optionId)) {
      return undefined;
    }
    seen.add(optionId);
    optionIds.push(optionId);
  }
  return optionIds;
}

function readObservedVersion(value: unknown): number | undefined {
  return typeof value === "number" && Number.isInteger(value) && value >= 0
    ? value
    : undefined;
}

function readProfileFormState(
  view: LanguageProfileView,
): MutableFormState | undefined {
  const nativeLanguageOptionId = readOptionIdFromSelectedView(view.nativeLanguage);
  const learningLanguageOptionId = readOptionIdFromSelectedView(
    view.learningLanguage,
  );
  const targetLanguageOptionIds = readTargetOptionIds(view.targetLanguages);
  const observedVersion = readObservedVersion(view.version);
  if (
    nativeLanguageOptionId === undefined ||
    learningLanguageOptionId === undefined ||
    targetLanguageOptionIds === undefined ||
    observedVersion === undefined
  ) {
    return undefined;
  }
  return {
    nativeLanguageOptionId,
    learningLanguageOptionId,
    targetLanguageOptionIds,
    observedVersion,
  };
}

function replaceState(state: MutableFormState, next: MutableFormState): void {
  state.nativeLanguageOptionId = next.nativeLanguageOptionId;
  state.learningLanguageOptionId = next.learningLanguageOptionId;
  state.targetLanguageOptionIds = [...next.targetLanguageOptionIds];
  state.observedVersion = next.observedVersion;
}

function assignSingleOptionId(
  optionIds: readonly string[],
): { ok: true; optionId: string | undefined } | { ok: false } {
  if (optionIds.length === 0) {
    return { ok: true, optionId: undefined };
  }
  if (optionIds.length !== 1 || !isLanguageOptionId(optionIds[0])) {
    return { ok: false };
  }
  return { ok: true, optionId: optionIds[0] };
}

function assignTargetOptionIds(
  optionIds: readonly string[],
): { ok: true; optionIds: string[] } | { ok: false } {
  const next: string[] = [];
  for (const optionId of optionIds) {
    if (!isLanguageOptionId(optionId)) {
      return { ok: false };
    }
    next.push(optionId);
  }
  return { ok: true, optionIds: next };
}

/**
 * Returns the FR-LS-001 LanguageSet shape when the draft has one native option,
 * one learning option, and 1..=5 unique target option IDs. Does not apply T206
 * catalogue or native-is-target rules.
 */
export function languageSetFormSelections(
  snapshot: LanguageProfileFormSnapshot,
): LanguageSetFormSelections | undefined {
  const nativeLanguageOptionId = snapshot.nativeLanguageOptionId;
  const learningLanguageOptionId = snapshot.learningLanguageOptionId;
  const targetLanguageOptionIds = snapshot.targetLanguageOptionIds;
  if (
    !isLanguageOptionId(nativeLanguageOptionId) ||
    !isLanguageOptionId(learningLanguageOptionId)
  ) {
    return undefined;
  }
  if (
    targetLanguageOptionIds.length < 1 ||
    targetLanguageOptionIds.length > MAX_TARGET_LANGUAGES
  ) {
    return undefined;
  }
  const unique = new Set<string>();
  for (const optionId of targetLanguageOptionIds) {
    if (!isLanguageOptionId(optionId) || unique.has(optionId)) {
      return undefined;
    }
    unique.add(optionId);
  }
  return {
    nativeLanguageOptionId,
    learningLanguageOptionId,
    targetLanguageOptionIds: [...targetLanguageOptionIds],
  };
}

export function createLanguageProfileForm(
  initial?: LanguageProfileFormSnapshot,
): LanguageProfileForm {
  const state: MutableFormState = {
    nativeLanguageOptionId: undefined,
    learningLanguageOptionId: undefined,
    targetLanguageOptionIds: [],
    observedVersion: undefined,
  };

  if (initial !== undefined) {
    const nativeOk =
      initial.nativeLanguageOptionId === undefined ||
      isLanguageOptionId(initial.nativeLanguageOptionId);
    const learningOk =
      initial.learningLanguageOptionId === undefined ||
      isLanguageOptionId(initial.learningLanguageOptionId);
    const targets = assignTargetOptionIds(initial.targetLanguageOptionIds);
    const versionOk =
      initial.observedVersion === undefined ||
      readObservedVersion(initial.observedVersion) === initial.observedVersion;
    if (nativeOk && learningOk && targets.ok && versionOk) {
      state.nativeLanguageOptionId = initial.nativeLanguageOptionId;
      state.learningLanguageOptionId = initial.learningLanguageOptionId;
      state.targetLanguageOptionIds = targets.optionIds;
      state.observedVersion = initial.observedVersion;
    }
  }

  function setNativeLanguageOptionId(optionId: string | undefined): boolean {
    if (optionId === undefined) {
      state.nativeLanguageOptionId = undefined;
      return true;
    }
    if (!isLanguageOptionId(optionId)) {
      return false;
    }
    state.nativeLanguageOptionId = optionId;
    return true;
  }

  function setLearningLanguageOptionId(optionId: string | undefined): boolean {
    if (optionId === undefined) {
      state.learningLanguageOptionId = undefined;
      return true;
    }
    if (!isLanguageOptionId(optionId)) {
      return false;
    }
    state.learningLanguageOptionId = optionId;
    return true;
  }

  function setTargetLanguageOptionIds(optionIds: readonly string[]): boolean {
    const assigned = assignTargetOptionIds(optionIds);
    if (!assigned.ok) {
      return false;
    }
    state.targetLanguageOptionIds = assigned.optionIds;
    return true;
  }

  return {
    snapshot() {
      return cloneSnapshot(state);
    },
    setNativeLanguageOptionId,
    setLearningLanguageOptionId,
    setTargetLanguageOptionIds,
    applyRoleSelection(role, selectedOptionIds) {
      if (role === "target") {
        return setTargetLanguageOptionIds(selectedOptionIds);
      }
      const assigned = assignSingleOptionId(selectedOptionIds);
      if (!assigned.ok) {
        return false;
      }
      if (role === "native") {
        return setNativeLanguageOptionId(assigned.optionId);
      }
      return setLearningLanguageOptionId(assigned.optionId);
    },
    applyCompactSelection(input) {
      const nativeOk =
        input.nativeOptionId === undefined ||
        isLanguageOptionId(input.nativeOptionId);
      const learningOk =
        input.learningOptionId === undefined ||
        isLanguageOptionId(input.learningOptionId);
      const targets = assignTargetOptionIds(input.targetOptionIds);
      if (!nativeOk || !learningOk || !targets.ok) {
        return false;
      }
      state.nativeLanguageOptionId = input.nativeOptionId;
      state.learningLanguageOptionId = input.learningOptionId;
      state.targetLanguageOptionIds = targets.optionIds;
      return true;
    },
    hydrateFromLanguageProfileView(value) {
      const parsed = parseLanguageProfileView(value);
      if (!parsed.ok) {
        return parsed;
      }
      const next = readProfileFormState(parsed.value);
      if (next === undefined) {
        return {
          ok: false,
          issues: [
            {
              path: "",
              message: "LanguageProfileView is missing LanguageSet selections",
            },
          ],
        };
      }
      replaceState(state, next);
      return parsed;
    },
    languageSetSelections() {
      return languageSetFormSelections(cloneSnapshot(state));
    },
    clear() {
      state.nativeLanguageOptionId = undefined;
      state.learningLanguageOptionId = undefined;
      state.targetLanguageOptionIds = [];
      state.observedVersion = undefined;
    },
  };
}
