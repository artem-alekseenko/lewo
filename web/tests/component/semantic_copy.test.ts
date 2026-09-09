import { describe, expect, it } from "vitest";
import {
  advanceButtonClass,
  confirmButtonClass,
  readAdvanceAction,
  readConfirmRoleAction,
  readLocalizedCopy,
  visibleCopyText,
} from "@/features/onboarding/interface/components/semantic_copy";

describe("semantic copy helpers", () => {
  it("reads bounded LocalizedCopy and NFC-normalizes visible fallback text", () => {
    const copy = readLocalizedCopy({
      messageId: "onboarding.roles.heading",
      fallbackText: "Language roles e\u0301",
    });
    expect(copy).toEqual({
      messageId: "onboarding.roles.heading",
      fallbackText: "Language roles e\u0301",
    });
    expect(visibleCopyText(copy!)).toBe("Language roles \u00e9");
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
});
