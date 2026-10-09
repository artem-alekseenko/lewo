/**
 * Playwright keyboard, focus, error, optional-control, and locale coverage
 * (T021, FR-013, AC-US3).
 *
 * Chromium and Firefox are the required engines. Safari/WebKit stays a
 * documented follow-up under FR-013 and is skipped here. Auth uses the
 * explicit test composition (not Vite mode, public env, query, or storage).
 * Policy HTTP is fulfilled in the browser so the flows do not need a live
 * Firebase project or guided_server.
 */
import { expect, test, type Locator, type Page, type Route } from "@playwright/test";
import { FAKE_AUTH_TOKEN } from "../../src/app/auth/fake_auth_token_provider";

const OPAQUE_TERMS_VERSION = "2026-12-30T21:00:00Z";
const OPAQUE_TERMS_DIGEST = "ab".repeat(32);
const OPAQUE_PRIVACY_DIGEST = "cd".repeat(32);
const FIXTURE_EMAIL = "user@example.test";
const FIXTURE_PASSWORD = "keyboard-fixture";

type PolicyBody = {
  state: "consent_required";
  emailVerified: true;
  adultConfirmed: false;
  analytics: boolean;
  marketing: boolean;
  documents: readonly {
    purpose: "terms" | "privacy";
    version: string;
    digest: string;
    locale: string;
    source: string;
    required: true;
  }[];
};

function consentState(analytics = true, marketing = true): PolicyBody {
  return {
    state: "consent_required",
    emailVerified: true,
    adultConfirmed: false,
    analytics,
    marketing,
    documents: [
      {
        purpose: "terms",
        version: OPAQUE_TERMS_VERSION,
        digest: OPAQUE_TERMS_DIGEST,
        locale: "ar",
        source: "https://lewo.app/legal/terms",
        required: true,
      },
      {
        purpose: "privacy",
        version: "privacy-rev-7",
        digest: OPAQUE_PRIVACY_DIGEST,
        locale: "en",
        source: "fixtures:legal/privacy",
        required: true,
      },
    ],
  };
}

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

async function fulfillPolicy(route: Route, body: PolicyBody): Promise<void> {
  await route.fulfill({
    status: 200,
    contentType: "application/json",
    headers: { "cache-control": "no-store" },
    body: JSON.stringify(body),
  });
}

async function installConsentPolicy(page: Page): Promise<void> {
  const state = consentState();
  await page.route("**/api/v1/account-policy/**", async (route) => {
    const pathname = new URL(route.request().url()).pathname;
    if (pathname.endsWith("/sync")) {
      await fulfillPolicy(route, state);
      return;
    }
    if (pathname.endsWith("/choices") && route.request().method() === "POST") {
      const raw = route.request().postData() ?? "{}";
      const submitted = JSON.parse(raw) as {
        analytics?: boolean;
        marketing?: boolean;
      };
      state.analytics = submitted.analytics === true;
      state.marketing = submitted.marketing === true;
      await fulfillPolicy(route, state);
      return;
    }
    await route.fulfill({
      status: 404,
      contentType: "application/json",
      body: JSON.stringify({ code: "policy_unavailable" }),
    });
  });
}

async function expectVisibleKeyboardFocus(locator: Locator): Promise<void> {
  await expect(locator).toBeFocused();
  await expect
    .poll(async () => locator.evaluate((element) => element.matches(":focus-visible")))
    .toBe(true);
}

async function tabUntilFocused(page: Page, locator: Locator): Promise<void> {
  for (let step = 0; step < 30; step += 1) {
    if (await locator.evaluate((element) => element === document.activeElement)) {
      await expectVisibleKeyboardFocus(locator);
      return;
    }
    await page.keyboard.press("Tab");
  }
  await expectVisibleKeyboardFocus(locator);
}

async function pasteIntoFocused(locator: Locator, value: string): Promise<void> {
  await expect(locator).toBeFocused();
  const blocked = await locator.evaluate((element, text) => {
    if (!(element instanceof HTMLInputElement)) {
      return true;
    }
    let prevented = false;
    try {
      const transfer = new DataTransfer();
      transfer.setData("text/plain", text);
      const event = new ClipboardEvent("paste", {
        bubbles: true,
        cancelable: true,
        clipboardData: transfer,
      });
      prevented = !element.dispatchEvent(event);
    } catch {
      const event = new ClipboardEvent("paste", {
        bubbles: true,
        cancelable: true,
      });
      prevented = !element.dispatchEvent(event);
    }
    if (prevented) {
      return true;
    }
    // Email inputs reject selection APIs. Insert only after paste was not cancelled.
    let start = element.value.length;
    let end = element.value.length;
    try {
      if (element.selectionStart !== null) {
        start = element.selectionStart;
      }
      if (element.selectionEnd !== null) {
        end = element.selectionEnd;
      }
    } catch {
      start = element.value.length;
      end = element.value.length;
    }
    element.value = element.value.slice(0, start) + text + element.value.slice(end);
    element.dispatchEvent(
      new InputEvent("input", {
        bubbles: true,
        data: text,
        inputType: "insertFromPaste",
      }),
    );
    return false;
  }, value);
  expect(blocked).toBe(false);
  await expect(locator).toHaveValue(value);
}

async function expectNoSensitivePersistence(page: Page): Promise<void> {
  const stored = await page.evaluate(async () => {
    const names = indexedDB.databases === undefined ? [] : await indexedDB.databases();
    return {
      local: JSON.stringify(window.localStorage),
      session: JSON.stringify(window.sessionStorage),
      databases: names.map((entry) => entry.name ?? ""),
    };
  });
  expect(stored.local).not.toContain(FIXTURE_PASSWORD);
  expect(stored.local).not.toContain(FAKE_AUTH_TOKEN);
  expect(stored.session).not.toContain(FIXTURE_PASSWORD);
  expect(stored.session).not.toContain(FAKE_AUTH_TOKEN);
  expect(stored.databases.join(" ")).not.toMatch(/account-policy|firebase/i);
}

test.describe("account keyboard e2e (T021, FR-013, AC-US3)", () => {
  test.describe.configure({ timeout: 120_000 });
  test.skip(
    ({ browserName }) => browserName === "webkit",
    "FR-013: Safari/WebKit and external screen readers remain documented follow-ups",
  );

  test.beforeEach(async ({ page }) => {
    await installFakeAuth(page);
    await installConsentPolicy(page);
  });

  test("moves heading focus, labels fields, allows paste, and announces errors by keyboard", async ({
    page,
  }) => {
    await page.goto("/");
    const gate = page.locator(".account-gate");
    const title = page.locator("#account-title");
    await expect(gate).toHaveAttribute("lang", "ru");
    await expect(gate).toHaveAttribute("data-policy-state", "consent_required");
    await expect(title).toHaveText("Ваш аккаунт");
    await expectVisibleKeyboardFocus(title);
    await expect
      .poll(async () => title.evaluate((element) => getComputedStyle(element).direction))
      .toBe("ltr");

    const logout = page.getByRole("button", { name: "Выйти" });
    await page.keyboard.press("Tab");
    await expectVisibleKeyboardFocus(logout);
    await page.keyboard.press("Enter");
    await expect(title).toHaveText("Войти в Lewo");
    await expectVisibleKeyboardFocus(title);
    const feedback = page.locator("#account-feedback");
    await expect(feedback).toHaveAttribute("role", "status");
    await expect(feedback).toHaveText("Вы вышли из аккаунта.");

    const email = page.getByLabel("Email");
    await page.keyboard.press("Tab");
    await expectVisibleKeyboardFocus(email);
    await expect(email).toHaveAttribute("type", "email");
    await expect(email).toHaveAttribute("autocomplete", "username");
    await expect(email).toHaveAttribute("name", "email");
    await expect(email).toHaveAttribute("enterkeyhint", "next");
    await pasteIntoFocused(email, FIXTURE_EMAIL);

    const password = page.getByLabel("Пароль");
    await page.keyboard.press("Tab");
    await expectVisibleKeyboardFocus(password);
    await expect(password).toHaveAttribute("id", "current-password");
    await expect(password).toHaveAttribute("autocomplete", "current-password");
    await expect(password).toHaveAttribute("enterkeyhint", "done");
    await pasteIntoFocused(password, FIXTURE_PASSWORD);

    const reveal = page.getByRole("button", { name: "Показать пароль" });
    await page.keyboard.press("Tab");
    await expectVisibleKeyboardFocus(reveal);
    await page.keyboard.press("Enter");
    await expect(password).toHaveAttribute("type", "text");
    await page.keyboard.press("Enter");
    await expect(password).toHaveAttribute("type", "password");

    const submit = page.getByRole("button", { name: "Войти", exact: true });
    await page.keyboard.press("Tab");
    await expectVisibleKeyboardFocus(submit);
    await page.keyboard.press("Enter");
    await expectVisibleKeyboardFocus(feedback);
    await expect(feedback).toHaveAttribute("role", "alert");
    await expect(feedback).toHaveText(
      "Не удалось выполнить действие. Проверьте данные или повторите позже.",
    );
    await expect(email).toHaveAttribute("aria-invalid", "true");
    await expect(password).toHaveAttribute("aria-invalid", "true");
    await expect(email).toHaveAttribute("aria-describedby", /account-feedback/);
    await expect(password).toHaveAttribute("aria-describedby", /account-feedback/);
    await expect(password).toHaveValue("");

    const register = page.getByRole("button", { name: "Регистрация" });
    await tabUntilFocused(page, register);
    await page.keyboard.press("Enter");
    await expect(title).toHaveText("Создать аккаунт");
    await expectVisibleKeyboardFocus(title);
    await expect(page.getByLabel("Пароль")).toHaveAttribute("id", "new-password");
    await expect(page.getByLabel("Пароль")).toHaveAttribute("autocomplete", "new-password");
    await expect(page.getByLabel("Пароль")).toHaveAttribute("name", "new-password");
    await expect(page.getByRole("button", { name: "Создать аккаунт" })).toBeVisible();

    const back = page.getByRole("button", { name: "Уже есть аккаунт" });
    await tabUntilFocused(page, back);
    await page.keyboard.press("Enter");
    await expect(title).toHaveText("Войти в Lewo");
    await expectVisibleKeyboardFocus(title);
    await expect(page.getByLabel("Пароль")).toHaveAttribute("autocomplete", "current-password");

    await tabUntilFocused(page, email);
    await page.keyboard.press("Control+A");
    await page.keyboard.press("Backspace");
    await expect(email).toHaveValue("");
    const reset = page.getByRole("button", { name: "Восстановить пароль" });
    await tabUntilFocused(page, reset);
    await page.keyboard.press("Enter");
    await expectVisibleKeyboardFocus(feedback);
    await expect(feedback).toHaveAttribute("role", "alert");
    await expect(feedback).toHaveText("Укажите email, затем повторите восстановление пароля.");
    await expect(email).toHaveAttribute("aria-invalid", "true");
    await expect(email).toHaveAttribute("aria-describedby", /account-feedback/);
    await expect(password).not.toHaveAttribute("aria-invalid", "true");

    await expectNoSensitivePersistence(page);
  });

  test("toggles optional choices by keyboard without changing access or localizing opaque versions", async ({
    page,
  }) => {
    await page.goto("/");
    const gate = page.locator(".account-gate");
    await expect(gate).toHaveAttribute("data-policy-state", "consent_required");
    await expect(gate).toHaveAttribute("lang", "ru");

    const terms = page.getByRole("link", { name: /Условия использования/ });
    await expect(terms).toHaveText(`Условия использования — ${OPAQUE_TERMS_VERSION}`);
    await expect(terms).toHaveAttribute("href", "https://lewo.app/legal/terms");
    const visible = await gate.innerText();
    expect(visible.normalize("NFC")).toBe(visible);
    expect(visible).toContain(OPAQUE_TERMS_VERSION);
    expect(visible).not.toContain(OPAQUE_TERMS_DIGEST);
    expect(visible).not.toContain(OPAQUE_PRIVACY_DIGEST);
    expect(visible).not.toMatch(/декабря|ديسمبر|בדצמבר/);

    const adult = page.getByLabel("Мне исполнилось 18 лет.");
    await expect.poll(async () => adult.evaluate((element) => (element as HTMLInputElement).required)).toBe(true);

    const analytics = page.getByLabel("Аналитика и необязательные cookies");
    const marketing = page.getByLabel("Маркетинговые письма");
    await expect(analytics).toHaveAttribute("type", "checkbox");
    await expect(marketing).toHaveAttribute("type", "checkbox");
    await expect
      .poll(async () => analytics.evaluate((element) => (element as HTMLInputElement).required))
      .toBe(false);
    await expect
      .poll(async () => marketing.evaluate((element) => (element as HTMLInputElement).required))
      .toBe(false);
    await expect(page.locator(".account-gate__hint")).toHaveText(
      "Отказ не ограничивает доступ. Аналитика и рассылки сейчас не включены.",
    );

    await tabUntilFocused(page, analytics);
    await expect(analytics).toBeChecked();
    await page.keyboard.press("Space");
    await expect(analytics).not.toBeChecked();
    await page.keyboard.press("Tab");
    await expectVisibleKeyboardFocus(marketing);
    await expect(marketing).toBeChecked();
    await page.keyboard.press("Space");
    await expect(marketing).not.toBeChecked();

    const save = page.getByRole("button", { name: "Сохранить предпочтения" });
    await page.keyboard.press("Tab");
    await expectVisibleKeyboardFocus(save);
    const choiceResponse = page.waitForResponse((response) => {
      return (
        new URL(response.url()).pathname === "/api/v1/account-policy/choices" &&
        response.request().method() === "POST"
      );
    });
    await page.keyboard.press("Enter");
    const choice = await choiceResponse;
    expect(choice.ok()).toBe(true);
    const submitted = JSON.parse(choice.request().postData() ?? "{}") as {
      analytics?: boolean;
      marketing?: boolean;
      operationId?: string;
    };
    expect(submitted.analytics).toBe(false);
    expect(submitted.marketing).toBe(false);
    expect(submitted.operationId).toMatch(
      /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/i,
    );
    await expect(gate).toHaveAttribute("data-policy-state", "consent_required");
    await expect(page.locator(".onboarding-view")).toHaveCount(0);
    await expect(analytics).not.toBeChecked();
    await expect(marketing).not.toBeChecked();
  });

  test("focuses the policy error summary when synchronization fails", async ({ page }) => {
    await page.route("**/api/v1/account-policy/sync", async (route) => {
      await route.fulfill({
        status: 503,
        contentType: "application/json",
        headers: { "cache-control": "no-store" },
        body: JSON.stringify({ code: "policy_unavailable" }),
      });
    });
    await page.goto("/");
    const feedback = page.locator("#account-feedback");
    await expect(feedback).toHaveAttribute("role", "alert");
    await expect(feedback).toHaveText("Не удалось проверить доступ. Повторите попытку.");
    await expectVisibleKeyboardFocus(feedback);
    await expect(page.locator(".account-gate")).toHaveAttribute("data-policy-state", "unknown");
    await expect(page.locator(".onboarding-view")).toHaveCount(0);
  });

  test.describe("browser locale ar", () => {
    test.use({ locale: "ar" });

    test("keeps the account chrome Russian and LTR while versions stay opaque", async ({
      page,
    }) => {
      await page.goto("/");
      const gate = page.locator(".account-gate");
      await expect(gate).toHaveAttribute("lang", "ru");
      await expect(gate).toHaveAttribute("data-policy-state", "consent_required");
      await expect
        .poll(async () => gate.evaluate((element) => getComputedStyle(element).direction))
        .toBe("ltr");
      await expect(page.locator("#account-title")).toHaveText("Ваш аккаунт");
      await expect(page.getByRole("link", { name: /Условия использования/ })).toHaveText(
        `Условия использования — ${OPAQUE_TERMS_VERSION}`,
      );
      const hostLanguage = await page.evaluate(() => navigator.language);
      expect(hostLanguage.toLowerCase()).toBe("ar");
    });
  });
});
