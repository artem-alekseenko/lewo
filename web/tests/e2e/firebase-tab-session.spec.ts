import { expect, test } from "@playwright/test";
import { VITE_PLAYWRIGHT_ORIGIN } from "../../vite-playwright-origin";

const FIREBASE_AUTH_ORIGIN = "https://identitytoolkit.googleapis.com";
const POLICY_SYNC = `${VITE_PLAYWRIGHT_ORIGIN}/api/v1/account-policy/sync`;
const EMAIL = "tab-session@example.test";
const PASSWORD = "tab-session-fixture-password";
const USER_ID = "tab-session-user";

test("retains Firebase sign-in only in the current tab until sign-out", async ({
  page,
  context,
}) => {
  const issuedAt = Math.floor(Date.now() / 1000);
  // The browser SDK reads token claims. The policy route below handles the
  // synthetic token locally, so this fixture never reaches a verifier.
  const idToken = [
    { alg: "RS256", typ: "JWT" },
    { sub: USER_ID, iat: issuedAt, exp: issuedAt + 3600, auth_time: issuedAt },
  ]
    .map((segment) => Buffer.from(JSON.stringify(segment)).toString("base64url"))
    .concat("fixture-signature")
    .join(".");

  await context.route(
    (url) => url.origin !== VITE_PLAYWRIGHT_ORIGIN || url.pathname.startsWith("/api/"),
    async (route) => {
      const request = route.request();
      const { origin, pathname } = new URL(request.url());
      const endpoint = origin + pathname;

      if (request.method() !== "POST") {
        await route.abort();
        return;
      }

      switch (endpoint) {
        case `${FIREBASE_AUTH_ORIGIN}/v1/accounts:signInWithPassword`:
          expect(request.postDataJSON()).toMatchObject({ email: EMAIL, password: PASSWORD });
          await route.fulfill({
            json: {
              localId: USER_ID,
              email: EMAIL,
              idToken,
              refreshToken: "synthetic-tab-session-refresh",
              expiresIn: "3600",
            },
          });
          break;
        case `${FIREBASE_AUTH_ORIGIN}/v1/accounts:lookup`:
          expect(request.postDataJSON()).toMatchObject({ idToken });
          await route.fulfill({
            json: { users: [{ localId: USER_ID, email: EMAIL, emailVerified: true }] },
          });
          break;
        case POLICY_SYNC:
          expect(request.headers().authorization).toBe(`Bearer ${idToken}`);
          await route.fulfill({
            headers: { "cache-control": "no-store" },
            json: {
              state: "subscription_required",
              emailVerified: true,
              adultConfirmed: true,
              analytics: false,
              marketing: false,
              documents: [],
            },
          });
          break;
        default:
          await route.abort();
      }
    },
  );

  const signIn = page.getByRole("button", { name: "Войти", exact: true });
  const signOut = page.getByRole("button", { name: "Выйти", exact: true });
  const gate = page.locator(".account-gate");

  await test.step("sign in through the password form", async () => {
    await page.goto("/");
    await page.getByLabel("Email", { exact: true }).fill(EMAIL);
    await page.getByLabel("Пароль", { exact: true }).fill(PASSWORD);
    await signIn.click();
    await expect(gate).toHaveAttribute("data-policy-state", "subscription_required");
  });

  await test.step("restore sign-in and synchronize policy after reloading the same tab", async () => {
    await page.reload();
    await expect(gate).toHaveAttribute("data-policy-state", "subscription_required");
    await expect(signOut).toBeVisible();
  });

  await test.step("start signed out in an independent tab", async () => {
    // A new tab without an opener shares localStorage but has its own sessionStorage.
    const independentTab = await context.newPage();
    await independentTab.goto("/");
    await expect(independentTab.getByRole("button", { name: "Войти", exact: true })).toBeVisible();
    await independentTab.close();
  });

  await test.step("stay signed out after reloading", async () => {
    await signOut.click();
    await expect(signIn).toBeVisible();
    await page.reload();
    await expect(signIn).toBeVisible();
  });
});
