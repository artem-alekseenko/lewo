/**
 * Post-onboarding entry to the vocabulary view (T043, research R9, R10).
 *
 * The vocabulary view is shown only when both hold:
 * - the vocabulary API is mounted. While `LEWO_VOCABULARY_ENABLED` is off the
 *   server answers every `/api/v1/vocabulary/*` path, for any method, with
 *   `404 not_found` (R9). The probe is a side-effect-free `GET` on the lookup
 *   path: a mounted POST-only route answers `405`. A `404`, a server error or
 *   a transport/auth failure counts as unavailable (fail-closed);
 * - the user completed onboarding: `GET /api/v1/language-profile` returns a
 *   valid LanguageProfileView. A missing profile keeps the user in onboarding.
 *
 * Everything else keeps the existing onboarding view, so a disabled flag
 * leaves the application unchanged.
 */

import type { AuthenticatedApiClient } from "@/shared/contracts/api_client";
import { formatLocalizedCopy } from "@/shared/i18n";
import { getLanguageProfile } from "@/features/onboarding/infrastructure/profile_api";
import type { LanguageTag } from "../domain/vocabulary_contract";
import { VOCABULARY_LOOKUPS_PATH } from "../infrastructure/vocabulary_api";

export type VocabularyHomeLanguage = {
  readonly tag: LanguageTag;
  readonly name: string;
  readonly autonym: string;
  readonly direction: "ltr" | "rtl";
};

export type VocabularyHome = {
  readonly accountBindingId: string;
  /** LanguageSet in profile order: native, learning, targets. */
  readonly languages: readonly VocabularyHomeLanguage[];
  readonly learningLanguage: LanguageTag;
};

/** True only when the vocabulary routes are mounted (R9). */
export async function probeVocabularyAvailable(api: AuthenticatedApiClient): Promise<boolean> {
  let response: Response;
  try {
    response = await api.request(VOCABULARY_LOOKUPS_PATH, {
      method: "GET",
      headers: { Accept: "application/json" },
    });
  } catch {
    return false;
  }
  return response.status !== 404 && response.status < 500;
}

function homeLanguage(value: unknown, locale?: string): VocabularyHomeLanguage | undefined {
  if (typeof value !== "object" || value === null) {
    return undefined;
  }
  const option = value as Record<string, unknown>;
  if (typeof option.tag !== "string") {
    return undefined;
  }
  const name = formatLocalizedCopy(option.displayName, locale) || option.tag;
  const autonym = typeof option.nativeName === "string" ? option.nativeName : name;
  return {
    tag: option.tag,
    name,
    autonym,
    direction: option.direction === "rtl" ? "rtl" : "ltr",
  };
}

/** Map a schema-validated LanguageProfileView to the vocabulary LanguageSet. */
export function vocabularyHomeFromProfile(
  profile: Record<string, unknown>,
  locale?: string,
): VocabularyHome | undefined {
  const targets = Array.isArray(profile.targetLanguages) ? profile.targetLanguages : [];
  const languages: VocabularyHomeLanguage[] = [];
  for (const option of [profile.nativeLanguage, profile.learningLanguage, ...targets]) {
    const language = homeLanguage(option, locale);
    if (language === undefined) {
      return undefined;
    }
    if (!languages.some((item) => item.tag === language.tag)) {
      languages.push(language);
    }
  }
  const learning = homeLanguage(profile.learningLanguage, locale);
  if (typeof profile.accountBindingId !== "string" || learning === undefined) {
    return undefined;
  }
  return { accountBindingId: profile.accountBindingId, languages, learningLanguage: learning.tag };
}

/**
 * Resolve the vocabulary home, or `undefined` when onboarding must stay shown
 * (vocabulary unavailable, onboarding incomplete, or any failure).
 */
export async function resolveVocabularyHome(
  api: AuthenticatedApiClient,
  locale?: string,
): Promise<VocabularyHome | undefined> {
  if (!(await probeVocabularyAvailable(api))) {
    return undefined;
  }
  try {
    const result = await getLanguageProfile(api);
    return result.ok ? vocabularyHomeFromProfile(result.profile, locale) : undefined;
  } catch {
    return undefined;
  }
}
