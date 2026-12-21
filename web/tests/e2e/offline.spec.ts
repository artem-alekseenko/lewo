/**
 * Playwright offline onboarding e2e (T234, AC-US4-001..004, quickstart §7).
 *
 * Exercises queue / exact retry / expiry / token-pause / account-switch against
 * the composed Vue application. Auth uses T188 FakeAuthTokenProvider via the
 * explicit T193 test composition (not Vite mode, public env, query, or storage).
 * Guided HTTP uses `cargo run -p api_runtime --bin guided_server`. Client
 * behavior is aligned with `offline_sync_*` duplicate-delivery / ack-retry
 * isolation: one stable OperationId, exact replay of a lost response, terminal
 * expiry without resurrection, and exact `(AccountBindingId, OnboardingSessionId)`
 * partition isolation (RISK-010/011, ADR-0007).
 */
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test, type Page, type Request, type Route } from "@playwright/test";
import {
  FAKE_AUTH_TOKEN,
  type FakeAuthTokenSession,
} from "../../src/app/auth/fake_auth_token_provider";
import { installEligibleAccountPolicy } from "./account-policy-fixture";
import {
  GUIDED_SERVER_COMMAND,
  startGuidedServer,
  type GuidedServerHandle,
} from "./guided-server";

const OFFLINE_DB_NAME = "lewo-onboarding-offline";
const OFFLINE_PARTITIONS_STORE = "partitions";

const REVIEWED_CATALOGUE_PATH = join(
  dirname(fileURLToPath(import.meta.url)),
  "../../../backend/bootstrap/language-catalogue/v1.json",
);

const SCREEN_RESOLVE_PATH = "/api/v1/onboarding/screen-documents:resolve";
const LANGUAGE_PROFILE_PATH = "/api/v1/language-profile";
const LANGUAGE_PROFILE_MUTATIONS_PATH = "/api/v1/language-profile/mutations";
const ONBOARDING_EVENTS_PATH = "/api/v1/onboarding/events";

const OTHER_ACCOUNT_TOKEN = "fake-id-token-other-account";
const OTHER_ACCOUNT_BINDING_ID = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
const OTHER_ONBOARDING_SESSION_ID = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbb01";
const OTHER_OPERATION_ID = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbb02";
const OTHER_SCREEN_DOCUMENT_ID = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbb03";
const OTHER_CORRELATION_ID = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbb04";

type ReviewedCatalogue = {
  readonly options: readonly {
    readonly languageOptionId: string;
    readonly languageSubtag: string;
  }[];
};

type ScreenDocumentBody = {
  accountBindingId?: string;
  onboardingSessionId?: string;
  operationId?: string;
  screenDocumentId?: string;
  correlationId?: string;
  currentProfile?: { accountBindingId?: string };
};

type OfflinePartitionRecord = {
  readonly accountBindingId?: string;
  readonly onboardingSessionId?: string;
  readonly hidden?: boolean;
  readonly document?: ScreenDocumentBody;
  readonly pendingMutation?: {
    readonly operationId?: string;
    readonly request?: Record<string, unknown>;
    readonly operationExpiresAt?: string;
  };
  readonly pendingEvent?: unknown;
};

type TestWindow = Window & {
  __LEWO_EXPLICIT_AUTH_COMPOSITION__?: {
    kind: "test";
    session: FakeAuthTokenSession;
  };
  __LEWO_TEST_AUTH_TOKEN_PROVIDER__?: {
    setSession(session: FakeAuthTokenSession): void;
    getValidIdToken(): Promise<string>;
  };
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
const CHANGED_LEARNING_OPTION_ID = optionIdForSubtag("ru");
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

function pathnameOf(url: string): string {
  return new URL(url).pathname;
}

function isMutationPost(request: Request): boolean {
  return (
    pathnameOf(request.url()) === LANGUAGE_PROFILE_MUTATIONS_PATH &&
    request.method() === "POST"
  );
}

async function installFakeAuth(page: Page, token: string): Promise<void> {
  await installEligibleAccountPolicy(page);
  await page.addInitScript((nextToken: string) => {
    (window as TestWindow).__LEWO_EXPLICIT_AUTH_COMPOSITION__ = {
      kind: "test",
      session: { kind: "valid", token: nextToken },
    };
  }, token);
}

async function setFakeAuthSession(
  page: Page,
  session: FakeAuthTokenSession,
): Promise<void> {
  const kind = session.kind;
  const token = session.kind === "valid" ? session.token : "";
  await page.evaluate(
    ({ nextKind, nextToken }) => {
      const provider = (window as TestWindow).__LEWO_TEST_AUTH_TOKEN_PROVIDER__;
      if (provider === undefined) {
        throw new Error("test auth token provider was not installed");
      }
      if (nextKind === "valid") {
        if (nextToken.length === 0) {
          throw new Error("valid test auth session requires a token");
        }
        provider.setSession({ kind: "valid", token: nextToken });
        return;
      }
      if (nextKind === "expired") {
        provider.setSession({ kind: "expired" });
        return;
      }
      if (nextKind === "invalid") {
        provider.setSession({ kind: "invalid" });
        return;
      }
      if (nextKind === "absent") {
        provider.setSession({ kind: "absent" });
        return;
      }
      provider.setSession({ kind: "unavailable" });
    },
    { nextKind: kind, nextToken: token },
  );
}

async function readFakeAuthToken(page: Page): Promise<string> {
  return page.evaluate(async () => {
    const provider = (window as TestWindow).__LEWO_TEST_AUTH_TOKEN_PROVIDER__;
    if (provider === undefined) {
      throw new Error("test auth token provider was not installed");
    }
    return provider.getValidIdToken();
  });
}

async function completeGuidedForm(page: Page): Promise<void> {
  await expect(page.locator(".app__title")).toHaveText("Lewo");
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
}

const abortMutation = (route: Route): Promise<void> => route.abort("internetdisconnected");

async function disconnectMutations(page: Page): Promise<void> {
  await page.route(`**${LANGUAGE_PROFILE_MUTATIONS_PATH}`, abortMutation);
}

async function reconnectMutations(page: Page): Promise<void> {
  await page.unroute(`**${LANGUAGE_PROFILE_MUTATIONS_PATH}`, abortMutation);
}

async function readOfflinePartitions(page: Page): Promise<OfflinePartitionRecord[]> {
  return page.evaluate(
    async ({ dbName, storeName }) => {
      const db = await new Promise<IDBDatabase>((resolve, reject) => {
        const request = indexedDB.open(dbName);
        request.onsuccess = () => {
          resolve(request.result);
        };
        request.onerror = () => {
          reject(request.error ?? new Error("indexedDB open failed"));
        };
      });
      try {
        if (!db.objectStoreNames.contains(storeName)) {
          return [];
        }
        const tx = db.transaction(storeName, "readonly");
        const store = tx.objectStore(storeName);
        return await new Promise<OfflinePartitionRecord[]>((resolve, reject) => {
          const request = store.getAll();
          request.onsuccess = () => {
            resolve(request.result as OfflinePartitionRecord[]);
          };
          request.onerror = () => {
            reject(request.error ?? new Error("indexedDB getAll failed"));
          };
        });
      } finally {
        db.close();
      }
    },
    { dbName: OFFLINE_DB_NAME, storeName: OFFLINE_PARTITIONS_STORE },
  );
}

async function waitForQueuedMutation(
  page: Page,
  operationId: string,
): Promise<OfflinePartitionRecord> {
  let matched: OfflinePartitionRecord | undefined;
  await expect
    .poll(
      async () => {
        const rows = await readOfflinePartitions(page);
        matched = rows.find(
          (row) =>
            row.pendingMutation?.operationId === operationId &&
            row.pendingMutation.request?.operationId === operationId,
        );
        return matched !== undefined;
      },
      { timeout: 15_000 },
    )
    .toBe(true);
  if (matched === undefined) {
    throw new Error("queued mutation partition was not found");
  }
  return matched;
}

function assertPartitionHasNoForbiddenIdentity(record: OfflinePartitionRecord): void {
  const serialized = JSON.stringify(record);
  expect(serialized).not.toMatch(/productUserId|firebaseUid|firebaseUID|idToken|"jwt"/i);
}

type OwnerProfileSnapshot =
  | { readonly status: 404 }
  | {
      readonly status: 200;
      readonly version: number;
      readonly nativeOptionId: string | undefined;
      readonly learningOptionId: string | undefined;
      readonly targetOptionIds: readonly string[];
    };

type GuidedMutationError = {
  readonly status: number;
  readonly code: unknown;
  readonly messageId: unknown;
  readonly context: {
    readonly operationId?: unknown;
    readonly retryable?: unknown;
  };
};

async function captureOwnerProfile(page: Page): Promise<OwnerProfileSnapshot> {
  const persistedProfile = await page.request.get(LANGUAGE_PROFILE_PATH, {
    headers: { Authorization: `Bearer ${FAKE_AUTH_TOKEN}` },
  });
  if (persistedProfile.status() === 404) {
    return { status: 404 };
  }
  expect(persistedProfile.ok()).toBe(true);
  const profileBody = (await persistedProfile.json()) as {
    readonly version?: number;
    readonly nativeLanguage?: { readonly optionId?: string };
    readonly learningLanguage?: { readonly optionId?: string };
    readonly targetLanguages?: readonly { readonly optionId?: string }[];
  };
  return {
    status: 200,
    version: profileBody.version ?? Number.NaN,
    nativeOptionId: profileBody.nativeLanguage?.optionId,
    learningOptionId: profileBody.learningLanguage?.optionId,
    targetOptionIds: (profileBody.targetLanguages ?? []).map((target) => target.optionId ?? ""),
  };
}

function requireQueuedMutationRequest(
  queued: OfflinePartitionRecord,
): Record<string, unknown> {
  const request = queued.pendingMutation?.request;
  if (request === undefined) {
    throw new Error("queued mutation request was missing");
  }
  return request;
}

function changedCanonicalMutation(
  original: Record<string, unknown>,
): Record<string, unknown> {
  expect(original.learningLanguageOptionId).toBe(LEARNING_OPTION_ID);
  expect(CHANGED_LEARNING_OPTION_ID).not.toBe(LEARNING_OPTION_ID);
  return {
    ...original,
    learningLanguageOptionId: CHANGED_LEARNING_OPTION_ID,
  };
}

async function readGuidedMutationError(response: {
  status(): number;
  json(): Promise<unknown>;
}): Promise<GuidedMutationError> {
  const body = (await response.json()) as {
    readonly code?: unknown;
    readonly messageId?: unknown;
    readonly context?: {
      readonly operationId?: unknown;
      readonly retryable?: unknown;
    };
  };
  return {
    status: response.status(),
    code: body.code,
    messageId: body.messageId,
    context: {
      operationId: body.context?.operationId,
      ...(body.context?.retryable !== undefined
        ? { retryable: body.context.retryable }
        : {}),
    },
  };
}

function documentForOtherAccount(source: ScreenDocumentBody): ScreenDocumentBody {
  const clone = structuredClone(source);
  clone.accountBindingId = OTHER_ACCOUNT_BINDING_ID;
  clone.onboardingSessionId = OTHER_ONBOARDING_SESSION_ID;
  clone.operationId = OTHER_OPERATION_ID;
  clone.screenDocumentId = OTHER_SCREEN_DOCUMENT_ID;
  clone.correlationId = OTHER_CORRELATION_ID;
  if (clone.currentProfile !== undefined) {
    clone.currentProfile = {
      ...clone.currentProfile,
      accountBindingId: OTHER_ACCOUNT_BINDING_ID,
    };
  }
  return clone;
}

async function expectNoPersistedProfile(page: Page): Promise<void> {
  const persistedProfile = await page.request.get(LANGUAGE_PROFILE_PATH, {
    headers: { Authorization: `Bearer ${FAKE_AUTH_TOKEN}` },
  });
  expect(persistedProfile.status()).toBe(404);
}

async function requireGuidedServer(
  handle: GuidedServerHandle | undefined,
): Promise<GuidedServerHandle> {
  if (handle === undefined) {
    throw new Error("guided_server was not started");
  }
  return handle;
}

test.describe("offline onboarding e2e (T234)", () => {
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

  test("queues one mutation, pauses on token expiry, isolates account-switch partitions, and exact-retries a lost response (AC-US4-001/002/004, RISK-010/011, ADR-0007)", async ({
    page,
  }) => {
    await installFakeAuth(page, FAKE_AUTH_TOKEN);

    const mutationPosts: Request[] = [];
    page.on("request", (request) => {
      const url = new URL(request.url());
      if (!url.pathname.startsWith("/api/v1/")) {
        return;
      }
      expect(url.pathname).not.toBe(ONBOARDING_EVENTS_PATH);
      if (isMutationPost(request)) {
        mutationPosts.push(request);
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
    expect(resolveHttp.status()).toBe(200);
    const resolvedDocument = (await resolveHttp.json()) as ScreenDocumentBody;
    expect(resolvedDocument.accountBindingId).toEqual(expect.any(String));
    expect(resolvedDocument.onboardingSessionId).toEqual(expect.any(String));
    expect(resolvedDocument.operationId).toEqual(expect.any(String));
    const originalOperationId = resolvedDocument.operationId ?? "";
    const originalBindingId = resolvedDocument.accountBindingId ?? "";
    const originalSessionId = resolvedDocument.onboardingSessionId ?? "";

    await completeGuidedForm(page);
    await disconnectMutations(page);
    await page.locator('[data-action-type="submit_language_profile"]').click();
    await expect(page.locator(".onboarding-view")).toHaveAttribute(
      "data-phase",
      "reconnect_required",
      { timeout: 15_000 },
    );
    await expect(page.locator(".onboarding-view__status")).toHaveText(
      "Connection lost. Try again.",
    );

    const queued = await waitForQueuedMutation(page, originalOperationId);
    expect(queued.accountBindingId).toBe(originalBindingId);
    expect(queued.onboardingSessionId).toBe(originalSessionId);
    expect(queued.hidden).toBe(false);
    expect(queued.document?.operationId).toBe(originalOperationId);
    expect(queued.pendingMutation?.operationExpiresAt).toEqual(expect.any(String));
    assertPartitionHasNoForbiddenIdentity(queued);
    expect(mutationPosts.length).toBeGreaterThanOrEqual(1);
    expect(jsonBody(mutationPosts[0] as Request).operationId).toBe(originalOperationId);
    expect(jsonBody(mutationPosts[0] as Request)).not.toHaveProperty("accountBindingId");
    expect(jsonBody(mutationPosts[0] as Request)).not.toHaveProperty("productUserId");
    const mutationCountAfterQueue = mutationPosts.length;

    await setFakeAuthSession(page, { kind: "expired" });
    await page.locator('[data-action="retry-reconnect"]').click();
    await expect(page.locator(".onboarding-view")).toHaveAttribute(
      "data-phase",
      "authentication_paused",
      { timeout: 15_000 },
    );
    await expect(page.locator(".onboarding-view__status")).toHaveText(
      "Sign-in is required to continue.",
    );
    expect(mutationPosts.length).toBe(mutationCountAfterQueue);
    const stillQueued = await waitForQueuedMutation(page, originalOperationId);
    expect(stillQueued.accountBindingId).toBe(originalBindingId);

    await setFakeAuthSession(page, {
      kind: "valid",
      token: OTHER_ACCOUNT_TOKEN,
    });
    expect(await readFakeAuthToken(page)).toBe(OTHER_ACCOUNT_TOKEN);
    await reconnectMutations(page);
    const mutationCountBeforeForeignToken = mutationPosts.length;
    await page.locator('[data-action="resume-after-authentication"]').click();
    await expect(page.locator(".onboarding-view")).toHaveAttribute(
      "data-phase",
      "authentication_paused",
      { timeout: 15_000 },
    );
    await expect
      .poll(() => mutationPosts.length, { timeout: 15_000 })
      .toBeGreaterThan(mutationCountBeforeForeignToken);
    const otherAccountMutation = mutationPosts.at(-1);
    expect(otherAccountMutation).toBeDefined();
    expect(bearerFrom(otherAccountMutation as Request)).toBe(OTHER_ACCOUNT_TOKEN);
    expect(jsonBody(otherAccountMutation as Request).operationId).toBe(
      originalOperationId,
    );
    const afterForeignToken = await waitForQueuedMutation(page, originalOperationId);
    expect(afterForeignToken.accountBindingId).toBe(originalBindingId);
    expect(afterForeignToken.onboardingSessionId).toBe(originalSessionId);
    await expectNoPersistedProfile(page);

    await setFakeAuthSession(page, { kind: "valid", token: FAKE_AUTH_TOKEN });
    await disconnectMutations(page);

    const page2 = await page.context().newPage();
    await installFakeAuth(page2, OTHER_ACCOUNT_TOKEN);
    const otherDocument = documentForOtherAccount(resolvedDocument);
    await page2.route(`**${SCREEN_RESOLVE_PATH}`, async (route) => {
      if (route.request().method() !== "POST") {
        await route.fallback();
        return;
      }
      await route.fulfill({
        status: 200,
        contentType: "application/json",
        body: JSON.stringify(otherDocument),
      });
    });
    const page2Mutations: string[] = [];
    page2.on("request", (request) => {
      if (isMutationPost(request)) {
        page2Mutations.push(String(jsonBody(request).operationId ?? ""));
      }
    });
    await page2.goto("/");
    await expect(page2.locator(".onboarding-view")).toHaveAttribute(
      "data-phase",
      "editing",
      { timeout: 15_000 },
    );
    await expect(page2.locator(".onboarding-view")).not.toHaveAttribute(
      "data-phase",
      "reconnect_required",
    );
    await expect(page2.locator(".onboarding-view__status")).not.toHaveText(
      "Connection lost. Try again.",
    );
    expect(page2Mutations).not.toContain(originalOperationId);

    const partitions = await readOfflinePartitions(page2);
    const originalPartition = partitions.find(
      (row) =>
        row.accountBindingId === originalBindingId &&
        row.onboardingSessionId === originalSessionId,
    );
    const otherPartition = partitions.find(
      (row) =>
        row.accountBindingId === OTHER_ACCOUNT_BINDING_ID &&
        row.onboardingSessionId === OTHER_ONBOARDING_SESSION_ID,
    );
    expect(originalPartition?.pendingMutation?.operationId).toBe(originalOperationId);
    expect(otherPartition).toBeDefined();
    expect(otherPartition?.pendingMutation).toBeUndefined();
    expect(otherPartition?.document?.operationId).toBe(OTHER_OPERATION_ID);
    for (const row of partitions) {
      assertPartitionHasNoForbiddenIdentity(row);
      if (row.accountBindingId === OTHER_ACCOUNT_BINDING_ID) {
        expect(row.pendingMutation?.operationId).not.toBe(originalOperationId);
      }
    }
    await expectNoPersistedProfile(page);
    await page2.close();
    await reconnectMutations(page);

    let mutationFetches = 0;
    await page.route(`**${LANGUAGE_PROFILE_MUTATIONS_PATH}`, async (route) => {
      if (route.request().method() !== "POST") {
        await route.fallback();
        return;
      }
      mutationFetches += 1;
      if (mutationFetches === 1) {
        await route.fetch();
        await route.abort("failed");
        return;
      }
      await route.continue();
    });

    await page.locator('[data-action="resume-after-authentication"]').click();
    await expect(page.locator(".onboarding-view")).toHaveAttribute(
      "data-phase",
      "reconnect_required",
      { timeout: 15_000 },
    );
    await waitForQueuedMutation(page, originalOperationId);

    await page.locator('[data-action="retry-reconnect"]').click();
    await expect(page.locator(".onboarding-view")).toHaveAttribute(
      "data-phase",
      "completed",
      { timeout: 15_000 },
    );
    await expect(page.locator(".onboarding-view__status")).toHaveText(
      "Language profile saved.",
    );

    const replayed = mutationPosts.filter(
      (request) => jsonBody(request).operationId === originalOperationId,
    );
    expect(replayed.length).toBeGreaterThanOrEqual(2);
    expect(new Set(replayed.map((request) => jsonBody(request).operationId)).size).toBe(
      1,
    );
    expect(bearerFrom(replayed.at(-1) as Request)).toBe(FAKE_AUTH_TOKEN);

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

    const afterSuccess = await readOfflinePartitions(page);
    const originalAfterSuccess = afterSuccess.find(
      (row) =>
        row.accountBindingId === originalBindingId &&
        row.onboardingSessionId === originalSessionId,
    );
    expect(originalAfterSuccess?.pendingMutation).toBeUndefined();
  });

  test("treats changed-payload reuse as operation_identifier_reused without changing LanguageSet (AC-US4-003, RISK-010)", async ({
    page,
  }) => {
    await installFakeAuth(page, FAKE_AUTH_TOKEN);
    const resolveResponse = page.waitForResponse((response) => {
      return (
        pathnameOf(response.url()) === SCREEN_RESOLVE_PATH &&
        response.request().method() === "POST"
      );
    });
    await page.goto("/");
    const resolvedDocument = (await (await resolveResponse).json()) as ScreenDocumentBody;
    const originalOperationId = resolvedDocument.operationId ?? "";

    await completeGuidedForm(page);
    await disconnectMutations(page);
    await page.locator('[data-action-type="submit_language_profile"]').click();
    await expect(page.locator(".onboarding-view")).toHaveAttribute(
      "data-phase",
      "reconnect_required",
      { timeout: 15_000 },
    );
    const queued = await waitForQueuedMutation(page, originalOperationId);
    const originalRequest = requireQueuedMutationRequest(queued);
    expect(originalRequest.operationId).toBe(originalOperationId);
    expect(originalRequest.learningLanguageOptionId).toBe(LEARNING_OPTION_ID);
    const changedRequest = changedCanonicalMutation(originalRequest);

    const firstUse = await page.request.post(LANGUAGE_PROFILE_MUTATIONS_PATH, {
      headers: {
        Authorization: `Bearer ${FAKE_AUTH_TOKEN}`,
        "Content-Type": "application/json",
      },
      data: originalRequest,
    });
    expect(firstUse.ok()).toBe(true);
    const firstUseBody = (await firstUse.json()) as { readonly kind?: string };
    expect(["accepted", "unchanged"]).toContain(firstUseBody.kind);

    const server = await requireGuidedServer(guided);
    const profileBeforeReuse = await captureOwnerProfile(page);
    const languageSetCountBeforeReuse = await server.countPersistedLanguageSets();
    expect(profileBeforeReuse).toEqual({
      status: 200,
      version: 1,
      nativeOptionId: NATIVE_OPTION_ID,
      learningOptionId: LEARNING_OPTION_ID,
      targetOptionIds: [TARGET_OPTION_ID],
    });

    await reconnectMutations(page);
    let forwardedPayload: Record<string, unknown> | undefined;
    await page.route(`**${LANGUAGE_PROFILE_MUTATIONS_PATH}`, async (route) => {
      if (route.request().method() !== "POST") {
        await route.fallback();
        return;
      }
      forwardedPayload = changedCanonicalMutation(jsonBody(route.request()));
      expect(forwardedPayload.operationId).toBe(originalOperationId);
      expect(forwardedPayload.learningLanguageOptionId).toBe(CHANGED_LEARNING_OPTION_ID);
      expect(forwardedPayload).toEqual(changedRequest);
      const guidedResponse = await route.fetch({
        postData: JSON.stringify(forwardedPayload),
      });
      await route.fulfill({ response: guidedResponse });
    });

    const reusedResponse = page.waitForResponse((response) => {
      return isMutationPost(response.request()) && response.status() === 409;
    });
    await page.locator('[data-action="retry-reconnect"]').click();
    const reusedHttp = await reusedResponse;
    const reusedError = await readGuidedMutationError(reusedHttp);
    expect(reusedError).toEqual({
      status: 409,
      code: "operation_identifier_reused",
      messageId: "error.operation_identifier_reused",
      context: { operationId: originalOperationId },
    });
    expect(forwardedPayload?.learningLanguageOptionId).toBe(CHANGED_LEARNING_OPTION_ID);

    const profileAfterReuse = await captureOwnerProfile(page);
    expect(profileAfterReuse).toEqual(profileBeforeReuse);
    expect(await server.countPersistedLanguageSets()).toBe(languageSetCountBeforeReuse);
    expect(await server.loadPersistedLanguageSetVersionOne()).toEqual({
      version: 1,
      nativeOptionId: NATIVE_OPTION_ID,
      learningOptionId: LEARNING_OPTION_ID,
      targetOptionIds: [TARGET_OPTION_ID],
    });

    await expect(page.locator(".onboarding-view")).toHaveAttribute(
      "data-phase",
      "editing",
      { timeout: 15_000 },
    );
    await expect
      .poll(async () => {
        const rows = await readOfflinePartitions(page);
        return rows.some((row) => row.pendingMutation?.operationId === originalOperationId);
      })
      .toBe(false);
  });

  test("maps operation_expired without creating or replaying a LanguageSet version (AC-US4-003, RISK-010)", async ({
    page,
  }) => {
    await installFakeAuth(page, FAKE_AUTH_TOKEN);
    const resolveResponse = page.waitForResponse((response) => {
      return (
        pathnameOf(response.url()) === SCREEN_RESOLVE_PATH &&
        response.request().method() === "POST"
      );
    });
    await page.goto("/");
    const resolvedDocument = (await (await resolveResponse).json()) as ScreenDocumentBody;
    const originalOperationId = resolvedDocument.operationId ?? "";

    await completeGuidedForm(page);
    await disconnectMutations(page);
    await page.locator('[data-action-type="submit_language_profile"]').click();
    await expect(page.locator(".onboarding-view")).toHaveAttribute(
      "data-phase",
      "reconnect_required",
      { timeout: 15_000 },
    );
    const queued = await waitForQueuedMutation(page, originalOperationId);
    const originalRequest = requireQueuedMutationRequest(queued);
    expect(originalRequest.operationId).toBe(originalOperationId);

    const firstUse = await page.request.post(LANGUAGE_PROFILE_MUTATIONS_PATH, {
      headers: {
        Authorization: `Bearer ${FAKE_AUTH_TOKEN}`,
        "Content-Type": "application/json",
      },
      data: originalRequest,
    });
    expect(firstUse.ok()).toBe(true);
    const firstUseBody = (await firstUse.json()) as { readonly kind?: string };
    expect(["accepted", "unchanged"]).toContain(firstUseBody.kind);

    const server = await requireGuidedServer(guided);
    await server.expireAuthorizedOperation(originalOperationId);

    const profileBeforeExpiry = await captureOwnerProfile(page);
    const languageSetCountBeforeExpiry = await server.countPersistedLanguageSets();
    expect(profileBeforeExpiry.status).toBe(200);

    await reconnectMutations(page);
    const expiredResponse = page.waitForResponse((response) => {
      return isMutationPost(response.request()) && response.status() === 410;
    });
    await page.locator('[data-action="retry-reconnect"]').click();
    const expiredHttp = await expiredResponse;
    const expiredError = await readGuidedMutationError(expiredHttp);
    expect(expiredError).toEqual({
      status: 410,
      code: "operation_expired",
      messageId: "error.operation_expired",
      context: { operationId: originalOperationId, retryable: false },
    });

    const profileAfterExpiry = await captureOwnerProfile(page);
    expect(profileAfterExpiry).toEqual(profileBeforeExpiry);
    expect(await server.countPersistedLanguageSets()).toBe(languageSetCountBeforeExpiry);
    if (profileBeforeExpiry.status === 200) {
      expect(await server.loadPersistedLanguageSetVersionOne()).toEqual({
        version: profileBeforeExpiry.version,
        nativeOptionId: profileBeforeExpiry.nativeOptionId,
        learningOptionId: profileBeforeExpiry.learningOptionId,
        targetOptionIds: profileBeforeExpiry.targetOptionIds,
      });
    }

    await expect(page.locator(".onboarding-view")).toHaveAttribute(
      "data-phase",
      "terminal_failure",
      { timeout: 15_000 },
    );
    await expect(page.locator(".onboarding-view__status")).toHaveAttribute(
      "data-fallback-reason",
      "operation_expired",
    );
    await expect
      .poll(async () => {
        const rows = await readOfflinePartitions(page);
        return rows.some((row) => row.pendingMutation !== undefined);
      })
      .toBe(false);
  });

});
