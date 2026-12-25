/**
 * Keyboard-only vocabulary lookup and save in a real browser
 * (018 T044, AC-US1-001, SC-001 proxy, spec Accessibility).
 *
 * A user who completed onboarding with ru, en, sr-Latn looks up "dog", chooses
 * the animal meaning, keeps the preselected translations and saves a Ready
 * entry using only the keyboard. A second profile with a Hebrew target shows
 * that right-to-left content renders with dir=rtl. axe-core reports no WCAG
 * 2.2 AA violations in the rendered page.
 *
 * Auth uses the explicit test composition. All `/api/v1` HTTP is fulfilled in
 * the browser, so the flow needs neither Firebase nor guided_server. Saving
 * uses the production IndexedDB queue of the browser.
 */
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { join } from "node:path";
import { expect, test, type Locator, type Page, type Request } from "@playwright/test";
import { FAKE_AUTH_TOKEN } from "../../src/app/auth/fake_auth_token_provider";
import {
  ANIMAL_CONCEPT_ID,
  DOG_LOOKUP,
  DOG_PRESELECTED,
  DOG_SENSES,
  DOG_PROFILE,
  LANGUAGE_PROFILE_PATH,
  LANGUAGE_SET_VERSION,
  VOCABULARY_ENTRIES_PATH,
  VOCABULARY_LOOKUPS_PATH,
  option,
  readyDogEntry,
} from "./vocabulary-fixtures";

const ACCOUNT_POLICY_SYNC_PATH = "/api/v1/account-policy/sync";
const ELIGIBLE_POLICY = readFileSync(
  join(
    import.meta.dirname,
    "../../../specs/004-registration-account-policy/contracts/fixtures/v1/states/eligible.json",
  ),
  "utf8",
);
const AXE_SOURCE = readFileSync(
  createRequire(import.meta.url).resolve("axe-core/axe.min.js"),
  "utf8",
);
const WCAG_22_AA_TAGS = ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"];

/**
 * The subject of the right-to-left test is right-to-left content, which no
 * catalogue language can show, so that test builds its own Hebrew target
 * (030 FR-010).
 */
const HEBREW_PROFILE = {
  ...DOG_PROFILE,
  targetLanguages: [option("he", "rtl", "Hebrew", "עברית")],
};

type Backend = {
  readonly lookups: Record<string, unknown>[];
  readonly saves: Record<string, unknown>[];
};

async function installFakeAuth(page: Page): Promise<void> {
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

function jsonBody(request: Request): Record<string, unknown> {
  return JSON.parse(request.postData() ?? "{}") as Record<string, unknown>;
}

/** Completed-onboarding user with the vocabulary API mounted. */
async function installBackend(page: Page, profile: object): Promise<Backend> {
  const backend: Backend = { lookups: [], saves: [] };
  await page.route("**/api/v1/**", async (route) => {
    const request = route.request();
    const pathname = new URL(request.url()).pathname;
    const json = (status: number, body: unknown) =>
      route.fulfill({
        status,
        contentType: "application/json",
        headers: { "cache-control": "no-store" },
        body: typeof body === "string" ? body : JSON.stringify(body),
      });
    if (pathname === ACCOUNT_POLICY_SYNC_PATH) {
      await json(200, ELIGIBLE_POLICY);
    } else if (pathname === VOCABULARY_LOOKUPS_PATH && request.method() === "GET") {
      // Mounted POST-only route: the availability probe sees 405 (research R9).
      await route.fulfill({ status: 405 });
    } else if (pathname === VOCABULARY_LOOKUPS_PATH) {
      backend.lookups.push(jsonBody(request));
      await json(200, DOG_LOOKUP);
    } else if (pathname === VOCABULARY_ENTRIES_PATH && request.method() === "GET") {
      await json(200, { entries: [] });
    } else if (pathname === VOCABULARY_ENTRIES_PATH) {
      backend.saves.push(jsonBody(request));
      await json(201, readyDogEntry());
    } else if (pathname === LANGUAGE_PROFILE_PATH) {
      await json(200, profile);
    } else {
      await json(503, { code: "temporarily_unavailable" });
    }
  });
  return backend;
}

async function openVocabulary(page: Page, profile: object = DOG_PROFILE): Promise<Backend> {
  await installFakeAuth(page);
  const backend = await installBackend(page, profile);
  await page.goto("/");
  await expect(page.locator(".vocabulary-view")).toBeVisible();
  return backend;
}

/** Press Tab until `locator` has keyboard focus. */
async function tabTo(page: Page, locator: Locator): Promise<void> {
  for (let step = 0; step < 40; step += 1) {
    if (await locator.evaluate((element) => element === document.activeElement)) {
      break;
    }
    await page.keyboard.press("Tab");
  }
  await expect(locator).toBeFocused();
}

async function expectNoAxeViolations(page: Page): Promise<void> {
  await page.addScriptTag({ content: AXE_SOURCE });
  const violations = await page.evaluate(async (tags) => {
    const axe = (window as unknown as {
      axe: {
        run(
          context: Element,
          options: unknown,
        ): Promise<{ violations: { id: string; nodes: { target: unknown }[] }[] }>;
      };
    }).axe;
    const results = await axe.run(document.documentElement, {
      runOnly: { type: "tag", values: tags },
    });
    return results.violations.map((violation) => ({
      id: violation.id,
      targets: violation.nodes.map((node) => node.target),
    }));
  }, WCAG_22_AA_TAGS);
  expect(violations, JSON.stringify(violations, null, 2)).toEqual([]);
}

test.describe("vocabulary lookup keyboard e2e (T044, AC-US1-001)", () => {
  test("looks up dog, keeps the preselected translations and saves a Ready entry by keyboard", async ({
    page,
  }) => {
    const backend = await openVocabulary(page);
    await expectNoAxeViolations(page);

    const input = page.locator("#vocabulary-lookup-form");
    await tabTo(page, input);
    await expect(input).toHaveAttribute("lang", "en");
    await expect(input).toHaveAttribute("dir", "ltr");
    await page.keyboard.type("dog");
    await page.keyboard.press("Enter");

    await expect(page.locator(".vocabulary-lookup__status")).toHaveText("2 meanings");
    expect(backend.lookups).toEqual([{ language: "en", form: "dog" }]);

    // The checked meaning is the first one; the arrow key chooses the animal.
    const meanings = page.locator('input[name="vocabulary-lookup-meaning"]');
    await tabTo(page, meanings.first());
    await page.keyboard.press("ArrowDown");
    const animal = page.locator(`#vocabulary-lookup-meaning-${ANIMAL_CONCEPT_ID}`);
    await expect(animal).toBeFocused();
    await expect(animal).toBeChecked();

    const russian = page.locator("#vocabulary-lookup-translation-ru");
    const serbian = page.locator("#vocabulary-lookup-translation-sr-Latn");
    await expect(russian).toHaveValue(DOG_PRESELECTED.ru);
    await expect(serbian).toHaveValue(DOG_PRESELECTED["sr-Latn"]);
    await expect(serbian).toHaveAttribute("lang", "sr-Latn");
    await expect(serbian).toHaveAttribute("dir", "ltr");
    const serbianAutonym = page.locator(
      'label[for="vocabulary-lookup-translation-sr-Latn"] [lang="sr-Latn"]',
    );
    await expect(serbianAutonym).toHaveText("(Srpski)");
    await expect(serbianAutonym).toHaveAttribute("dir", "ltr");
    await expectNoAxeViolations(page);

    const save = page.locator(".vocabulary-lookup__save");
    await tabTo(page, save);
    const saved = page.waitForResponse(
      (response) => new URL(response.url()).pathname === VOCABULARY_ENTRIES_PATH,
    );
    await page.keyboard.press("Enter");

    const entry = (await (await saved).json()) as Record<string, unknown>;
    expect(entry).toMatchObject({ status: "ready", conceptId: ANIMAL_CONCEPT_ID });
    await expect(page.locator(".vocabulary-view__save-status")).toHaveText("Entry saved.");
    expect(backend.saves).toHaveLength(1);
    expect(backend.saves[0]).toMatchObject({
      languageSetVersion: LANGUAGE_SET_VERSION,
      typedLanguage: "en",
      conceptId: ANIMAL_CONCEPT_ID,
      selections: { en: DOG_SENSES.en.senseId, ...DOG_PRESELECTED },
    });
    expect(backend.saves[0]?.operationId).toEqual(expect.any(String));
    await expectNoAxeViolations(page);
  });

  test("renders Hebrew with dir=rtl when chosen by keyboard", async ({ page }) => {
    await openVocabulary(page, HEBREW_PROFILE);
    const english = page.locator('input[name="vocabulary-lookup-language"][value="en"]');
    const hebrew = page.locator('input[name="vocabulary-lookup-language"][value="he"]');
    await tabTo(page, english);
    await page.keyboard.press("ArrowDown");
    await expect(hebrew).toBeFocused();
    await expect(hebrew).toBeChecked();

    const input = page.locator("#vocabulary-lookup-form");
    await expect(input).toHaveAttribute("lang", "he");
    await expect(input).toHaveAttribute("dir", "rtl");
    const autonym = page.locator('label[for="vocabulary-lookup-form"] .vocabulary-lookup__autonym');
    await expect(autonym).toHaveText("(עברית)");
    await expect(autonym).toHaveAttribute("dir", "rtl");
    await expectNoAxeViolations(page);
  });
});
