/**
 * Playwright online onboarding e2e (T222, AC-US1-003, quickstart §4).
 *
 * Creates LanguageSet version 1 through the composed Vue application against
 * the guided backend started with the exact command
 * `cargo run -p api_runtime --bin guided_server`. Auth uses T188
 * FakeAuthTokenProvider via an explicit T193 test composition (not Vite mode,
 * public env, query, or storage). First-save HTTP reaches guided_server;
 * only the account policy sync is answered locally (account-policy-fixture.ts).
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
  "../../../backend/bootstrap/language-catalogue/v1.json",
);

const SCREEN_RESOLVE_PATH = "/api/v1/onboarding/screen-documents:resolve";
const LANGUAGE_PROFILE_PATH = "/api/v1/language-profile";
const LANGUAGE_PROFILE_MUTATIONS_PATH = "/api/v1/language-profile/mutations";
const ONBOARDING_EVENTS_PATH = "/api/v1/onboarding/events";

type ReviewedCatalogue = {
  readonly options: readonly {
    readonly languageOptionId: string;
    readonly languageSubtag: string;
  }[];
};

function optionIdForSubtag(subtag: string): string {
  const catalogue = JSON.parse(
    readFileSync(REVIEWED_CATALOGUE_PATH, "utf8"),
  ) as ReviewedCatalogue;
  const option = catalogue.options.find((entry) => entry.languageSubtag === subtag);
  if (option === undefined) {
    throw new Error(`reviewed catalogue is missing languageSubtag ${subtag}`);
  }
  return option.languageOptionId;
}

const NATIVE_OPTION_ID = optionIdForSubtag("en");
const LEARNING_OPTION_ID = optionIdForSubtag("ar");
const TARGET_OPTION_ID = optionIdForSubtag("he");

function jsonBody(request: Request): Record<string, unknown> {
  const raw = request.postData();
  if (raw === null || raw.length === 0) {
    return {};
  }
  return JSON.parse(raw) as Record<string, unknown>;
}

function bearerFrom(request: Request): string | undefined {
  const header = request.headers().authorization;
  if (header === undefined) {
    return undefined;
  }
  const prefix = "Bearer ";
  if (!header.startsWith(prefix)) {
    return undefined;
  }
  return header.slice(prefix.length);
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

test.describe("online onboarding e2e (T222)", () => {
  test.describe.configure({ timeout: 600_000 });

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

  test("creates LanguageSet version 1 through the composed Vue application (AC-US1-003)", async ({
    page,
  }) => {
    await installFakeAuth(page);

    const apiPaths: string[] = [];
    page.on("request", (request) => {
      const url = new URL(request.url());
      if (!url.pathname.startsWith("/api/v1/")) {
        return;
      }
      apiPaths.push(url.pathname);
      expect(bearerFrom(request)).toBe(FAKE_AUTH_TOKEN);
      if (url.pathname === ONBOARDING_EVENTS_PATH) {
        throw new Error("guided first-save must not post onboarding events");
      }
    });

    const resolveResponse = page.waitForResponse((response) => {
      const url = new URL(response.url());
      return url.pathname === SCREEN_RESOLVE_PATH && response.request().method() === "POST";
    });
    const mutationResponse = page.waitForResponse((response) => {
      const url = new URL(response.url());
      return (
        url.pathname === LANGUAGE_PROFILE_MUTATIONS_PATH &&
        response.request().method() === "POST"
      );
    });

    await page.goto("/");
    await expect(page.locator(".app__title")).toHaveText("Lewo");
    const resolveHttp = await resolveResponse;
    expect(resolveHttp.status()).toBe(200);
    await expect(page.locator(".onboarding-view")).toHaveAttribute(
      "data-phase",
      "editing",
      { timeout: 15_000 },
    );
    await expect(page.locator(".onboarding-view__required")).toHaveAttribute(
      "data-component-type",
      "role_explanation",
    );

    await page.locator('[data-action-type="advance"]').click();
    await expect(page.locator('section[data-role="native"]')).toBeVisible();
    await page.locator(`[data-option-id="${NATIVE_OPTION_ID}"] input`).check();
    await page.locator('[data-action-type="confirm_role"]').click();
    await expect(page.locator('section[data-role="learning"]')).toBeVisible();
    await page.locator(`[data-option-id="${LEARNING_OPTION_ID}"] input`).check();
    await page.locator('[data-action-type="confirm_role"]').click();
    await expect(page.locator('section[data-role="target"]')).toBeVisible();
    await page.locator(`[data-option-id="${TARGET_OPTION_ID}"] input`).check();
    await page.locator('[data-action-type="confirm_role"]').click();
    await expect(page.locator(".onboarding-view__required")).toHaveAttribute(
      "data-component-type",
      "language_profile_confirmation",
    );
    await page.locator('[data-action-type="advance"]').click();
    await expect(page.locator(".onboarding-view__required")).toHaveAttribute(
      "data-component-type",
      "language_profile_submission",
    );
    await page.locator('[data-action-type="submit_language_profile"]').click();

    const mutationHttp = await mutationResponse;
    expect(mutationHttp.ok()).toBe(true);
    const mutationRequest = mutationHttp.request();
    expect(new URL(mutationRequest.url()).pathname).toBe(LANGUAGE_PROFILE_MUTATIONS_PATH);
    const mutation = jsonBody(mutationRequest);
    expect(mutation).not.toHaveProperty("observedVersion");
    expect(mutation).not.toHaveProperty("productUserId");
    expect(mutation).not.toHaveProperty("accountBindingId");
    expect(mutation.nativeLanguageOptionId).toBe(NATIVE_OPTION_ID);
    expect(mutation.learningLanguageOptionId).toBe(LEARNING_OPTION_ID);
    expect(mutation.targetLanguageOptionIds).toEqual([TARGET_OPTION_ID]);

    const mutationResult = (await mutationHttp.json()) as {
      readonly kind?: string;
      readonly createdFirstLanguageSet?: boolean;
      readonly profile?: { readonly version?: number };
    };
    expect(mutationResult.kind).toBe("accepted");
    expect(mutationResult.createdFirstLanguageSet).toBe(true);
    expect(mutationResult.profile?.version).toBe(1);

    await expect(page.locator(".onboarding-view")).toHaveAttribute(
      "data-phase",
      "completed",
    );
    await expect(page.locator(".onboarding-view__status")).toHaveText(
      "Language profile saved.",
    );

    const persistedProfile = await page.request.get(LANGUAGE_PROFILE_PATH, {
      headers: { Authorization: `Bearer ${FAKE_AUTH_TOKEN}` },
    });
    expect(persistedProfile.ok()).toBe(true);
    const profileBody = (await persistedProfile.json()) as {
      readonly version?: number;
      readonly nativeLanguage?: { readonly optionId?: string };
      readonly learningLanguage?: { readonly optionId?: string };
      readonly targetLanguages?: readonly { readonly optionId?: string }[];
    };
    expect(profileBody.version).toBe(1);
    expect(profileBody.nativeLanguage?.optionId).toBe(NATIVE_OPTION_ID);
    expect(profileBody.learningLanguage?.optionId).toBe(LEARNING_OPTION_ID);
    expect(profileBody.targetLanguages?.map((target) => target.optionId)).toEqual([
      TARGET_OPTION_ID,
    ]);

    const stored = await guided?.loadPersistedLanguageSetVersionOne();
    expect(stored).toEqual({
      version: 1,
      nativeOptionId: NATIVE_OPTION_ID,
      learningOptionId: LEARNING_OPTION_ID,
      targetOptionIds: [TARGET_OPTION_ID],
    });
    expect(apiPaths).toContain(SCREEN_RESOLVE_PATH);
    expect(apiPaths).toContain(LANGUAGE_PROFILE_MUTATIONS_PATH);
    expect(apiPaths).not.toContain(ONBOARDING_EVENTS_PATH);
  });
});
