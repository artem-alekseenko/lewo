/**
 * Eligible account policy for specs that run against guided_server.
 *
 * AccountGate (feature 004) mounts onboarding only after `account-policy/sync`
 * reports `eligible`. The guided test composition provisions an
 * allowed+satisfied principal, but its test bearer has no verified email, so a
 * real sync would replace that decision with `consent_required`. These specs
 * answer the sync locally with the shared 004 contract fixture. All other
 * requests still reach guided_server.
 */
import { readFileSync } from "node:fs";
import { join } from "node:path";
import type { Page } from "@playwright/test";

const ACCOUNT_POLICY_SYNC_PATH = "/api/v1/account-policy/sync";
const ELIGIBLE_POLICY = readFileSync(
  join(
    import.meta.dirname,
    "../../../specs/004-registration-account-policy/contracts/fixtures/v1/states/eligible.json",
  ),
  "utf8",
);

export async function installEligibleAccountPolicy(page: Page): Promise<void> {
  await page.route(`**${ACCOUNT_POLICY_SYNC_PATH}`, async (route) => {
    await route.fulfill({
      status: 200,
      contentType: "application/json",
      body: ELIGIBLE_POLICY,
    });
  });
}
