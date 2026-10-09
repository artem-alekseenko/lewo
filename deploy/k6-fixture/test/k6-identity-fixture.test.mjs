import assert from "node:assert/strict";
import test from "node:test";
import {
  cleanup,
  parseArgs,
  POLICY_FIXTURE_UID,
  prepare,
  provisioningHookEnvironment,
  usage,
} from "../k6-identity-fixture.mjs";
import { mkdtemp, readFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";

test("prepare defaults to exactly 25 identities", () => {
  const values = parseArgs(["prepare", "--token-file", "/tmp/k6-tokens"]);
  assert.equal(values.count, 25);
  assert.equal(values.tokenFile, "/tmp/k6-tokens");
});

test("fixture rejects relative secret paths and unsupported counts", () => {
  assert.throws(() => parseArgs(["prepare", "--token-file", "tokens"]), /absolute path/);
  assert.throws(() => parseArgs(["prepare", "--token-file", "/tmp/tokens", "--count", "101"]), /integer/);
});

test("cleanup requires a manifest", () => {
  assert.throws(() => parseArgs(["cleanup"]), /requires --manifest-file/);
});

test("usage documents the provision hook and never accepts a raw token", () => {
  assert.match(usage(), /LEWO_K6_POLICY_PROVISION_COMMAND/);
  assert.doesNotMatch(usage(), /LEWO_K6_BEARER_TOKENS/);
});

test("provisioning hook receives only its explicit Compose environment", () => {
  const environment = provisioningHookEnvironment({
    PATH: "/bin",
    LEWO_POSTGRES_PASSWORD: "database-secret",
    LEWO_ACCOUNT_POLICY_PASSWORD: "runtime-role-secret",
    LEWO_ACCOUNT_POLICY_ADMIN_PASSWORD: "admin-role-secret",
    LEWO_DATABASE_ACCOUNT_POLICY_ADMIN_URL: "postgres://admin-must-not-forward",
    LEWO_ACCOUNT_POLICY_OPERATOR_ID: "operator-must-not-forward",
    VITE_FIREBASE_API_KEY: "public-web-key",
    GOOGLE_APPLICATION_CREDENTIALS: "/private/service-account.json",
    LEWO_K6_FIREBASE_WEB_API_KEY: "firebase-exchange-key",
  }, "/tmp/manifest.json");
  assert.deepEqual(environment, {
    PATH: "/bin",
    LEWO_K6_PROVISION_INPUT: "/tmp/manifest.json",
    LEWO_ACCOUNT_POLICY_ADMIN_PASSWORD: "admin-role-secret",
    LEWO_ACCOUNT_POLICY_PASSWORD: "runtime-role-secret",
    LEWO_POSTGRES_PASSWORD: "database-secret",
    VITE_FIREBASE_API_KEY: "public-web-key",
  });
});

test("prepare provisions subjects before minting tokens and never stores tokens in manifest", async () => {
  const directory = await mkdtemp(join(tmpdir(), "lewo-k6-fixture-test-"));
  const tokenFile = join(directory, "tokens.txt");
  const manifestFile = join(directory, "manifest.json");
  const calls = [];
  const auth = {
    async createUser({ uid }) { calls.push(`create:${uid}`); },
    async createCustomToken(uid) { calls.push(`mint:${uid}`); return `custom-${uid}`; },
    async deleteUser(uid) { calls.push(`delete:${uid}`); },
  };
  const environment = { projectId: "lewo-nonprod", apiKey: "not-logged", hook: "/trusted/hook" };
  await prepare({ count: 2, tokenFile, manifestFile, keepUsers: false, tokenReaderUid: 12345 }, {
    environment,
    serviceAccount: {},
    auth,
    runId: "fixed",
    async exchange(customToken) { calls.push(`exchange:${customToken}`); return `id-${customToken}`; },
    async hook(_hook, action, input) { calls.push(`${action}:${input}`); },
    async grantReader(path, uid) { calls.push(`acl:${uid}:${path}`); },
  });
  const manifest = await readFile(manifestFile, "utf8");
  const tokens = await readFile(tokenFile, "utf8");
  assert.match(manifest, /lewo-k6-fixed-01/);
  assert.doesNotMatch(manifest, /id-custom/);
  assert.equal(tokens.split("\n").filter(Boolean).length, 2);
  assert.ok(calls.includes(`acl:${POLICY_FIXTURE_UID}:${manifestFile}`));
  assert.ok(calls.includes(`acl:12345:${tokenFile}`));
  assert.ok(calls.findIndex((item) => item === `acl:${POLICY_FIXTURE_UID}:${manifestFile}`) < calls.findIndex((item) => item.startsWith("provision:")));
  assert.ok(calls.findIndex((item) => item.startsWith("provision:")) < calls.findIndex((item) => item.startsWith("mint:")));
  await cleanup({ manifestFile }, { environment, serviceAccount: {}, auth, async hook(_hook, action) { calls.push(action); } });
  assert.ok(calls.includes("cleanup"));
});

test("prepare rolls back policy state when provisioning fails part-way", async () => {
  const directory = await mkdtemp(join(tmpdir(), "lewo-k6-fixture-rollback-test-"));
  const tokenFile = join(directory, "tokens.txt");
  const manifestFile = join(directory, "manifest.json");
  const actions = [];
  const deleted = [];
  const auth = {
    async createUser() {},
    async createCustomToken() { throw new Error("must not mint after failed policy provisioning"); },
    async deleteUser(uid) { deleted.push(uid); },
  };
  await assert.rejects(
    prepare({ count: 2, tokenFile, manifestFile, keepUsers: false, tokenReaderUid: 12345 }, {
      environment: { projectId: "lewo-nonprod", apiKey: "unused", hook: "/trusted/hook" },
      serviceAccount: {},
      auth,
      runId: "rollback",
      async hook(_hook, action) {
        actions.push(action);
        if (action === "provision") throw new Error("partial provisioning failure");
      },
      async grantReader() {},
    }),
    /partial provisioning failure/,
  );
  assert.deepEqual(actions, ["provision", "cleanup"]);
  assert.equal(deleted.length, 2);
});
