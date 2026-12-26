import { describe, expect, it } from "vitest";
import {
  catalogHasMessage,
  formatLanguageOptionLabel,
  formatLocalizedCopy,
  formatMessage,
  formatNumber,
  formatProgressLabel,
  formatTargetCount,
  readLocalizedCopyInput,
  resolvePresentationLocale,
} from "@/shared/i18n";

describe("i18n catalogs", () => {
  it("consumes ScreenDocument message IDs and NFC-normalizes visible text, not opaque IDs", () => {
    const copy = readLocalizedCopyInput({
      messageId: "onboarding.roles.heading",
      fallbackText: "Language roles e\u0301",
    });
    expect(copy?.messageId).toBe("onboarding.roles.heading");
    expect(copy?.fallbackText).toBe("Language roles e\u0301");
    expect(formatLocalizedCopy(copy, "en")).toBe("Language roles");

    const missing = readLocalizedCopyInput({
      messageId: "language.xx.name",
      fallbackText: "Name e\u0301",
    });
    expect(missing?.messageId).toBe("language.xx.name");
    expect(formatLocalizedCopy(missing, "en")).toBe("Name \u00e9");
    expect(catalogHasMessage("language.xx.name")).toBe(false);
  });

  it("falls back to NFC fallbackText when catalog placeholders lack arguments", () => {
    const copy = {
      messageId: "progress.label",
      fallbackText: "Step 2 of 6 e\u0301",
    };
    expect(formatLocalizedCopy(copy, "en")).toBe("Step 2 of 6 \u00e9");
  });

  it("formats guided-step counts with locale plural rules and number formatting", () => {
    const copy = {
      messageId: "progress.label",
      fallbackText: "Step 2 of 6",
      arguments: [
        { kind: "integer", name: "current", value: 2 },
        { kind: "integer", name: "total", value: 6 },
      ],
    };
    expect(formatLocalizedCopy(copy, "en")).toBe(
      `Step ${formatNumber(2, "en")} of ${formatNumber(6, "en")}`,
    );
    expect(formatProgressLabel({ current: 2, total: 6, locale: "en", copy })).toBe(
      `Step ${formatNumber(2, "en")} of ${formatNumber(6, "en")}`,
    );
    expect(formatProgressLabel({ current: 2, total: 6, locale: "ar" })).toBe(
      `الخطوة ${formatNumber(2, "ar")} من ${formatNumber(6, "ar")}`,
    );
    expect(formatProgressLabel({ current: 2, total: 6, locale: "he" })).toBe(
      `שלב ${formatNumber(2, "he")} מתוך ${formatNumber(6, "he")}`,
    );
  });

  it("formats target counts with presentation-locale plural categories", () => {
    const one = formatTargetCount(1, "en");
    const many = formatTargetCount(2, "en");
    expect(one).toBe(`${formatNumber(1, "en")} target language`);
    expect(many).toBe(`${formatNumber(2, "en")} target languages`);
    expect(one).not.toBe(many);

    const arabicZero = formatTargetCount(0, "ar");
    const arabicOne = formatTargetCount(1, "ar");
    const arabicTwo = formatTargetCount(2, "ar");
    const arabicFew = formatTargetCount(3, "ar");
    const arabicMany = formatTargetCount(11, "ar");
    expect(arabicZero).toBe("لا توجد لغات مستهدفة");
    expect(arabicOne).toBe("لغة مستهدفة واحدة");
    expect(arabicTwo).toBe("لغتان مستهدفتان");
    expect(arabicFew).toBe(`${formatNumber(3, "ar")} لغات مستهدفة`);
    expect(arabicMany).toBe(`${formatNumber(11, "ar")} لغة مستهدفة`);
    expect(new Set([arabicZero, arabicOne, arabicTwo, arabicFew, arabicMany]).size).toBe(
      5,
    );

    expect(formatTargetCount(1, "he")).toBe("שפת יעד אחת");
    expect(formatTargetCount(2, "he")).toBe("שתי שפות יעד");
    expect(formatTargetCount(3, "he")).toBe(`${formatNumber(3, "he")} שפות יעד`);

    expect(formatNumber(1234, "en")).toBe(new Intl.NumberFormat("en").format(1234));
    expect(formatNumber(1234, "ar")).toBe(new Intl.NumberFormat("ar").format(1234));
  });

  it("shows a localized name and an autonym when both exist and differ", () => {
    const russianInEnglish = formatLanguageOptionLabel({
      displayName: {
        messageId: "language.ru.name",
        fallbackText: "RU",
      },
      nativeName: "Русский",
      locale: "en",
    });
    expect(russianInEnglish).toEqual({ name: "Russian", autonym: "Русский" });

    const catalogueKey = formatLanguageOptionLabel({
      displayName: {
        messageId: "language.ru",
        fallbackText: "Русский",
      },
      nativeName: "Русский",
      locale: "en",
    });
    expect(catalogueKey).toEqual({ name: "Russian", autonym: "Русский" });
    expect(
      formatLanguageOptionLabel({
        displayName: {
          messageId: "language.sr_latn",
          fallbackText: "Srpski",
        },
        nativeName: "Srpski",
        locale: "ar",
      }),
    ).toEqual({ name: "الصربية (اللاتينية)", autonym: "Srpski" });
    expect(
      formatLanguageOptionLabel({
        displayName: {
          messageId: "language.sr_cyrl",
          fallbackText: "Српски",
        },
        nativeName: "Српски",
        locale: "he",
      }),
    ).toEqual({ name: "סרבית (קירילית)", autonym: "Српски" });

    const englishInEnglish = formatLanguageOptionLabel({
      displayName: {
        messageId: "language.en.name",
        fallbackText: "EN",
      },
      nativeName: "English",
      locale: "en",
    });
    expect(englishInEnglish).toEqual({ name: "English" });

    const composed = formatLanguageOptionLabel({
      displayName: {
        messageId: "language.xx.name",
        fallbackText: "Name e\u0301",
      },
      nativeName: "Autonym e\u0301",
      locale: "en",
    });
    expect(composed).toEqual({ name: "Name \u00e9", autonym: "Autonym \u00e9" });
  });

  it("resolves requested tags onto catalog locales and interpolates text arguments", () => {
    expect(resolvePresentationLocale("ar-EG")).toBe("ar");
    expect(resolvePresentationLocale("he-IL")).toBe("he");
    expect(resolvePresentationLocale("zz")).toBe("en");
    expect(
      formatMessage("validation.writing_system_required", {
        locale: "en",
        arguments: [{ kind: "text", name: "role", value: "learning e\u0301" }],
        fallbackText: "Choose a writing system.",
      }),
    ).toBe("Choose a writing system for learning \u00e9.");
  });

  it("rejects overlong or duplicate ScreenDocument message arguments fail-closed", () => {
    expect(
      readLocalizedCopyInput({
        messageId: "progress.label",
        fallbackText: "x",
        arguments: [
          { kind: "integer", name: "current", value: 1 },
          { kind: "integer", name: "current", value: 2 },
        ],
      }),
    ).toBeUndefined();
    expect(
      readLocalizedCopyInput({
        messageId: "",
        fallbackText: "x",
      }),
    ).toBeUndefined();
  });
});
