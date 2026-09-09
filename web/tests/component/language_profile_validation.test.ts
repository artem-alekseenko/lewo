import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import {
  createLanguageProfileForm,
  MAX_TARGET_LANGUAGES,
} from "@/features/onboarding/domain/language_profile_form";
import {
  LANGUAGE_PROFILE_VALIDATION_ISSUE_CODES,
  MAX_LANGUAGE_PROFILE_VALIDATION_ISSUES,
  validateLanguageProfileDraft,
  type LanguageProfileCatalogueOption,
  type LanguageProfileValidationIssue,
} from "@/features/onboarding/domain/language_profile_validation";

function catalogueOption(
  optionId: string,
  overrides: Partial<LanguageProfileCatalogueOption> = {},
): LanguageProfileCatalogueOption {
  return {
    optionId,
    supportedRoles: ["native", "learning", "target"],
    supportStatus: "supported",
    requiresExplicitScript: false,
    ...overrides,
  };
}

const CATALOGUE: readonly LanguageProfileCatalogueOption[] = [
  catalogueOption("en"),
  catalogueOption("es"),
  catalogueOption("de"),
  catalogueOption("ar"),
  catalogueOption("fr"),
  catalogueOption("it"),
  catalogueOption("pt"),
  catalogueOption("zh-Hans", { supportedRoles: ["target"] }),
  catalogueOption("zh", { requiresExplicitScript: true }),
  catalogueOption("retired", {
    supportStatus: "unsupported_for_new_selection",
  }),
  catalogueOption("learn-only", { supportedRoles: ["learning"] }),
];

function issueCodes(
  issues: readonly LanguageProfileValidationIssue[],
): readonly string[] {
  return issues.map((issue) => issue.code);
}

describe("language profile normalized local validation", () => {
  it("accepts a complete LanguageSet and sorts targets as a set (FR-LS-007..008)", () => {
    const form = createLanguageProfileForm();
    expect(
      form.applyCompactSelection({
        nativeOptionId: "en",
        learningOptionId: "es",
        targetOptionIds: ["de", "ar"],
      }),
    ).toBe(true);

    const result = validateLanguageProfileDraft(form.snapshot(), CATALOGUE);
    expect(result).toEqual({
      ok: true,
      selection: {
        nativeLanguageOptionId: "en",
        learningLanguageOptionId: "es",
        targetLanguageOptionIds: ["ar", "de"],
      },
      issues: [],
    });
  });

  it("treats target order as non-semantic after a valid save (normalized set)", () => {
    const formA = createLanguageProfileForm();
    const formB = createLanguageProfileForm();
    expect(
      formA.applyCompactSelection({
        nativeOptionId: "en",
        learningOptionId: "es",
        targetOptionIds: ["de", "ar", "fr"],
      }),
    ).toBe(true);
    expect(
      formB.applyCompactSelection({
        nativeOptionId: "en",
        learningOptionId: "es",
        targetOptionIds: ["fr", "ar", "de"],
      }),
    ).toBe(true);

    const a = validateLanguageProfileDraft(formA.snapshot(), CATALOGUE);
    const b = validateLanguageProfileDraft(formB.snapshot(), CATALOGUE);
    expect(a.ok).toBe(true);
    expect(b.ok).toBe(true);
    if (a.ok && b.ok) {
      expect(a.selection).toEqual(b.selection);
    }
  });

  it("allows native and learning to be equal and learning among targets (FR-LS-008)", () => {
    const form = createLanguageProfileForm();
    expect(
      form.applyCompactSelection({
        nativeOptionId: "en",
        learningOptionId: "en",
        targetOptionIds: ["es"],
      }),
    ).toBe(true);
    expect(validateLanguageProfileDraft(form.snapshot(), CATALOGUE).ok).toBe(
      true,
    );

    expect(
      form.applyCompactSelection({
        nativeOptionId: "en",
        learningOptionId: "es",
        targetOptionIds: ["es"],
      }),
    ).toBe(true);
    expect(validateLanguageProfileDraft(form.snapshot(), CATALOGUE).ok).toBe(
      true,
    );
  });

  it("accepts five unique targets and rejects a sixth (FM-LS-001)", () => {
    const form = createLanguageProfileForm();
    expect(
      form.applyCompactSelection({
        nativeOptionId: "en",
        learningOptionId: "es",
        targetOptionIds: ["de", "ar", "fr", "it", "pt"],
      }),
    ).toBe(true);
    expect(validateLanguageProfileDraft(form.snapshot(), CATALOGUE).ok).toBe(
      true,
    );

    expect(
      form.setTargetLanguageOptionIds(["de", "ar", "fr", "it", "pt", "zh-Hans"]),
    ).toBe(true);
    const result = validateLanguageProfileDraft(form.snapshot(), CATALOGUE);
    expect(result.ok).toBe(false);
    expect(issueCodes(result.issues)).toEqual(["target_language_limit_exceeded"]);
    expect(MAX_TARGET_LANGUAGES).toBe(5);
  });

  it("returns target_language_required for an empty target set (FR-LS-007, FM-LS-001)", () => {
    const form = createLanguageProfileForm();
    expect(form.setNativeLanguageOptionId("en")).toBe(true);
    expect(form.setLearningLanguageOptionId("es")).toBe(true);

    const result = validateLanguageProfileDraft(form.snapshot(), CATALOGUE);
    expect(result.ok).toBe(false);
    expect(result.issues).toEqual([
      {
        code: "target_language_required",
        field: "targetLanguages",
        messageId: "validation.target_language_required",
      },
    ]);
  });

  it("returns duplicate_target_language before unique (FR-LS-007, FM-LS-001)", () => {
    const form = createLanguageProfileForm();
    expect(
      form.applyCompactSelection({
        nativeOptionId: "en",
        learningOptionId: "es",
        targetOptionIds: ["de", "ar", "de"],
      }),
    ).toBe(true);

    const result = validateLanguageProfileDraft(form.snapshot(), CATALOGUE);
    expect(result.ok).toBe(false);
    expect(issueCodes(result.issues)).toEqual(["duplicate_target_language"]);
  });

  it("returns native_language_is_target without mutating the T205 draft (FR-LS-008, FM-LS-002)", () => {
    const form = createLanguageProfileForm();
    expect(
      form.applyCompactSelection({
        nativeOptionId: "en",
        learningOptionId: "es",
        targetOptionIds: ["en"],
      }),
    ).toBe(true);

    const result = validateLanguageProfileDraft(form.snapshot(), CATALOGUE);
    expect(result.ok).toBe(false);
    expect(result.issues).toEqual([
      {
        code: "native_language_is_target",
        field: "targetLanguages",
        messageId: "validation.native_language_is_target",
      },
    ]);
    expect(form.snapshot().targetLanguageOptionIds).toEqual(["en"]);
  });

  it("returns unsupported_language for unknown, role-unsupported, and retired options (FR-LS-009, FM-LS-003)", () => {
    const form = createLanguageProfileForm();
    expect(
      form.applyCompactSelection({
        nativeOptionId: "unknown",
        learningOptionId: "zh-Hans",
        targetOptionIds: ["retired"],
      }),
    ).toBe(true);

    const result = validateLanguageProfileDraft(form.snapshot(), CATALOGUE);
    expect(result.ok).toBe(false);
    expect(result.issues).toEqual([
      {
        code: "unsupported_language",
        field: "nativeLanguage",
        messageId: "validation.unsupported_language",
        arguments: [{ kind: "text", name: "role", value: "native" }],
      },
      {
        code: "unsupported_language",
        field: "learningLanguage",
        messageId: "validation.unsupported_language",
        arguments: [{ kind: "text", name: "role", value: "learning" }],
      },
      {
        code: "unsupported_language",
        field: "targetLanguages",
        messageId: "validation.unsupported_language",
        arguments: [{ kind: "text", name: "role", value: "target" }],
      },
    ]);
  });

  it("returns writing_system_required before unsupported for script-ambiguous options (FR-LS-010, FM-LS-003)", () => {
    const form = createLanguageProfileForm();
    expect(
      form.applyCompactSelection({
        nativeOptionId: "zh",
        learningOptionId: "en",
        targetOptionIds: ["es"],
      }),
    ).toBe(true);

    const result = validateLanguageProfileDraft(form.snapshot(), CATALOGUE);
    expect(result.ok).toBe(false);
    expect(result.issues).toEqual([
      {
        code: "writing_system_required",
        field: "nativeLanguage",
        messageId: "validation.writing_system_required",
        arguments: [{ kind: "text", name: "role", value: "native" }],
      },
    ]);

    expect(
      form.applyCompactSelection({
        nativeOptionId: "en",
        learningOptionId: "es",
        targetOptionIds: ["zh"],
      }),
    ).toBe(true);
    const targetResult = validateLanguageProfileDraft(form.snapshot(), CATALOGUE);
    expect(targetResult.ok).toBe(false);
    expect(issueCodes(targetResult.issues)).toEqual(["writing_system_required"]);
    expect(targetResult.issues[0]?.field).toBe("targetLanguages");
  });

  it("collects independent draft issues including missing native and learning", () => {
    const form = createLanguageProfileForm();
    const result = validateLanguageProfileDraft(form.snapshot(), CATALOGUE);
    expect(result.ok).toBe(false);
    expect(issueCodes(result.issues)).toEqual([
      "native_language_required",
      "learning_language_required",
      "target_language_required",
    ]);
  });

  it("reports duplicate, over-limit, unsupported, and native-as-target together", () => {
    const form = createLanguageProfileForm();
    expect(
      form.applyCompactSelection({
        nativeOptionId: "en",
        learningOptionId: "es",
        targetOptionIds: ["en", "xx", "de", "ar", "fr", "en"],
      }),
    ).toBe(true);

    const result = validateLanguageProfileDraft(form.snapshot(), CATALOGUE);
    expect(result.ok).toBe(false);
    expect(issueCodes(result.issues)).toEqual([
      "duplicate_target_language",
      "target_language_limit_exceeded",
      "unsupported_language",
      "native_language_is_target",
    ]);
    expect(result.issues.length).toBeLessThanOrEqual(
      MAX_LANGUAGE_PROFILE_VALIDATION_ISSUES,
    );
  });

  it("does not treat a script-qualified option as writing_system_required", () => {
    const form = createLanguageProfileForm();
    expect(
      form.applyCompactSelection({
        nativeOptionId: "en",
        learningOptionId: "es",
        targetOptionIds: ["zh-Hans"],
      }),
    ).toBe(true);
    expect(validateLanguageProfileDraft(form.snapshot(), CATALOGUE).ok).toBe(
      true,
    );
  });

  it("does not mutate the snapshot target array while sorting a valid set", () => {
    const form = createLanguageProfileForm();
    expect(
      form.applyCompactSelection({
        nativeOptionId: "en",
        learningOptionId: "es",
        targetOptionIds: ["de", "ar"],
      }),
    ).toBe(true);
    const snapshot = form.snapshot();
    const result = validateLanguageProfileDraft(snapshot, CATALOGUE);
    expect(result.ok).toBe(true);
    expect(snapshot.targetLanguageOptionIds).toEqual(["de", "ar"]);
  });

  it("covers the closed ProfileValidationIssue code union used by local validation", () => {
    expect(LANGUAGE_PROFILE_VALIDATION_ISSUE_CODES).toEqual([
      "native_language_required",
      "learning_language_required",
      "native_language_is_target",
      "target_language_required",
      "target_language_limit_exceeded",
      "duplicate_target_language",
      "unsupported_language",
      "writing_system_required",
    ]);
  });

  it("does not import Vue, a router, a global store, or AJV in the domain module", () => {
    const source = readFileSync(
      "src/features/onboarding/domain/language_profile_validation.ts",
      "utf8",
    );
    expect(source).not.toMatch(/vue-router|pinia|vuex|redux/i);
    expect(source).not.toMatch(/\bfrom\s+["']vue["']/);
    expect(source).not.toMatch(/\bfrom\s+["']ajv["']/);
    expect(source).not.toMatch(/\beval\s*\(|new Function\s*\(/);
    expect(source).toMatch(/FR-LS-007/);
    expect(source).toMatch(/FM-LS-001/);
    expect(source).toMatch(/language_profile_form/);
  });
});
