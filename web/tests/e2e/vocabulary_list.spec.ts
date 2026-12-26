/**
 * The saved-vocabulary list in a real browser (018 T057, US3, AC-US3-001).
 *
 * A user saves two words and sees them newest first, also after a reload.
 * A deleted word stays away after a reload. Entries of another seeded user
 * never appear, also when both users share one browser and its IndexedDB.
 *
 * All `/api/v1` HTTP is fulfilled in the browser. The double keeps entries per
 * bearer token and lists them newest first, like the server. Owner isolation
 * and paging of the real server are covered by learning_entries_rights.rs.
 */
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test, type BrowserContext, type Page } from "@playwright/test";
import {
  DOG_PROFILE,
  DOG_SENSES,
  LANGUAGE_PROFILE_PATH,
  LANGUAGE_SET_VERSION,
  VOCABULARY_ENTRIES_PATH,
  VOCABULARY_LOOKUPS_PATH,
} from "./vocabulary-fixtures";

const ACCOUNT_POLICY_SYNC_PATH = "/api/v1/account-policy/sync";
const ELIGIBLE_POLICY = readFileSync(
  join(
    import.meta.dirname,
    "../../../specs/004-registration-account-policy/contracts/fixtures/v1/states/eligible.json",
  ),
  "utf8",
);

type User = { readonly token: string; readonly accountBindingId: string };

const OWNER: User = {
  token: "fake-id-token-owner",
  accountBindingId: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
};
const OTHER: User = {
  token: "fake-id-token-other",
  accountBindingId: "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb",
};

type Word = { readonly n: number; readonly en: string; readonly ru: string; readonly sr: string };

const DOG: Word = { n: 1, en: "dog", ru: "собака", sr: "pas" };
const CAT: Word = { n: 2, en: "cat", ru: "кошка", sr: "mačka" };
const HORSE: Word = { n: 3, en: "horse", ru: "лошадь", sr: "konj" };
const BIRD: Word = { n: 4, en: "bird", ru: "птица", sr: "ptica" };

type Entry = {
  readonly entryId: string;
  readonly createdAt: string;
  readonly [field: string]: unknown;
};

const id = (kind: string, n: number) => `01937b2a-0000-7000-8000-00000000${kind}0${n}`;

function senses(word: Word) {
  return {
    en: { ...DOG_SENSES.en, senseId: id("a1", word.n), displayForm: word.en },
    ru: { ...DOG_SENSES.ru, senseId: id("a2", word.n), displayForm: word.ru },
    "sr-Latn": { ...DOG_SENSES["sr-Latn"], senseId: id("a3", word.n), displayForm: word.sr },
  };
}

/** LookupResult with one meaning of `word`. */
function lookupResult(word: Word): Record<string, unknown> {
  const { en, ru, "sr-Latn": sr } = senses(word);
  return {
    outcome: "found",
    languageSetVersion: LANGUAGE_SET_VERSION,
    meanings: [
      {
        conceptId: id("c0", word.n),
        subjectType: "word",
        lexicalCategory: "noun",
        typed: en,
        cue: { language: "ru", text: word.ru },
        glossEn: `The animal "${word.en}".`,
        translations: { ru: [ru], "sr-Latn": [sr] },
        preselected: { ru: ru.senseId, "sr-Latn": sr.senseId },
        missingLanguages: [],
        supportCount: 1,
      },
    ],
  };
}

function entry(word: Word, createdAt: string): Entry {
  return {
    entryId: id("f0", word.n),
    conceptId: id("c0", word.n),
    status: "ready",
    languageSetVersion: LANGUAGE_SET_VERSION,
    typedLanguage: "en",
    selections: senses(word),
    missingLanguages: [],
    createdAt,
  };
}

/** Creation times of the owner's first and second save. */
const SAVE_TIMES = ["2026-12-20T10:00:00Z", "2026-12-20T11:00:00Z"] as const;

type Backend = {
  /** Entries by bearer token. */
  readonly entries: Map<string, Entry[]>;
  /** Entry ids of DELETE requests, with the operation id each one carried. */
  readonly deletes: { readonly entryId: string; readonly operationId: string | undefined }[];
};

/** Both users completed onboarding. OTHER has an entry older and one newer than OWNER's. */
async function installBackend(context: BrowserContext): Promise<Backend> {
  const backend: Backend = {
    entries: new Map([
      [OWNER.token, []],
      [OTHER.token, [entry(HORSE, "2026-12-20T09:00:00Z"), entry(BIRD, "2026-12-20T12:00:00Z")]],
    ]),
    deletes: [],
  };
  let saves = 0;
  await context.route("**/api/v1/**", async (route) => {
    const request = route.request();
    const method = request.method();
    const pathname = new URL(request.url()).pathname;
    const headers = await request.allHeaders();
    const user = [OWNER, OTHER].find(({ token }) => headers.authorization === `Bearer ${token}`);
    const json = (status: number, body: unknown) =>
      route.fulfill({
        status,
        contentType: "application/json",
        headers: { "cache-control": "no-store" },
        body: typeof body === "string" ? body : JSON.stringify(body),
      });
    if (user === undefined) {
      await json(401, { code: "authentication_required" });
      return;
    }
    const own = backend.entries.get(user.token) ?? [];
    if (pathname === ACCOUNT_POLICY_SYNC_PATH) {
      await json(200, ELIGIBLE_POLICY);
    } else if (pathname === LANGUAGE_PROFILE_PATH) {
      await json(200, { ...DOG_PROFILE, accountBindingId: user.accountBindingId });
    } else if (pathname === VOCABULARY_LOOKUPS_PATH && method === "GET") {
      // Mounted POST-only route: the availability probe sees 405 (research R9).
      await route.fulfill({ status: 405 });
    } else if (pathname === VOCABULARY_LOOKUPS_PATH) {
      const { form } = request.postDataJSON() as { form: string };
      await json(200, lookupResult(form === CAT.en ? CAT : DOG));
    } else if (pathname === VOCABULARY_ENTRIES_PATH && method === "GET") {
      const newestFirst = [...own].sort((a, b) => b.createdAt.localeCompare(a.createdAt));
      await json(200, { entries: newestFirst });
    } else if (pathname === VOCABULARY_ENTRIES_PATH) {
      const { conceptId } = request.postDataJSON() as { conceptId: string };
      const saved = entry(conceptId === id("c0", CAT.n) ? CAT : DOG, SAVE_TIMES[saves++] ?? "");
      backend.entries.set(user.token, [...own, saved]);
      await json(201, saved);
    } else if (method === "DELETE") {
      const entryId = pathname.slice(VOCABULARY_ENTRIES_PATH.length + 1);
      backend.deletes.push({ entryId, operationId: headers["lewo-operation-id"] });
      backend.entries.set(
        user.token,
        own.filter((item) => item.entryId !== entryId),
      );
      await route.fulfill({ status: 204 });
    } else {
      // The detail opened after a save is not under test.
      await json(503, { code: "temporarily_unavailable" });
    }
  });
  return backend;
}

async function openVocabulary(context: BrowserContext, user: User): Promise<Page> {
  const page = await context.newPage();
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
  }, user.token);
  await page.goto("/");
  await expect(page.locator(".vocabulary-view")).toBeVisible();
  return page;
}

async function saveWord(page: Page, word: Word): Promise<void> {
  await page.locator("#vocabulary-lookup-form").fill(word.en);
  await page.locator("#vocabulary-lookup-form").press("Enter");
  await expect(page.locator(`#vocabulary-lookup-meaning-${id("c0", word.n)}`)).toBeChecked();
  await page.locator(".vocabulary-lookup__save").click();
  await expect(listEntry(page, word)).toBeVisible();
}

function listEntry(page: Page, word: Word) {
  return page.locator(`.vocabulary-list__entry[data-entry-id="${id("f0", word.n)}"]`);
}

/** The list shows exactly `words`, in this order. */
async function expectList(page: Page, words: readonly Word[]): Promise<void> {
  await expect(
    page.locator('.vocabulary-list__entry [data-language="en"] .vocabulary-list__form'),
  ).toHaveText(words.map((word) => word.en));
}

test.describe("vocabulary list e2e (T057, AC-US3-001)", () => {
  test("lists two saved words newest first and keeps a deleted word away after reload", async ({
    context,
  }) => {
    const backend = await installBackend(context);
    const page = await openVocabulary(context, OWNER);
    await expect(page.locator(".vocabulary-list__empty")).toBeVisible();

    await saveWord(page, DOG);
    await saveWord(page, CAT);
    await expectList(page, [CAT, DOG]);
    await page.reload();
    await expectList(page, [CAT, DOG]);

    await listEntry(page, CAT).locator(".vocabulary-list__delete").click();
    await listEntry(page, CAT).locator(".vocabulary-list__confirm").click();
    await expectList(page, [DOG]);
    expect(backend.deletes).toEqual([
      { entryId: id("f0", CAT.n), operationId: expect.any(String) },
    ]);
    await page.reload();
    await expectList(page, [DOG]);
  });

  test("never shows another seeded user's entries", async ({ context }) => {
    const backend = await installBackend(context);
    const ownerPage = await openVocabulary(context, OWNER);
    // Loaded and empty, although OTHER already has two entries.
    await expect(ownerPage.locator(".vocabulary-list__empty")).toBeVisible();
    await saveWord(ownerPage, DOG);
    await expectList(ownerPage, [DOG]);

    // The same browser profile, so both users share IndexedDB.
    const otherPage = await openVocabulary(context, OTHER);
    await expectList(otherPage, [BIRD, HORSE]);

    await ownerPage.reload();
    await expectList(ownerPage, [DOG]);
    await listEntry(ownerPage, DOG).locator(".vocabulary-list__delete").click();
    await listEntry(ownerPage, DOG).locator(".vocabulary-list__confirm").click();
    await expect(ownerPage.locator(".vocabulary-list__empty")).toBeVisible();
    await otherPage.reload();
    await expectList(otherPage, [BIRD, HORSE]);
    expect(backend.entries.get(OTHER.token)).toHaveLength(2);
  });
});
