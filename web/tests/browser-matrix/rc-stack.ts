/**
 * RC-stack helpers for Chrome/Edge latest-two-major evidence (T242).
 *
 * These helpers talk only to the Playwright `baseURL` (LEWO_RC_ORIGIN) and
 * bounded synthetic identity fixtures. They MUST NOT start `guided_server`,
 * bind 127.0.0.1:8080, or read host-local PostgreSQL via the T222 helper.
 */

import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, type Locator, type Page, type Request } from "@playwright/test";

export const SCREEN_RESOLVE_PATH = "/api/v1/onboarding/screen-documents:resolve";
export const LANGUAGE_PROFILE_PATH = "/api/v1/language-profile";
export const LANGUAGE_PROFILE_MUTATIONS_PATH =
  "/api/v1/language-profile/mutations";
export const ONBOARDING_EVENTS_PATH = "/api/v1/onboarding/events";

/**
 * Valid but deliberately unsupported schema version used to exercise the real
 * api_runtime 406 path. The RC browser test changes only the outgoing client
 * capability declaration; it never fulfills or fabricates the server response.
 */
export const RC_UNSUPPORTED_DOCUMENT_SCHEMA_VERSION =
  "rc-safe-fallback-unsupported";

export const RC_SYNTHETIC_TOKEN_ENV = {
  guided: "LEWO_RC_SYNTHETIC_TOKEN_GUIDED",
  compact: "LEWO_RC_SYNTHETIC_TOKEN_COMPACT",
  safeFallback: "LEWO_RC_SYNTHETIC_TOKEN_SAFE_FALLBACK",
  localization: "LEWO_RC_SYNTHETIC_TOKEN_LOCALIZATION",
} as const;

const REVIEWED_CATALOGUE_PATH = join(
  dirname(fileURLToPath(import.meta.url)),
  "../../../backend/bootstrap/language-catalogue/catalogue.json",
);

type ReviewedCatalogue = {
  readonly options: readonly {
    readonly languageOptionId: string;
    readonly languageSubtag: string;
    readonly bcp47Tag: string;
    readonly autonymNfc: string;
  }[];
};

function optionIdForTag(tag: string): string {
  const catalogue = JSON.parse(
    readFileSync(REVIEWED_CATALOGUE_PATH, "utf8"),
  ) as ReviewedCatalogue;
  const option = catalogue.options.find((entry) => entry.bcp47Tag === tag);
  if (option === undefined) {
    throw new Error(`reviewed catalogue is missing bcp47Tag ${tag}`);
  }
  return option.languageOptionId;
}

/**
 * The five catalogue options (feature 030, FR-009). `ar` and `he` remain
 * interface locales of the RC specs, not product languages.
 */
export const CATALOGUE_OPTION_IDS = {
  en: optionIdForTag("en"),
  ru: optionIdForTag("ru"),
  sr: optionIdForTag("sr"),
  srCyrl: optionIdForTag("sr-Cyrl"),
  srLatn: optionIdForTag("sr-Latn"),
} as const;

export function requiredRcSyntheticToken(
  env: NodeJS.Dict<string>,
  name: string,
): string {
  const value = env[name]?.trim();
  if (value === undefined || value.length === 0) {
    throw new Error(
      `${name} is required for Chrome/Edge RC evidence (T242/T320).`,
    );
  }
  return value;
}

export function requiredRcOrigin(env: NodeJS.Dict<string>): string {
  const value = env.LEWO_RC_ORIGIN?.trim();
  if (value === undefined || value.length === 0) {
    throw new Error(
      "LEWO_RC_ORIGIN is required for Chrome/Edge RC evidence (T242/T320).",
    );
  }
  return value;
}

export function jsonBody(request: Request): Record<string, unknown> {
  const raw = request.postData();
  if (raw === null || raw.length === 0) {
    return {};
  }
  return JSON.parse(raw) as Record<string, unknown>;
}

export function pathnameOf(url: string): string {
  return new URL(url).pathname;
}

export function assertRcApiRequest(request: Request, rcOrigin: string): void {
  const url = new URL(request.url());
  if (!url.pathname.startsWith("/api/v1/")) {
    return;
  }
  expect(url.origin).toBe(new URL(rcOrigin).origin);
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

export function withUnsupportedDocumentSchemaVersion(
  body: Record<string, unknown>,
): Record<string, unknown> {
  if (!isRecord(body.capabilities)) {
    throw new Error("screen resolve request is missing ClientCapabilities");
  }
  return {
    ...body,
    capabilities: {
      ...body.capabilities,
      documentSchemaVersions: [RC_UNSUPPORTED_DOCUMENT_SCHEMA_VERSION],
    },
  };
}

/**
 * Simulate an older-but-contract-valid client for the safe-fallback journey.
 * The request continues to the RC backend, whose genuine 406 response drives
 * the production client's compatibility fallback.
 */
export async function installUnsupportedDocumentSchemaCapabilities(
  page: Page,
): Promise<void> {
  await page.route(`**${SCREEN_RESOLVE_PATH}`, async (route) => {
    const request = route.request();
    if (request.method() !== "POST") {
      await route.continue();
      return;
    }
    await route.continue({
      postData: JSON.stringify(
        withUnsupportedDocumentSchemaVersion(jsonBody(request)),
      ),
    });
  });
}

export async function installRcSyntheticAuth(
  page: Page,
  token: string,
): Promise<void> {
  await page.addInitScript((syntheticToken: string) => {
    (
      window as Window & {
        __LEWO_EXPLICIT_AUTH_COMPOSITION__?: {
          kind: "test";
          session: { kind: "valid"; token: string };
        };
      }
    ).__LEWO_EXPLICIT_AUTH_COMPOSITION__ = {
      kind: "test",
      session: { kind: "valid", token: syntheticToken },
    };
  }, token);
}

export async function activateWithKeyboard(locator: Locator): Promise<void> {
  await locator.focus();
  const key = await locator.evaluate((element) => {
    if (
      element instanceof HTMLInputElement &&
      (element.type === "radio" || element.type === "checkbox")
    ) {
      return " ";
    }
    return "Enter";
  });
  await locator.press(key);
}

export function assertNfc(value: string): void {
  expect(value).toBe(value.normalize("NFC"));
}
