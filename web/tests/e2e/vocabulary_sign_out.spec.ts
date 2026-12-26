/**
 * Sign-out deletes every vocabulary queue in a real browser (032 T005, FR-004,
 * AC-US2-001).
 *
 * The browser holds queues of two accounts in IndexedDB. The person signs in,
 * the policy stays consent-required so the vocabulary is never shown, and a
 * click on «Выйти» leaves the queue store empty. Auth uses the explicit test
 * composition; policy HTTP is fulfilled in the browser.
 */
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { FAKE_AUTH_TOKEN } from "../../src/app/auth/fake_auth_token_provider";
import {
  VOCABULARY_QUEUE_DB_NAME,
  VOCABULARY_QUEUE_DB_VERSION,
  VOCABULARY_QUEUE_STORE,
} from "../../src/features/vocabulary/application/save_entry";

const CONSENT_REQUIRED = readFileSync(
  join(
    import.meta.dirname,
    "../../../contracts/account-policy/fixtures/v1/states/consent-required-missing-evidence.json",
  ),
  "utf8",
);

const QUEUE = {
  name: VOCABULARY_QUEUE_DB_NAME,
  version: VOCABULARY_QUEUE_DB_VERSION,
  store: VOCABULARY_QUEUE_STORE,
} as const;

type Queue = typeof QUEUE;

async function seedQueues(page: Page, ids: readonly string[]): Promise<void> {
  await page.evaluate(
    async ({ queue, ids }: { queue: Queue; ids: readonly string[] }) => {
      const db = await new Promise<IDBDatabase>((resolve, reject) => {
        const request = indexedDB.open(queue.name, queue.version);
        request.onupgradeneeded = () => {
          request.result.createObjectStore(queue.store, { keyPath: "accountBindingId" });
        };
        request.onsuccess = () => resolve(request.result);
        request.onerror = () => reject(request.error ?? new Error("open failed"));
      });
      await new Promise<void>((resolve, reject) => {
        const tx = db.transaction(queue.store, "readwrite");
        for (const accountBindingId of ids) {
          tx.objectStore(queue.store).put({ accountBindingId, operations: [] });
        }
        tx.oncomplete = () => resolve();
        tx.onerror = () => reject(tx.error ?? new Error("seed failed"));
      });
      db.close();
    },
    { queue: QUEUE, ids },
  );
}

async function queueCount(page: Page): Promise<number> {
  return page.evaluate(async (queue: Queue) => {
    const db = await new Promise<IDBDatabase>((resolve, reject) => {
      const request = indexedDB.open(queue.name, queue.version);
      request.onsuccess = () => resolve(request.result);
      request.onerror = () => reject(request.error ?? new Error("open failed"));
    });
    try {
      return await new Promise<number>((resolve, reject) => {
        const request = db.transaction(queue.store).objectStore(queue.store).count();
        request.onsuccess = () => resolve(request.result);
        request.onerror = () => reject(request.error ?? new Error("count failed"));
      });
    } finally {
      db.close();
    }
  }, QUEUE);
}

test("sign-out empties the vocabulary queues although the vocabulary was never shown", async ({
  page,
}) => {
  await page.addInitScript((token: string) => {
    (
      window as Window & {
        __LEWO_EXPLICIT_AUTH_COMPOSITION__?: {
          kind: "test";
          session: { kind: "valid"; token: string };
        };
      }
    ).__LEWO_EXPLICIT_AUTH_COMPOSITION__ = { kind: "test", session: { kind: "valid", token } };
  }, FAKE_AUTH_TOKEN);
  await page.route("**/api/v1/**", async (route) => {
    if (new URL(route.request().url()).pathname === "/api/v1/account-policy/sync") {
      await route.fulfill({
        status: 200,
        contentType: "application/json",
        headers: { "cache-control": "no-store" },
        body: CONSENT_REQUIRED,
      });
      return;
    }
    await route.abort();
  });

  await page.goto("/");
  const gate = page.locator(".account-gate");
  await expect(gate).toHaveAttribute("data-policy-state", "consent_required");
  await seedQueues(page, [
    "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
    "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb",
  ]);
  expect(await queueCount(page)).toBe(2);

  await page.getByRole("button", { name: "Выйти", exact: true }).click();

  await expect(page.locator("#account-title")).toHaveText("Войти в Lewo");
  await expect(page.locator(".vocabulary-view")).toHaveCount(0);
  await expect.poll(() => queueCount(page)).toBe(0);
});
