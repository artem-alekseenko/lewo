/**
 * Chrome/Edge latest-two-major RC evidence (T242 procedure; T320 executes).
 *
 * Runs only through `playwright.chrome-edge.rc.config.ts` against the RC
 * image origin. MUST NOT import or start `guided_server`. Persistence is
 * asserted via same-origin `GET /api/v1/language-profile`, never via the
 * T222 host-local PostgreSQL helper.
 */
import { expect, test, type Page, type Request } from "@playwright/test";
import {
  CATALOGUE_OPTION_IDS,
  LANGUAGE_PROFILE_MUTATIONS_PATH,
  LANGUAGE_PROFILE_PATH,
  ONBOARDING_EVENTS_PATH,
  RC_SYNTHETIC_TOKEN_ENV,
  SCREEN_RESOLVE_PATH,
  activateWithKeyboard,
  assertNfc,
  assertRcApiRequest,
  installRcSyntheticAuth,
  installUnsupportedDocumentSchemaCapabilities,
  jsonBody,
  pathnameOf,
  requiredRcOrigin,
  requiredRcSyntheticToken,
} from "./rc-stack";

const COMPLETED_COPY = {
  ar: "تم حفظ الملف اللغوي.",
  en: "Language profile saved.",
  he: "פרופיל השפה נשמר.",
} as const;

test.describe.configure({ timeout: 120_000 });

function rcOrigin(): string {
  return requiredRcOrigin(process.env);
}

function token(name: string): string {
  return requiredRcSyntheticToken(process.env, name);
}

function watchRcApi(page: Page, origin: string): string[] {
  const apiPaths: string[] = [];
  page.on("request", (request) => {
    const path = pathnameOf(request.url());
    if (!path.startsWith("/api/v1/")) {
      return;
    }
    assertRcApiRequest(request, origin);
    apiPaths.push(path);
  });
  return apiPaths;
}

async function waitForRequiredType(page: Page, componentType: string): Promise<void> {
  await expect(page.locator(".onboarding-view__required")).toHaveAttribute(
    "data-component-type",
    componentType,
    { timeout: 15_000 },
  );
}

async function waitForEditing(page: Page): Promise<void> {
  await expect(page.locator(".onboarding-view")).toHaveAttribute(
    "data-phase",
    "editing",
    { timeout: 15_000 },
  );
}

type LanguageChoiceSet = {
  nativeLanguageOptionId: string;
  learningLanguageOptionId: string;
  targetLanguageOptionIds: readonly string[];
};

function assertMutationLanguageChoices(
  request: Request,
  expected: LanguageChoiceSet,
): void {
  const mutation = jsonBody(request);
  if (Object.keys(mutation).length === 0) {
    // Firefox WebDriver BiDi does not expose captured POST bodies. The saved
    // native/learning/target set is asserted from GET /api/v1/language-profile.
    return;
  }
  expect(mutation.nativeLanguageOptionId).toBe(expected.nativeLanguageOptionId);
  expect(mutation.learningLanguageOptionId).toBe(
    expected.learningLanguageOptionId,
  );
  expect(mutation.targetLanguageOptionIds).toEqual(
    expected.targetLanguageOptionIds,
  );
}

function assertPersistedLanguageChoices(
  profile: Record<string, unknown>,
  expected: LanguageChoiceSet,
): void {
  expect(
    (profile.nativeLanguage as { optionId?: string } | undefined)?.optionId,
  ).toBe(expected.nativeLanguageOptionId);
  expect(
    (profile.learningLanguage as { optionId?: string } | undefined)?.optionId,
  ).toBe(expected.learningLanguageOptionId);
  const targets = profile.targetLanguages as
    | readonly { optionId?: string }[]
    | undefined;
  expect(targets?.map((target) => target.optionId)).toEqual(
    expected.targetLanguageOptionIds,
  );
}

async function persistLanguageProfile(
  page: Page,
  bearer: string,
): Promise<Record<string, unknown>> {
  const persisted = await page.request.get(LANGUAGE_PROFILE_PATH, {
    headers: { Authorization: `Bearer ${bearer}` },
  });
  expect(persisted.ok()).toBe(true);
  expect(new URL(persisted.url()).origin).toBe(new URL(rcOrigin()).origin);
  return (await persisted.json()) as Record<string, unknown>;
}

async function completeGuidedSelection(
  page: Page,
  nativeId: string,
  learningId: string,
  targetId: string,
): Promise<void> {
  await waitForRequiredType(page, "role_explanation");
  const heading = page.locator(".role-explanation__heading");
  await expect(heading).toBeFocused();
  await activateWithKeyboard(page.locator('[data-action-type="advance"]'));

  await expect(page.locator('section[data-role="native"]')).toBeVisible();
  await expect(page.locator(".language-role-selector__prompt")).toBeFocused();
  await activateWithKeyboard(
    page.locator(`[data-option-id="${nativeId}"] input`),
  );
  await activateWithKeyboard(page.locator('[data-action-type="confirm_role"]'));

  await expect(page.locator('section[data-role="learning"]')).toBeVisible();
  await activateWithKeyboard(
    page.locator(`[data-option-id="${learningId}"] input`),
  );
  await activateWithKeyboard(page.locator('[data-action-type="confirm_role"]'));

  await expect(page.locator('section[data-role="target"]')).toBeVisible();
  await activateWithKeyboard(
    page.locator(`[data-option-id="${targetId}"] input`),
  );
  await activateWithKeyboard(page.locator('[data-action-type="confirm_role"]'));

  await waitForRequiredType(page, "language_profile_confirmation");
  await activateWithKeyboard(page.locator('[data-action-type="advance"]'));
  await waitForRequiredType(page, "language_profile_submission");
  await activateWithKeyboard(
    page.locator('[data-action-type="submit_language_profile"]'),
  );
}

test.describe("RC guided flow", () => {
  test.use({ locale: "ar" });

  test("completes guided onboarding by keyboard on the RC stack (FR-A11Y-011)", async ({
    page,
  }) => {
    const origin = rcOrigin();
    const bearer = token(RC_SYNTHETIC_TOKEN_ENV.guided);
    await installRcSyntheticAuth(page, bearer);
    const apiPaths = watchRcApi(page, origin);

    const resolveResponse = page.waitForResponse((response) => {
      return (
        pathnameOf(response.url()) === SCREEN_RESOLVE_PATH &&
        response.request().method() === "POST"
      );
    });
    const mutationResponse = page.waitForResponse((response) => {
      return (
        pathnameOf(response.url()) === LANGUAGE_PROFILE_MUTATIONS_PATH &&
        response.request().method() === "POST"
      );
    });

    await page.goto("/");
    const resolveHttp = await resolveResponse;
    expect(resolveHttp.status()).toBe(200);
    expect(new URL(resolveHttp.url()).origin).toBe(new URL(origin).origin);
    await waitForEditing(page);
    await expect(page.locator(".onboarding-view")).toHaveAttribute("dir", "rtl");
    await expect(page.locator(".onboarding-view")).toHaveAttribute("lang", "ar");
    await expect(page.locator(".onboarding-view__status")).toHaveText(
      "أكمل ملفك اللغوي.",
    );

    await completeGuidedSelection(
      page,
      CATALOGUE_OPTION_IDS.ar,
      CATALOGUE_OPTION_IDS.he,
      CATALOGUE_OPTION_IDS.en,
    );

    const mutationHttp = await mutationResponse;
    expect(mutationHttp.ok()).toBe(true);
    const guidedChoices = {
      nativeLanguageOptionId: CATALOGUE_OPTION_IDS.ar,
      learningLanguageOptionId: CATALOGUE_OPTION_IDS.he,
      targetLanguageOptionIds: [CATALOGUE_OPTION_IDS.en],
    };
    assertMutationLanguageChoices(mutationHttp.request(), guidedChoices);

    await expect(page.locator(".onboarding-view")).toHaveAttribute(
      "data-phase",
      "completed",
    );
    await expect(page.locator(".onboarding-view__status")).toHaveText(
      COMPLETED_COPY.ar,
    );

    const profile = await persistLanguageProfile(page, bearer);
    expect(profile.version).toBe(1);
    assertPersistedLanguageChoices(profile, guidedChoices);
    expect(apiPaths).toContain(SCREEN_RESOLVE_PATH);
    expect(apiPaths).toContain(LANGUAGE_PROFILE_MUTATIONS_PATH);
    expect(apiPaths).not.toContain(ONBOARDING_EVENTS_PATH);
  });
});

test.describe("RC compact flow", () => {
  test.use({ locale: "he" });

  test("completes compact onboarding by keyboard with error association on the RC stack (FR-A11Y-011)", async ({
    page,
  }) => {
    const origin = rcOrigin();
    const bearer = token(RC_SYNTHETIC_TOKEN_ENV.compact);
    await installRcSyntheticAuth(page, bearer);
    watchRcApi(page, origin);

    const resolveResponse = page.waitForResponse((response) => {
      return (
        pathnameOf(response.url()) === SCREEN_RESOLVE_PATH &&
        response.request().method() === "POST"
      );
    });
    await page.goto("/");
    const resolveHttp = await resolveResponse;
    expect(resolveHttp.status()).toBe(200);
    await waitForEditing(page);
    await waitForRequiredType(page, "compact_language_profile_selector");
    await expect(page.locator(".onboarding-view")).toHaveAttribute("dir", "rtl");
    await expect(page.locator(".onboarding-view")).toHaveAttribute("lang", "he");

    await activateWithKeyboard(page.locator('[data-action-type="advance"]'));
    const errors = page.locator(".compact-language-profile-selector__errors");
    await expect(errors).toHaveAttribute("role", "alert");
    await expect(errors).toBeFocused();
    await expect(
      page.locator('[data-issue-code="native_language_required"] a'),
    ).toHaveAttribute("href", "#onboarding-control-nativeLanguage");

    await activateWithKeyboard(
      page.locator(
        `.compact-language-profile-selector__native [data-option-id="${CATALOGUE_OPTION_IDS.he}"] input`,
      ),
    );
    await activateWithKeyboard(
      page.locator(
        `.compact-language-profile-selector__learning [data-option-id="${CATALOGUE_OPTION_IDS.ar}"] input`,
      ),
    );
    await activateWithKeyboard(
      page.locator(
        `.compact-language-profile-selector__targets [data-option-id="${CATALOGUE_OPTION_IDS.en}"] input`,
      ),
    );
    await activateWithKeyboard(page.locator('[data-action-type="advance"]'));

    await waitForRequiredType(page, "language_profile_confirmation");
    await activateWithKeyboard(page.locator('[data-action-type="advance"]'));
    await waitForRequiredType(page, "language_profile_submission");

    const mutationResponse = page.waitForResponse((response) => {
      return (
        pathnameOf(response.url()) === LANGUAGE_PROFILE_MUTATIONS_PATH &&
        response.request().method() === "POST"
      );
    });
    await activateWithKeyboard(
      page.locator('[data-action-type="submit_language_profile"]'),
    );
    const mutationHttp = await mutationResponse;
    expect(mutationHttp.ok()).toBe(true);
    const compactChoices = {
      nativeLanguageOptionId: CATALOGUE_OPTION_IDS.he,
      learningLanguageOptionId: CATALOGUE_OPTION_IDS.ar,
      targetLanguageOptionIds: [CATALOGUE_OPTION_IDS.en],
    };
    assertMutationLanguageChoices(mutationHttp.request(), compactChoices);

    await expect(page.locator(".onboarding-view")).toHaveAttribute(
      "data-phase",
      "completed",
    );
    await expect(page.locator(".onboarding-view__status")).toHaveText(
      COMPLETED_COPY.he,
    );

    const profile = await persistLanguageProfile(page, bearer);
    expect(profile.version).toBe(1);
    assertPersistedLanguageChoices(profile, compactChoices);
  });
});

test.describe("RC safe fallback flow", () => {
  test("continues the safe local fallback by keyboard on the RC stack (FR-A11Y-011)", async ({
    page,
  }) => {
    const origin = rcOrigin();
    const bearer = token(RC_SYNTHETIC_TOKEN_ENV.safeFallback);
    await installRcSyntheticAuth(page, bearer);
    await installUnsupportedDocumentSchemaCapabilities(page);
    watchRcApi(page, origin);

    const resolveResponse = page.waitForResponse((response) => {
      return (
        pathnameOf(response.url()) === SCREEN_RESOLVE_PATH &&
        response.request().method() === "POST"
      );
    });
    await page.goto("/");
    const resolveHttp = await resolveResponse;
    expect(resolveHttp.status()).toBe(406);
    expect(new URL(resolveHttp.url()).origin).toBe(new URL(origin).origin);

    await expect(page.locator(".onboarding-view")).toHaveAttribute(
      "data-phase",
      "compatibility_fallback",
      { timeout: 15_000 },
    );
    await expect(page.locator(".onboarding-view__safe-fallback")).toHaveAttribute(
      "data-fallback-kind",
      "safe_local_fallback",
    );
    const continueControl = page.locator(
      '[data-action="continue-safe-local-fallback"]',
    );
    await expect(continueControl).toBeVisible();
    await activateWithKeyboard(continueControl);
    await expect(page.locator(".onboarding-view__safe-fallback")).toHaveAttribute(
      "data-fallback-continued",
      "true",
    );
    await expect(continueControl).toHaveAttribute("aria-pressed", "true");
    await expect(page.locator("[data-fallback-screen='limited_local']")).toHaveText(
      "This local fallback is the active onboarding screen.",
    );
  });
});

test.describe("RC script/region localization", () => {
  test.use({ locale: "en" });

  test("saves script-qualified and regional option IDs through the RC stack (AC-US5-004)", async ({
    page,
  }) => {
    const origin = rcOrigin();
    const bearer = token(RC_SYNTHETIC_TOKEN_ENV.localization);
    await installRcSyntheticAuth(page, bearer);
    watchRcApi(page, origin);

    const resolveResponse = page.waitForResponse((response) => {
      return (
        pathnameOf(response.url()) === SCREEN_RESOLVE_PATH &&
        response.request().method() === "POST"
      );
    });
    await page.goto("/");
    const resolveHttp = await resolveResponse;
    expect(resolveHttp.status()).toBe(200);
    const document = (await resolveHttp.json()) as {
      readonly catalog?: {
        readonly languages?: readonly {
          readonly optionId?: string;
          readonly tag?: string;
          readonly script?: string;
          readonly region?: string;
          readonly nativeName?: string;
        }[];
      };
    };
    const zhHans = document.catalog?.languages?.find((entry) => entry.tag === "zh-Hans");
    const zhHant = document.catalog?.languages?.find((entry) => entry.tag === "zh-Hant");
    const zh = document.catalog?.languages?.find((entry) => entry.tag === "zh");
    const ptBr = document.catalog?.languages?.find((entry) => entry.tag === "pt-BR");
    const ptPt = document.catalog?.languages?.find((entry) => entry.tag === "pt-PT");
    expect(zhHans?.optionId).toBe(CATALOGUE_OPTION_IDS.zhHans);
    expect(zhHant?.optionId).toBe(CATALOGUE_OPTION_IDS.zhHant);
    expect(zh?.optionId).toBe(CATALOGUE_OPTION_IDS.zh);
    expect(new Set([zhHans?.optionId, zhHant?.optionId, zh?.optionId]).size).toBe(3);
    expect(zhHans?.script).toBe("Hans");
    expect(zhHant?.script).toBe("Hant");
    expect(ptBr?.region).toBe("BR");
    expect(ptPt?.region).toBe("PT");
    expect(ptBr?.optionId).not.toBe(ptPt?.optionId);
    assertNfc(zhHans?.nativeName ?? "");
    assertNfc(zhHant?.nativeName ?? "");
    assertNfc(ptBr?.nativeName ?? "");

    await waitForEditing(page);
    await completeGuidedSelection(
      page,
      CATALOGUE_OPTION_IDS.zhHans,
      CATALOGUE_OPTION_IDS.zhHant,
      CATALOGUE_OPTION_IDS.ptBr,
    );

    await expect(page.locator(".onboarding-view")).toHaveAttribute(
      "data-phase",
      "completed",
    );
    await expect(page.locator(".onboarding-view__status")).toHaveText(
      COMPLETED_COPY.en,
    );

    const profile = await persistLanguageProfile(page, bearer);
    const native = profile.nativeLanguage as { optionId?: string; script?: string };
    const learning = profile.learningLanguage as {
      optionId?: string;
      script?: string;
    };
    const targets = profile.targetLanguages as readonly {
      optionId?: string;
      region?: string;
    }[];
    expect(native.optionId).toBe(CATALOGUE_OPTION_IDS.zhHans);
    expect(native.script).toBe("Hans");
    expect(learning.optionId).toBe(CATALOGUE_OPTION_IDS.zhHant);
    expect(learning.script).toBe("Hant");
    expect(targets.map((target) => target.optionId)).toEqual([
      CATALOGUE_OPTION_IDS.ptBr,
    ]);
    expect(targets.map((target) => target.optionId)).not.toContain(
      CATALOGUE_OPTION_IDS.ptPt,
    );
    expect(targets[0]?.region).toBe("BR");
  });
});
