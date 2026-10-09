import { readFileSync } from "node:fs";
import { join } from "node:path";
import { ACCOUNT_POLICY_SYNC_PATH } from "@/features/account/policy_client";

const POLICY_FIXTURES_ROOT = join(
  import.meta.dirname,
  "../../../specs/004-registration-account-policy/contracts/fixtures/v1",
);

export function readPolicyFixture(relativePath: string): unknown {
  return JSON.parse(readFileSync(join(POLICY_FIXTURES_ROOT, relativePath), "utf8"));
}

export function eligiblePolicyState(): unknown {
  return readPolicyFixture("states/eligible.json");
}

export function requestPathname(
  input: RequestInfo | URL,
  base = "https://app.example.test",
): string {
  if (input instanceof URL) {
    return input.pathname;
  }
  if (typeof input === "string") {
    return new URL(input, base).pathname;
  }
  if (typeof Request !== "undefined" && input instanceof Request) {
    return new URL(input.url).pathname;
  }
  return "";
}

export function isAccountPolicySyncRequest(input: RequestInfo | URL): boolean {
  return requestPathname(input) === ACCOUNT_POLICY_SYNC_PATH;
}
