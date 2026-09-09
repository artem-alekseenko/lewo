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

function validProfileView(): unknown {
  return readFixture("profile/language-profile-view-valid.json");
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
    expect(form.applyRoleSelection("learning", ["es"])).toBe(true);
    expect(form.applyRoleSelection("target", ["de", "ar"])).toBe(true);

    expect(form.snapshot()).toEqual({
      nativeLanguageOptionId: "en",
      learningLanguageOptionId: "es",
      targetLanguageOptionIds: ["de", "ar"],
      observedVersion: undefined,
    });
    expect(form.languageSetSelections()).toEqual({
      nativeLanguageOptionId: "en",
      learningLanguageOptionId: "es",
      targetLanguageOptionIds: ["de", "ar"],
    });
  });

  it("allows native and learning to be equal (FR-LS-008 deferred to T206)", () => {
    const form = createLanguageProfileForm();
    expect(form.applyCompactSelection({
      nativeOptionId: "en",
      learningOptionId: "en",
      targetOptionIds: ["es"],
    })).toBe(true);
    expect(form.languageSetSelections()?.nativeLanguageOptionId).toBe("en");
    expect(form.languageSetSelections()?.learningLanguageOptionId).toBe("en");
  });

  it("keeps native-as-target drafts so T206 can reject them (FR-LS-008)", () => {
    const form = createLanguageProfileForm();
    expect(
      form.applyCompactSelection({
        nativeOptionId: "en",
        learningOptionId: "es",
        targetOptionIds: ["en"],
      }),
    ).toBe(true);
    expect(form.languageSetSelections()).toEqual({
      nativeLanguageOptionId: "en",
      learningLanguageOptionId: "es",
      targetLanguageOptionIds: ["en"],
    });
  });

  it("preserves target input order and does not silently unique or cap (FR-LS-006/007 remain T206)", () => {
    const form = createLanguageProfileForm();
    expect(
      form.setTargetLanguageOptionIds(["de", "ar", "de", "es", "fr", "it"]),
    ).toBe(true);
    expect(form.snapshot().targetLanguageOptionIds).toEqual([
      "de",
      "ar",
      "de",
      "es",
      "fr",
      "it",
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
    expect(form.applyRoleSelection("native", ["en", "es"])).toBe(false);
    expect(form.setTargetLanguageOptionIds(["de", ""])).toBe(false);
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
      learningLanguageOptionId: "es",
      targetLanguageOptionIds: ["de"],
      observedVersion: 1,
    });
    expect(form.languageSetSelections()).toEqual({
      nativeLanguageOptionId: "en",
      learningLanguageOptionId: "es",
      targetLanguageOptionIds: ["de"],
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
    expect(form.setTargetLanguageOptionIds(["de"])).toBe(true);
    const snapshot = form.snapshot();
    (snapshot.targetLanguageOptionIds as string[]).push("ar");
    expect(form.snapshot().targetLanguageOptionIds).toEqual(["de"]);
  });

  it("rejects a compact update that includes an invalid option ID without changing the draft", () => {
    const form = createLanguageProfileForm();
    expect(form.setNativeLanguageOptionId("en")).toBe(true);
    expect(
      form.applyCompactSelection({
        nativeOptionId: "es",
        learningOptionId: "",
        targetOptionIds: ["de"],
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
