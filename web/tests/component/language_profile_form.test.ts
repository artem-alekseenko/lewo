import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import {
  createLanguageProfileForm,
  isLanguageOptionId,
  LANGUAGE_OPTION_ID_MAX_LENGTH,
  languageSetFormSelections,
  MAX_TARGET_LANGUAGES,
} from "@/features/onboarding/domain/language_profile_form";
import { parseLanguageProfileView } from "@/shared/contracts";

const FIXTURES_ROOT = join(
  import.meta.dirname,
  "../../../specs/001-language-profile-onboarding/contracts/fixtures/v1",
);

function readFixture(relativePath: string): unknown {
  return JSON.parse(readFileSync(join(FIXTURES_ROOT, relativePath), "utf8"));
}

function catalogueLanguageView(tag: string, nameKey: string): unknown {
  return {
    optionId: tag,
    tag,
    direction: "ltr",
    supportStatus: "supported",
    displayName: {
      messageId: `language.${nameKey}.name`,
      fallbackText: tag.toUpperCase(),
    },
  };
}

/**
 * The contract fixture keeps its own languages; the test puts catalogue
 * languages (feature 030) in its learning and target roles.
 */
function validProfileView(): unknown {
  const fixture = readFixture("profile/language-profile-view-valid.json");
  return {
    ...(fixture as Record<string, unknown>),
    learningLanguage: catalogueLanguageView("ru", "ru"),
    targetLanguages: [catalogueLanguageView("sr-Latn", "sr_latn")],
  };
}

describe("language profile form domain state", () => {
  it("starts empty for first-save onboarding (FR-LS-001, FR-SCR-003)", () => {
    const form = createLanguageProfileForm();
    expect(form.snapshot()).toEqual({
      nativeLanguageOptionId: undefined,
      learningLanguageOptionId: undefined,
      targetLanguageOptionIds: [],
      observedVersion: undefined,
    });
    expect(form.languageSetSelections()).toBeUndefined();
  });

  it("applies guided role selections independently without ScreenDocument fields", () => {
    const form = createLanguageProfileForm();

    expect(form.applyRoleSelection("native", ["en"])).toBe(true);
    expect(form.applyRoleSelection("learning", ["ru"])).toBe(true);
    expect(form.applyRoleSelection("target", ["sr-Cyrl", "sr-Latn"])).toBe(true);

    expect(form.snapshot()).toEqual({
      nativeLanguageOptionId: "en",
      learningLanguageOptionId: "ru",
      targetLanguageOptionIds: ["sr-Cyrl", "sr-Latn"],
      observedVersion: undefined,
    });
    expect(form.languageSetSelections()).toEqual({
      nativeLanguageOptionId: "en",
      learningLanguageOptionId: "ru",
      targetLanguageOptionIds: ["sr-Cyrl", "sr-Latn"],
    });
  });

  it("allows native and learning to be equal (FR-LS-008 deferred to T206)", () => {
    const form = createLanguageProfileForm();
    expect(form.applyCompactSelection({
      nativeOptionId: "en",
      learningOptionId: "en",
      targetOptionIds: ["ru"],
    })).toBe(true);
    expect(form.languageSetSelections()?.nativeLanguageOptionId).toBe("en");
    expect(form.languageSetSelections()?.learningLanguageOptionId).toBe("en");
  });

  it("keeps native-as-target drafts so T206 can reject them (FR-LS-008)", () => {
    const form = createLanguageProfileForm();
    expect(
      form.applyCompactSelection({
        nativeOptionId: "en",
        learningOptionId: "ru",
        targetOptionIds: ["en"],
      }),
    ).toBe(true);
    expect(form.languageSetSelections()).toEqual({
      nativeLanguageOptionId: "en",
      learningLanguageOptionId: "ru",
      targetLanguageOptionIds: ["en"],
    });
  });

  it("preserves target input order and does not silently unique or cap (FR-LS-006/007 remain T206)", () => {
    const form = createLanguageProfileForm();
    expect(
      form.setTargetLanguageOptionIds(["sr-Cyrl", "sr-Latn", "sr-Cyrl", "ru", "sr", "en"]),
    ).toBe(true);
    expect(form.snapshot().targetLanguageOptionIds).toEqual([
      "sr-Cyrl",
      "sr-Latn",
      "sr-Cyrl",
      "ru",
      "sr",
      "en",
    ]);
    expect(form.languageSetSelections()).toBeUndefined();
    expect(MAX_TARGET_LANGUAGES).toBe(5);
  });

  it("rejects out-of-contract option IDs without mutating prior local state", () => {
    const form = createLanguageProfileForm();
    expect(form.setNativeLanguageOptionId("en")).toBe(true);
    expect(form.setNativeLanguageOptionId("")).toBe(false);
    expect(
      form.setNativeLanguageOptionId("x".repeat(LANGUAGE_OPTION_ID_MAX_LENGTH + 1)),
    ).toBe(false);
    expect(form.applyRoleSelection("native", ["en", "ru"])).toBe(false);
    expect(form.setTargetLanguageOptionIds(["sr-Latn", ""])).toBe(false);
    expect(form.snapshot().nativeLanguageOptionId).toBe("en");
    expect(form.snapshot().targetLanguageOptionIds).toEqual([]);
    expect(isLanguageOptionId("en")).toBe(true);
    expect(isLanguageOptionId("")).toBe(false);
  });

  it("hydrates from a T034-validated LanguageProfileView and keeps observedVersion", () => {
    const form = createLanguageProfileForm();
    const parsed = parseLanguageProfileView(validProfileView());
    expect(parsed.ok).toBe(true);

    const result = form.hydrateFromLanguageProfileView(validProfileView());
    expect(result.ok).toBe(true);
    expect(form.snapshot()).toEqual({
      nativeLanguageOptionId: "en",
      learningLanguageOptionId: "ru",
      targetLanguageOptionIds: ["sr-Latn"],
      observedVersion: 1,
    });
    expect(form.languageSetSelections()).toEqual({
      nativeLanguageOptionId: "en",
      learningLanguageOptionId: "ru",
      targetLanguageOptionIds: ["sr-Latn"],
    });
  });

  it("leaves the draft unchanged when LanguageProfileView contract parse fails", () => {
    const form = createLanguageProfileForm();
    expect(form.setNativeLanguageOptionId("en")).toBe(true);

    const result = form.hydrateFromLanguageProfileView({ version: 1 });
    expect(result.ok).toBe(false);
    expect(form.snapshot()).toEqual({
      nativeLanguageOptionId: "en",
      learningLanguageOptionId: undefined,
      targetLanguageOptionIds: [],
      observedVersion: undefined,
    });
  });

  it("does not mutate internal state through a returned snapshot", () => {
    const form = createLanguageProfileForm();
    expect(form.setTargetLanguageOptionIds(["sr-Latn"])).toBe(true);
    const snapshot = form.snapshot();
    (snapshot.targetLanguageOptionIds as string[]).push("sr-Cyrl");
    expect(form.snapshot().targetLanguageOptionIds).toEqual(["sr-Latn"]);
  });

  it("rejects a compact update that includes an invalid option ID without changing the draft", () => {
    const form = createLanguageProfileForm();
    expect(form.setNativeLanguageOptionId("en")).toBe(true);
    expect(
      form.applyCompactSelection({
        nativeOptionId: "ru",
        learningOptionId: "",
        targetOptionIds: ["sr-Latn"],
      }),
    ).toBe(false);
    expect(form.snapshot().nativeLanguageOptionId).toBe("en");
    expect(form.snapshot().learningLanguageOptionId).toBeUndefined();
  });

  it("clears local selections including observedVersion", () => {
    const form = createLanguageProfileForm();
    expect(form.hydrateFromLanguageProfileView(validProfileView()).ok).toBe(true);
    form.clear();
    expect(form.snapshot()).toEqual({
      nativeLanguageOptionId: undefined,
      learningLanguageOptionId: undefined,
      targetLanguageOptionIds: [],
      observedVersion: undefined,
    });
    expect(languageSetFormSelections(form.snapshot())).toBeUndefined();
  });

  it("does not import Vue, a router, a global store, or AJV in the domain module", () => {
    const source = readFileSync(
      "src/features/onboarding/domain/language_profile_form.ts",
      "utf8",
    );
    expect(source).not.toMatch(/vue-router|pinia|vuex|redux/i);
    expect(source).not.toMatch(/\bfrom\s+["']vue["']/);
    expect(source).not.toMatch(/\bfrom\s+["']ajv["']/);
    expect(source).not.toMatch(/\beval\s*\(|new Function\s*\(/);
    expect(source).toMatch(/parseLanguageProfileView/);
    expect(source).toMatch(/FR-LS-001/);
    expect(source).toMatch(/FR-SCR-003/);
  });
});
