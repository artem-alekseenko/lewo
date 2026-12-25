/**
 * Playwright localization / RTL / NFC / script / region e2e (T240,
 * AC-US5-003/004, FR-LS-011, quickstart §9).
 *
 * Runs against the composed Vue application and guided_server started with
 * `cargo run -p api_runtime --bin guided_server`. Auth uses T188
 * FakeAuthTokenProvider via the explicit T193 test composition.
 */
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test, type Page, type Request } from "@playwright/test";
import { FAKE_AUTH_TOKEN } from "../../src/app/auth/fake_auth_token_provider";
import { installEligibleAccountPolicy } from "./account-policy-fixture";
import {
  GUIDED_SERVER_COMMAND,
  startGuidedServer,
  type GuidedServerHandle,
} from "./guided-server";

const REVIEWED_CATALOGUE_PATH = join(
  dirname(fileURLToPath(import.meta.url)),
  "../../../backend/bootstrap/language-catalogue/catalogue.json",
);

const SCREEN_RESOLVE_PATH = "/api/v1/onboarding/screen-documents:resolve";
const LANGUAGE_PROFILE_PATH = "/api/v1/language-profile";
const LANGUAGE_PROFILE_MUTATIONS_PATH = "/api/v1/language-profile/mutations";

type ReviewedCatalogueOption = {
  readonly languageOptionId: string;
  readonly languageSubtag: string;
  readonly scriptSubtag: string | null;
  readonly regionSubtag: string | null;
  readonly bcp47Tag: string;
  readonly direction: "ltr" | "rtl";
  readonly localizedNameKey: string;
  readonly autonymNfc: string;
};

type PresentationLocale = "en" | "ar" | "he";

/**
 * Independent i18n catalog literals (T236 `catalogs.ts` / FR-A11Y-006).
 * Not derived from `formatLanguageOptionLabel` at runtime.
 */
const LOCALIZED_DISPLAY_NAMES = {
  en: {
    en: "English",
    ru: "Russian",
    sr: "Serbian",
    sr_cyrl: "Serbian (Cyrillic)",
    sr_latn: "Serbian (Latin)",
  },
  ar: {
    en: "الإنجليزية",
    ru: "الروسية",
    sr: "الصربية",
    sr_cyrl: "الصربية (السيريلية)",
    sr_latn: "الصربية (اللاتينية)",
  },
  he: {
    en: "אנגלית",
    ru: "רוסית",
    sr: "סרבית",
    sr_cyrl: "סרבית (קירילית)",
    sr_latn: "סרבית (לטינית)",
  },
} as const;

/**
 * Independent plural/number copy for `onboarding.target.count` (FR-A11Y-010).
 * Literals are not produced by `formatTargetCount`. Arabic 3 uses the few form
 * with an interpolated Arabic-locale formatted integer from `Intl.NumberFormat`
 * using the same `ar` decimal options as `formatNumber`. That integer is
 * evaluated in the page: Node ICU (Latin "3") is not WebKit's `ar` numbering
 * (Arabic-Indic "٣"), and FR-A11Y-010 requires the presentation locale's
 * user-agent number formatting.
 */
const TARGET_COUNT_COPY = {
  en: {
    1: "1 target language",
    2: "2 target languages",
  },
  ar: {
    1: "لغة مستهدفة واحدة",
    2: "لغتان مستهدفتان",
  },
  he: {
    1: "שפת יעד אחת",
    2: "שתי שפות יעד",
    3: "3 שפות יעד",
  },
} as const;

type DisplayNameKey = keyof typeof LOCALIZED_DISPLAY_NAMES.en;

type ReviewedCatalogue = {
  readonly options: readonly ReviewedCatalogueOption[];
};

type CatalogLanguage = {
  readonly optionId?: string;
  readonly tag?: string;
  readonly script?: string;
  readonly region?: string;
  readonly direction?: string;
  readonly nativeName?: string;
  readonly requiresExplicitScript?: boolean;
};

type ScreenDocumentBody = {
  readonly locale?: string;
  readonly direction?: string;
  readonly catalog?: { readonly languages?: readonly CatalogLanguage[] };
  readonly currentProfile?: {
    readonly nativeLanguage?: SelectedOptionView;
    readonly learningLanguage?: SelectedOptionView;
    readonly targetLanguages?: readonly SelectedOptionView[];
  };
};

type SelectedOptionView = {
  readonly optionId?: string;
  readonly tag?: string;
  readonly script?: string;
  readonly region?: string;
  readonly direction?: string;
  readonly nativeName?: string;
};

const CATALOGUE = JSON.parse(
  readFileSync(REVIEWED_CATALOGUE_PATH, "utf8"),
) as ReviewedCatalogue;

function optionForTag(tag: string): ReviewedCatalogueOption {
  const option = CATALOGUE.options.find((entry) => entry.bcp47Tag === tag);
  if (option === undefined) {
    throw new Error(`reviewed catalogue is missing bcp47Tag ${tag}`);
  }
  return option;
}

/**
 * The five catalogue options (feature 030). No catalogue language is
 * right-to-left: right-to-left reading is covered by the `ar` and `he`
 * interface locales, which are not product languages.
 */
const ENGLISH = optionForTag("en");
const RUSSIAN = optionForTag("ru");
const SR = optionForTag("sr");
const SR_CYRL = optionForTag("sr-Cyrl");
const SR_LATN = optionForTag("sr-Latn");
const CATALOGUE_LANGUAGE_OPTIONS = [ENGLISH, RUSSIAN, SR, SR_CYRL, SR_LATN] as const;

function displayNameKey(option: ReviewedCatalogueOption): DisplayNameKey {
  const key = option.localizedNameKey.replace(/^language\./, "");
  if (!Object.hasOwn(LOCALIZED_DISPLAY_NAMES.en, key)) {
    throw new Error(`no independent display-name fixture for ${option.localizedNameKey}`);
  }
  return key as DisplayNameKey;
}

function localizedDisplayName(
  option: ReviewedCatalogueOption,
  locale: PresentationLocale,
): string {
  return LOCALIZED_DISPLAY_NAMES[locale][displayNameKey(option)];
}

function jsonBody(request: Request): Record<string, unknown> {
  const raw = request.postData();
  if (raw === null || raw.length === 0) {
    return {};
  }
  return JSON.parse(raw) as Record<string, unknown>;
}

function pathnameOf(url: string): string {
  return new URL(url).pathname;
}

async function installFakeAuth(page: Page): Promise<void> {
  await installEligibleAccountPolicy(page);
  await page.addInitScript((token: string) => {
    (
      window as Window & {
        __LEWO_EXPLICIT_AUTH_COMPOSITION__?: {
          kind: "test";
          session: { kind: "valid"; token: string };
        };
      }
    ).__LEWO_EXPLICIT_AUTH_COMPOSITION__ = {
      kind: "test",
      session: { kind: "valid", token },
    };
  }, FAKE_AUTH_TOKEN);
}

function assertNfc(value: string): void {
  expect(value).toBe(value.normalize("NFC"));
}

function catalogLanguage(
  document: ScreenDocumentBody,
  tag: string,
): CatalogLanguage {
  const found = document.catalog?.languages?.find((entry) => entry.tag === tag);
  expect(found, `catalog is missing tag ${tag}`).toBeDefined();
  return found as CatalogLanguage;
}

function assertCatalogueOptionIdentity(document: ScreenDocumentBody): void {
  for (const option of CATALOGUE_LANGUAGE_OPTIONS) {
    const language = catalogLanguage(document, option.bcp47Tag);
    expect(language.optionId).toBe(option.languageOptionId);
    expect(language.direction).toBe(option.direction);
    expect(language.direction).toBe("ltr");
    expect(language.region).toBeUndefined();
    expect(language.nativeName).toBe(option.autonymNfc);
    assertNfc(language.nativeName ?? "");
  }
  expect(
    new Set(CATALOGUE_LANGUAGE_OPTIONS.map((option) => option.languageOptionId)).size,
  ).toBe(CATALOGUE_LANGUAGE_OPTIONS.length);

  const english = catalogLanguage(document, "en");
  const russian = catalogLanguage(document, "ru");
  const sr = catalogLanguage(document, "sr");
  const srCyrl = catalogLanguage(document, "sr-Cyrl");
  const srLatn = catalogLanguage(document, "sr-Latn");

  expect(english.script).toBeUndefined();
  expect(russian.script).toBeUndefined();
  expect(english.requiresExplicitScript).toBe(false);
  expect(russian.requiresExplicitScript).toBe(false);

  expect(sr.optionId).toBe(SR.languageOptionId);
  expect(sr.script).toBeUndefined();
  expect(sr.requiresExplicitScript).toBe(true);

  expect(srCyrl.optionId).toBe(SR_CYRL.languageOptionId);
  expect(srLatn.optionId).toBe(SR_LATN.languageOptionId);
  expect(srCyrl.script).toBe("Cyrl");
  expect(srLatn.script).toBe("Latn");
  expect(srCyrl.requiresExplicitScript).toBe(false);
  expect(srLatn.requiresExplicitScript).toBe(false);
  expect(new Set([sr.optionId, srCyrl.optionId, srLatn.optionId]).size).toBe(3);
}

async function openOnboarding(
  page: Page,
  requestedLocale: string,
): Promise<ScreenDocumentBody> {
  await installFakeAuth(page);
  let requested: string | undefined;
  page.on("request", (request) => {
    if (
      pathnameOf(request.url()) !== SCREEN_RESOLVE_PATH ||
      request.method() !== "POST"
    ) {
      return;
    }
    const capabilities = jsonBody(request).capabilities;
    if (
      typeof capabilities === "object" &&
      capabilities !== null &&
      !Array.isArray(capabilities)
    ) {
      const locale = (capabilities as { requestedPresentationLocale?: unknown })
        .requestedPresentationLocale;
      if (typeof locale === "string") {
        requested = locale;
      }
    }
  });
  const resolveResponse = page.waitForResponse((response) => {
    return (
      pathnameOf(response.url()) === SCREEN_RESOLVE_PATH &&
      response.request().method() === "POST"
    );
  });
  await page.goto("/");
  const resolveHttp = await resolveResponse;
  if (resolveHttp.status() !== 200) {
    const body = await resolveHttp.text();
    const hostLanguage = await page.evaluate(() => navigator.language);
    throw new Error(
      `screen resolve HTTP ${String(resolveHttp.status())} body=${body} requested=${requested ?? ""} hostLanguage=${hostLanguage}`,
    );
  }
  expect(requested).toBe(requestedLocale);
  const document = (await resolveHttp.json()) as ScreenDocumentBody;
  expect(document.locale).toBe(requestedLocale);
  assertCatalogueOptionIdentity(document);
  return document;
}

async function expectEditingHost(
  page: Page,
  locale: string,
  direction: "ltr" | "rtl",
): Promise<void> {
  await expect(page.locator(".app__title")).toHaveText("Lewo");
  await expect(page.locator(".onboarding-view")).toHaveAttribute(
    "data-phase",
    "editing",
    { timeout: 15_000 },
  );
  await expect(page.locator(".onboarding-view")).toHaveAttribute("lang", locale);
  await expect(page.locator(".onboarding-view")).toHaveAttribute("dir", direction);
  await expect(page.locator(".onboarding-view__required")).toHaveAttribute(
    "data-component-type",
    "role_explanation",
  );
  const heading = page.locator(".role-explanation__heading");
  await expect(heading).toBeFocused();
  const headingText = (await heading.innerText()).trim();
  expect(headingText.length).toBeGreaterThan(0);
  assertNfc(headingText);
  await page.keyboard.press("Tab");
  await expect(page.locator('[data-action-type="advance"]')).toBeFocused();
}

async function expectLocalizedOptionLabels(
  page: Page,
  locale: PresentationLocale,
): Promise<void> {
  for (const option of CATALOGUE_LANGUAGE_OPTIONS) {
    const label = page.locator(`[data-option-id="${option.languageOptionId}"]`);
    const name = localizedDisplayName(option, locale);
    const nameEl = label.locator(".language-role-selector__option-name");
    await expect(nameEl).toHaveText(name);
    assertNfc((await nameEl.innerText()).trim());
    const autonymEl = label.locator(".language-role-selector__option-autonym");
    if (name === option.autonymNfc) {
      await expect(autonymEl).toHaveCount(0);
    } else {
      await expect(autonymEl).toHaveText(option.autonymNfc);
      assertNfc((await autonymEl.innerText()).trim());
    }
  }
}

async function expectLogicalNativeFocusOrder(
  page: Page,
  locale: PresentationLocale,
): Promise<void> {
  await page.locator('[data-action-type="advance"]').click();
  await expect(page.locator('section[data-role="native"]')).toBeVisible();

  const optionIds = await page
    .locator(".language-role-selector [data-option-id]")
    .evaluateAll((nodes) =>
      nodes.map((node) => node.getAttribute("data-option-id") ?? ""),
    );
  expect(optionIds).toEqual(
    CATALOGUE.options.map((option) => option.languageOptionId),
  );

  // No catalogue language is right-to-left: each option keeps its own `ltr`
  // direction inside the right-to-left interface of the `ar` and `he` locales.
  for (const option of CATALOGUE_LANGUAGE_OPTIONS) {
    await expect(page.locator(`[data-option-id="${option.languageOptionId}"]`)).toHaveAttribute(
      "dir",
      "ltr",
    );
  }

  await expectLocalizedOptionLabels(page, locale);

  // Focus order: prompt, then the selected radio button, then confirmation.
  // English is selected by its catalogue ID first, so Tab lands on English and
  // no option outside the catalogue options is ever selected.
  const prompt = page.locator(".language-role-selector__prompt");
  await expect(prompt).toBeFocused();
  const englishInput = page.locator(
    `[data-option-id="${ENGLISH.languageOptionId}"] input`,
  );
  await englishInput.check();
  await prompt.focus();
  await page.keyboard.press("Tab");
  await expect(englishInput).toBeFocused();
  await expect(englishInput).toBeChecked();
  await page.keyboard.press("Tab");
  await expect(page.locator('[data-action-type="confirm_role"]')).toBeFocused();

  // Arrow keys move the selection to the next radio button, so they are
  // exercised only between two neighbouring catalogue options, preferring a
  // pair that includes English. English is selected again afterwards.
  const [fromId, toId] = adjacentCatalogueOptionPair(optionIds);
  await page.locator(`[data-option-id="${fromId}"] input`).focus();
  await page.keyboard.press("ArrowDown");
  const toInput = page.locator(`[data-option-id="${toId}"] input`);
  await expect(toInput).toBeFocused();
  await expect(toInput).toBeChecked();
  await englishInput.check();
  await expect(englishInput).toBeChecked();
}

/**
 * Returns the first pair of neighbouring options in display order that are
 * both catalogue options, preferring a pair that includes English.
 */
function adjacentCatalogueOptionPair(
  optionIds: readonly string[],
): readonly [string, string] {
  const permitted = new Set(
    CATALOGUE_LANGUAGE_OPTIONS.map((option) => option.languageOptionId),
  );
  const pairs: (readonly [string, string])[] = [];
  for (let index = 0; index + 1 < optionIds.length; index += 1) {
    const from = optionIds[index] ?? "";
    const to = optionIds[index + 1] ?? "";
    if (permitted.has(from) && permitted.has(to)) {
      pairs.push([from, to]);
    }
  }
  const pair =
    pairs.find((candidate) => candidate.includes(ENGLISH.languageOptionId)) ??
    pairs[0];
  if (pair === undefined) {
    throw new Error("no two neighbouring catalogue options for arrow-key navigation");
  }
  return pair;
}

async function selectRoleOption(page: Page, role: string, optionId: string): Promise<void> {
  await expect(page.locator(`section[data-role="${role}"]`)).toBeVisible();
  await page.locator(`[data-option-id="${optionId}"] input`).check();
  await page.locator('[data-action-type="confirm_role"]').click();
}

async function expectTargetCountCopy(page: Page, expected: string): Promise<void> {
  const count = page.locator(".language-profile-confirmation__target-count");
  await expect(count).toHaveText(expected);
  assertNfc((await count.innerText()).trim());
}

async function confirmTargetSelection(
  page: Page,
  optionIds: readonly string[],
): Promise<void> {
  await expect(page.locator('section[data-role="target"]')).toBeVisible();
  for (const optionId of optionIds) {
    await page.locator(`[data-option-id="${optionId}"] input`).check();
  }
  await page.locator('[data-action-type="confirm_role"]').click();
  await expect(page.locator(".onboarding-view__required")).toHaveAttribute(
    "data-component-type",
    "language_profile_confirmation",
  );
}

async function goBackFromConfirmation(page: Page): Promise<void> {
  await page.locator('[data-action-type="go_back"]').click();
  await expect(page.locator('section[data-role="target"]')).toBeVisible();
}

async function arabicFewTargetCountCopy(page: Page): Promise<string> {
  const formatted = await page.evaluate(() =>
    new Intl.NumberFormat("ar", { style: "decimal", useGrouping: true }).format(3),
  );
  return `${formatted} لغات مستهدفة`;
}

async function expectRtlTargetCountBoundaries(
  page: Page,
  locale: "ar" | "he",
): Promise<void> {
  const copy = TARGET_COUNT_COPY[locale];
  const optionIds = [
    SR_LATN.languageOptionId,
    SR_CYRL.languageOptionId,
    RUSSIAN.languageOptionId,
  ] as const;
  await confirmTargetSelection(page, [optionIds[0]]);
  await expectTargetCountCopy(page, copy[1]);
  await goBackFromConfirmation(page);
  await confirmTargetSelection(page, [optionIds[0], optionIds[1]]);
  await expectTargetCountCopy(page, copy[2]);
  await goBackFromConfirmation(page);
  await confirmTargetSelection(page, optionIds);
  const threeCopy =
    locale === "ar"
      ? await arabicFewTargetCountCopy(page)
      : TARGET_COUNT_COPY.he[3];
  await expectTargetCountCopy(page, threeCopy);
}

test.describe("localization e2e (T240)", () => {
  test.describe.configure({ mode: "serial", timeout: 600_000 });

  let guided: GuidedServerHandle | undefined;

  test.beforeAll(async ({}, testInfo) => {
    testInfo.setTimeout(600_000);
    guided = await startGuidedServer();
    expect(guided.command).toBe(GUIDED_SERVER_COMMAND.join(" "));
    const live = await fetch(guided.liveUrl);
    expect(live.ok).toBe(true);
    const ready = await fetch(guided.readyUrl);
    expect(ready.ok).toBe(true);
  });

  test.afterAll(async () => {
    await guided?.stop();
  });

  test.describe("Arabic RTL (AC-US5-003, FR-LS-011)", () => {
    test.use({ locale: "ar" });

    test("preserves Arabic reading and focus order with NFC catalog identity", async ({
      page,
    }) => {
      const document = await openOnboarding(page, "ar");
      expect(document.direction).toBe("rtl");
      await expectEditingHost(page, "ar", "rtl");
      await expect(page.locator(".onboarding-view__status")).toHaveText(
        "أكمل ملفك اللغوي.",
      );
      await expectLogicalNativeFocusOrder(page, "ar");

      await page.locator(`[data-option-id="${ENGLISH.languageOptionId}"] input`).check();
      await page.locator('[data-action-type="confirm_role"]').click();
      await selectRoleOption(page, "learning", RUSSIAN.languageOptionId);
      await expectRtlTargetCountBoundaries(page, "ar");
      await expect(page.locator(".onboarding-view")).toHaveAttribute("dir", "rtl");
    });
  });

  test.describe("Hebrew RTL (AC-US5-003, FR-LS-011)", () => {
    test.use({ locale: "he" });

    test("preserves Hebrew reading and focus order with catalogue options", async ({
      page,
    }) => {
      const document = await openOnboarding(page, "he");
      expect(document.direction).toBe("rtl");
      await expectEditingHost(page, "he", "rtl");
      await expect(page.locator(".onboarding-view__status")).toHaveText(
        "השלימו את פרופיל השפה.",
      );
      await expectLogicalNativeFocusOrder(page, "he");
      await page.locator(`[data-option-id="${ENGLISH.languageOptionId}"] input`).check();
      await page.locator('[data-action-type="confirm_role"]').click();
      await selectRoleOption(page, "learning", RUSSIAN.languageOptionId);
      await expectRtlTargetCountBoundaries(page, "he");
    });
  });

  test.describe("script save/reload (AC-US5-004, FR-LS-011)", () => {
    test.use({ locale: "en" });

    test("saves and reloads script-qualified option IDs", async ({
      page,
    }) => {
      const document = await openOnboarding(page, "en");
      expect(document.direction).toBe("ltr");
      await expectEditingHost(page, "en", "ltr");

      await page.locator('[data-action-type="advance"]').click();
      await expect(page.locator('section[data-role="native"]')).toBeVisible();
      await expectLocalizedOptionLabels(page, "en");
      await selectRoleOption(page, "native", ENGLISH.languageOptionId);
      await selectRoleOption(page, "learning", RUSSIAN.languageOptionId);
      await expect(page.locator('section[data-role="target"]')).toBeVisible();
      await expect(
        page.locator(`[data-option-id="${SR_LATN.languageOptionId}"]`),
      ).toBeVisible();
      await expect(
        page.locator(`[data-option-id="${SR_CYRL.languageOptionId}"]`),
      ).toBeVisible();
      await expect(
        page.locator(`[data-option-id="${SR.languageOptionId}"]`),
      ).toBeVisible();
      await confirmTargetSelection(page, [SR_LATN.languageOptionId]);
      await expectTargetCountCopy(page, TARGET_COUNT_COPY.en[1]);
      await goBackFromConfirmation(page);
      await confirmTargetSelection(page, [
        SR_LATN.languageOptionId,
        SR_CYRL.languageOptionId,
      ]);
      await expectTargetCountCopy(page, TARGET_COUNT_COPY.en[2]);
      await goBackFromConfirmation(page);
      await confirmTargetSelection(page, [SR_LATN.languageOptionId]);
      await expectTargetCountCopy(page, TARGET_COUNT_COPY.en[1]);
      await page.locator('[data-action-type="advance"]').click();
      await expect(page.locator(".onboarding-view__required")).toHaveAttribute(
        "data-component-type",
        "language_profile_submission",
      );

      const mutationResponse = page.waitForResponse((response) => {
        return (
          pathnameOf(response.url()) === LANGUAGE_PROFILE_MUTATIONS_PATH &&
          response.request().method() === "POST"
        );
      });
      await page.locator('[data-action-type="submit_language_profile"]').click();
      const mutationHttp = await mutationResponse;
      expect(mutationHttp.ok()).toBe(true);
      const mutation = jsonBody(mutationHttp.request());
      expect(mutation.nativeLanguageOptionId).toBe(ENGLISH.languageOptionId);
      expect(mutation.learningLanguageOptionId).toBe(RUSSIAN.languageOptionId);
      expect(mutation.targetLanguageOptionIds).toEqual([SR_LATN.languageOptionId]);
      expect(mutation.targetLanguageOptionIds).not.toContain(SR_CYRL.languageOptionId);
      expect(mutation.targetLanguageOptionIds).not.toContain(SR.languageOptionId);

      await expect(page.locator(".onboarding-view")).toHaveAttribute(
        "data-phase",
        "completed",
      );

      const persistedProfile = await page.request.get(LANGUAGE_PROFILE_PATH, {
        headers: { Authorization: `Bearer ${FAKE_AUTH_TOKEN}` },
      });
      expect(persistedProfile.ok()).toBe(true);
      const profileBody = (await persistedProfile.json()) as {
        readonly version?: number;
        readonly nativeLanguage?: SelectedOptionView;
        readonly learningLanguage?: SelectedOptionView;
        readonly targetLanguages?: readonly SelectedOptionView[];
      };
      expect(profileBody.version).toBe(1);
      expect(profileBody.nativeLanguage).toMatchObject({
        optionId: ENGLISH.languageOptionId,
        tag: "en",
        direction: "ltr",
      });
      expect(profileBody.nativeLanguage?.script).toBeUndefined();
      expect(profileBody.learningLanguage).toMatchObject({
        optionId: RUSSIAN.languageOptionId,
        tag: "ru",
        direction: "ltr",
      });
      expect(profileBody.learningLanguage?.script).toBeUndefined();
      expect(profileBody.targetLanguages).toEqual([
        expect.objectContaining({
          optionId: SR_LATN.languageOptionId,
          tag: "sr-Latn",
          script: "Latn",
          direction: "ltr",
        }),
      ]);
      expect(profileBody.nativeLanguage?.nativeName).toBe(ENGLISH.autonymNfc);
      expect(profileBody.learningLanguage?.nativeName).toBe(RUSSIAN.autonymNfc);
      expect(profileBody.targetLanguages?.[0]?.nativeName).toBe(SR_LATN.autonymNfc);
      assertNfc(profileBody.nativeLanguage?.nativeName ?? "");
      assertNfc(profileBody.learningLanguage?.nativeName ?? "");
      assertNfc(profileBody.targetLanguages?.[0]?.nativeName ?? "");

      const stored = await guided?.loadPersistedLanguageSetVersionOne();
      expect(stored).toEqual({
        version: 1,
        nativeOptionId: ENGLISH.languageOptionId,
        learningOptionId: RUSSIAN.languageOptionId,
        targetOptionIds: [SR_LATN.languageOptionId],
      });

      await installFakeAuth(page);
      const reloadResolve = page.waitForResponse((response) => {
        return (
          pathnameOf(response.url()) === SCREEN_RESOLVE_PATH &&
          response.request().method() === "POST"
        );
      });
      await page.reload();
      const reloaded = (await (await reloadResolve).json()) as ScreenDocumentBody;
      expect(reloaded.currentProfile?.nativeLanguage?.optionId).toBe(
        ENGLISH.languageOptionId,
      );
      expect(reloaded.currentProfile?.learningLanguage?.optionId).toBe(
        RUSSIAN.languageOptionId,
      );
      expect(reloaded.currentProfile?.targetLanguages).toEqual([
        expect.objectContaining({
          optionId: SR_LATN.languageOptionId,
          script: "Latn",
          tag: "sr-Latn",
        }),
      ]);
      expect(reloaded.currentProfile?.targetLanguages?.[0]?.optionId).not.toBe(
        SR_CYRL.languageOptionId,
      );
      expect(reloaded.currentProfile?.targetLanguages?.[0]?.optionId).not.toBe(
        SR.languageOptionId,
      );
    });
  });
});
