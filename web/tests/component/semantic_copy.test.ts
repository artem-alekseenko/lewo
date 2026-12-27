import { describe, expect, it } from "vitest";
import {
  advanceButtonClass,
  backButtonClass,
  confirmButtonClass,
  exitButtonClass,
  readAdvanceAction,
  readConfirmRoleAction,
  readExitOnboardingAction,
  readGoBackAction,
  readLocalizedCopy,
  readSubmitLanguageProfileAction,
  submitButtonClass,
  visibleCopyText,
} from "@/features/onboarding/interface/components/semantic_copy";

describe("semantic copy helpers", () => {
  it("reads bounded LocalizedCopy and resolves catalog text, keeping fallback NFC for missing keys", () => {
    const copy = readLocalizedCopy({
      messageId: "onboarding.roles.heading",
      fallbackText: "Language roles e\u0301",
    });
    expect(copy).toEqual({
      messageId: "onboarding.roles.heading",
      fallbackText: "Language roles e\u0301",
    });
    expect(visibleCopyText(copy!)).toBe("Language roles");
    expect(visibleCopyText(copy!, "ar")).toBe("Language roles");
    expect(visibleCopyText(copy!, "he")).toBe("Language roles");

    const missing = readLocalizedCopy({
      messageId: "copy.untranslated.markup",
      fallbackText: "Language roles e\u0301",
    });
    expect(visibleCopyText(missing!)).toBe("Language roles \u00e9");
  });

  it("rejects incomplete copy and non-advance actions fail-closed", () => {
    expect(readLocalizedCopy({ messageId: "x" })).toBeUndefined();
    expect(readLocalizedCopy({ fallbackText: "x" })).toBeUndefined();
    expect(
      readAdvanceAction({
        actionId: "advance_roles",
        actionType: "submit_language_profile",
        label: { messageId: "action.continue", fallbackText: "Continue" },
        emphasis: "primary",
      }),
    ).toBeUndefined();
    expect(
      readAdvanceAction({
        actionId: "advance_roles",
        actionType: "advance",
        label: { messageId: "action.continue", fallbackText: "Continue" },
        emphasis: "loud",
      }),
    ).toBeUndefined();
  });

  it("maps allowlisted emphasis onto BEM advance modifiers", () => {
    expect(advanceButtonClass("role-explanation", "primary")).toBe(
      "role-explanation__advance role-explanation__advance--primary",
    );
    expect(readAdvanceAction({
      actionId: "advance_roles",
      actionType: "advance",
      label: { messageId: "action.continue", fallbackText: "Continue" },
      emphasis: "quiet",
    })).toMatchObject({ actionType: "advance", emphasis: "quiet" });
  });

  it("reads confirm_role actions and rejects advance as confirm_role", () => {
    expect(
      readConfirmRoleAction({
        actionId: "confirm_learning",
        actionType: "confirm_role",
        label: { messageId: "action.confirm", fallbackText: "Confirm" },
        emphasis: "primary",
      }),
    ).toMatchObject({ actionType: "confirm_role", actionId: "confirm_learning" });
    expect(
      readConfirmRoleAction({
        actionId: "confirm_learning",
        actionType: "advance",
        label: { messageId: "action.confirm", fallbackText: "Confirm" },
        emphasis: "primary",
      }),
    ).toBeUndefined();
    expect(
      confirmButtonClass("learning-language-selector-fallback", "primary"),
    ).toBe(
      "learning-language-selector-fallback__confirm learning-language-selector-fallback__confirm--primary",
    );
  });

  it("reads go_back, submit_language_profile, and exit_onboarding and rejects mismatched types", () => {
    const label = { messageId: "action.back", fallbackText: "Back" };
    expect(
      readGoBackAction({
        actionId: "back_profile",
        actionType: "go_back",
        label,
        emphasis: "secondary",
      }),
    ).toMatchObject({ actionType: "go_back", actionId: "back_profile" });
    expect(
      readGoBackAction({
        actionId: "back_profile",
        actionType: "advance",
        label,
        emphasis: "secondary",
      }),
    ).toBeUndefined();
    expect(
      readSubmitLanguageProfileAction({
        actionId: "submit_profile",
        actionType: "submit_language_profile",
        label: { messageId: "action.submit", fallbackText: "Submit" },
        emphasis: "primary",
      }),
    ).toMatchObject({ actionType: "submit_language_profile" });
    expect(
      readSubmitLanguageProfileAction({
        actionId: "submit_profile",
        actionType: "advance",
        label: { messageId: "action.submit", fallbackText: "Submit" },
        emphasis: "primary",
      }),
    ).toBeUndefined();
    expect(
      readExitOnboardingAction({
        actionId: "exit_onboarding",
        actionType: "exit_onboarding",
        label: { messageId: "action.exit", fallbackText: "Exit" },
        emphasis: "quiet",
      }),
    ).toMatchObject({ actionType: "exit_onboarding" });
    expect(
      readExitOnboardingAction({
        actionId: "exit_onboarding",
        actionType: "submit_language_profile",
        label: { messageId: "action.exit", fallbackText: "Exit" },
        emphasis: "quiet",
      }),
    ).toBeUndefined();
    expect(backButtonClass("language-profile-confirmation", "secondary")).toBe(
      "language-profile-confirmation__back language-profile-confirmation__back--secondary",
    );
    expect(submitButtonClass("language-profile-submission", "primary")).toBe(
      "language-profile-submission__submit language-profile-submission__submit--primary",
    );
    expect(exitButtonClass("submission-fallback", "quiet")).toBe(
      "submission-fallback__exit submission-fallback__exit--quiet",
    );
  });
});
