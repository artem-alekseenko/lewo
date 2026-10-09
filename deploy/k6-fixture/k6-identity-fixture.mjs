#!/usr/bin/env node
/**
 * Creates isolated Firebase Auth identities for the non-production k6 run.
 *
 * It deliberately does not know how policy principals are persisted. The
 * separately-owned provisioning boundary is invoked through an executable hook
 * and receives the exact issuer/subject pairs only. This keeps this fixture
 * outside the identity_access database boundary.
 */
import { chmod, readFile, unlink, writeFile } from "node:fs/promises";
import { isAbsolute } from "node:path";
import { spawn } from "node:child_process";
import { fileURLToPath } from "node:url";
import { cert, getApps, initializeApp } from "firebase-admin/app";
import { getAuth } from "firebase-admin/auth";

export const DEFAULT_COUNT = 25;
export const MAX_COUNT = 100;
export const POLICY_FIXTURE_UID = 65532;
const FIXTURE_PREFIX = "lewo-k6-";
const GOOGLE_TOKEN_ENDPOINT = "https://identitytoolkit.googleapis.com/v1/accounts:signInWithCustomToken";
const PROVISIONING_HOOK_ENVIRONMENT = [
  "LEWO_ACCOUNT_POLICY_ADMIN_PASSWORD",
  "LEWO_ACCOUNT_POLICY_PASSWORD",
  "LEWO_CATALOGUE_PUBLISH_PASSWORD",
  "LEWO_FIREBASE_PROJECT_ID",
  "LEWO_IDENTITY_ACCESS_PASSWORD",
  "LEWO_KEY_MATERIAL_DIR",
  "LEWO_LANGUAGE_PROFILE_PASSWORD",
  "LEWO_ONBOARDING_PASSWORD",
  "LEWO_POSTGRES_PASSWORD",
  "LEWO_TRUSTED_PROXY_PEER",
  "VITE_FIREBASE_API_KEY",
  "VITE_FIREBASE_APP_ID",
  "VITE_FIREBASE_AUTH_DOMAIN",
  "VITE_FIREBASE_PROJECT_ID",
];

function fail(message) {
  throw new Error(`k6-identity-fixture: ${message}`);
}

export function parseArgs(argv) {
  const values = { command: "prepare", count: DEFAULT_COUNT, keepUsers: false, tokenReaderUid: 12345 };
  const args = [...argv];
  if (args[0] && !args[0].startsWith("-")) values.command = args.shift();
  for (let index = 0; index < args.length; index += 1) {
    const argument = args[index];
    if (argument === "--keep-users") {
      values.keepUsers = true;
      continue;
    }
    if (argument === "--count" || argument === "--token-file" || argument === "--manifest-file" || argument === "--token-reader-uid") {
      const value = args[++index];
      if (!value) fail(`${argument} requires a value`);
      values[argument.slice(2).replace(/-([a-z])/g, (_, letter) => letter.toUpperCase())] = value;
      continue;
    }
    if (argument === "--help" || argument === "-h") {
      values.command = "help";
      continue;
    }
    fail(`unknown argument ${argument}`);
  }
  if (!new Set(["prepare", "cleanup", "help"]).has(values.command)) {
    fail("command must be prepare or cleanup");
  }
  if (values.command === "prepare") {
    values.count = Number(values.count);
    if (!Number.isSafeInteger(values.count) || values.count < 1 || values.count > MAX_COUNT) {
      fail(`--count must be an integer from 1 to ${MAX_COUNT}`);
    }
    if (!values.tokenFile || !isAbsolute(values.tokenFile)) fail("--token-file must be an absolute path");
    if (values.manifestFile && !isAbsolute(values.manifestFile)) fail("--manifest-file must be an absolute path");
    values.tokenReaderUid = Number(values.tokenReaderUid);
    if (!Number.isSafeInteger(values.tokenReaderUid) || values.tokenReaderUid < 1 || values.tokenReaderUid > 4_294_967_295) {
      fail("--token-reader-uid must be a positive Linux UID");
    }
  }
  if (values.command === "cleanup" && (!values.manifestFile || !isAbsolute(values.manifestFile))) {
    fail("cleanup requires --manifest-file with an absolute path");
  }
  return values;
}

export function usage() {
  return `Usage:\n  node deploy/k6-fixture/k6-identity-fixture.mjs prepare --token-file ABSOLUTE_PATH [--manifest-file ABSOLUTE_PATH] [--count 25] [--token-reader-uid 12345] [--keep-users]\n  node deploy/k6-fixture/k6-identity-fixture.mjs cleanup --manifest-file ABSOLUTE_PATH\n\nRequired environment for prepare:\n  GOOGLE_APPLICATION_CREDENTIALS          service-account JSON for an isolated Firebase project\n  LEWO_FIREBASE_PROJECT_ID                same Firebase project ID used by the application\n  LEWO_K6_FIREBASE_WEB_API_KEY            Web API key used only to exchange custom tokens\n  LEWO_K6_POLICY_PROVISION_COMMAND        absolute executable trusted provisioning hook\n\nThe fixture grants only --token-reader-uid read access through a POSIX ACL (default: Compose k6 UID 12345).\nThe hook is called as: <hook> provision|cleanup --input <manifest>. It receives no bearer tokens.\n`;
}

function fixtureRunId() {
  return `${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 10)}`;
}

async function readServiceAccount(projectId) {
  const path = process.env.GOOGLE_APPLICATION_CREDENTIALS;
  if (!path || !isAbsolute(path)) fail("GOOGLE_APPLICATION_CREDENTIALS must be an absolute path");
  let parsed;
  try {
    parsed = JSON.parse(await readFile(path, "utf8"));
  } catch {
    fail("service-account JSON is unreadable or invalid");
  }
  if (parsed.project_id !== projectId || typeof parsed.client_email !== "string" || typeof parsed.private_key !== "string") {
    fail("service account must belong to LEWO_FIREBASE_PROJECT_ID and contain signing credentials");
  }
  return parsed;
}

function initializeFirebase(serviceAccount, projectId) {
  if (getApps().length === 0) initializeApp({ credential: cert(serviceAccount), projectId });
  return getAuth();
}

function requireEnvironment({ needsApiKey = true } = {}) {
  const projectId = process.env.LEWO_FIREBASE_PROJECT_ID;
  const apiKey = process.env.LEWO_K6_FIREBASE_WEB_API_KEY;
  const hook = process.env.LEWO_K6_POLICY_PROVISION_COMMAND;
  if (!projectId || /\s/.test(projectId)) fail("LEWO_FIREBASE_PROJECT_ID is required");
  if (needsApiKey && (!apiKey || /\s/.test(apiKey))) fail("LEWO_K6_FIREBASE_WEB_API_KEY is required");
  if (!hook || !isAbsolute(hook)) fail("LEWO_K6_POLICY_PROVISION_COMMAND must be an absolute executable path");
  return { projectId, apiKey, hook };
}

export function provisioningHookEnvironment(source, manifestFile) {
  const environment = {
    PATH: source.PATH ?? "",
    LEWO_K6_PROVISION_INPUT: manifestFile,
  };
  for (const name of PROVISIONING_HOOK_ENVIRONMENT) {
    if (source[name] !== undefined) environment[name] = source[name];
  }
  return environment;
}

async function runHook(hook, action, manifestFile) {
  await new Promise((resolvePromise, reject) => {
    const child = spawn(hook, [action, "--input", manifestFile], {
      stdio: ["ignore", "inherit", "inherit"],
      env: provisioningHookEnvironment(process.env, manifestFile),
    });
    child.once("error", () => reject(new Error("trusted provisioning hook could not start")));
    child.once("exit", (code, signal) => {
      if (code === 0) resolvePromise();
      else reject(new Error(`trusted provisioning hook failed (${signal ?? `exit ${code}`})`));
    });
  });
}

async function exchangeCustomToken(customToken, apiKey) {
  let response;
  try {
    response = await fetch(`${GOOGLE_TOKEN_ENDPOINT}?key=${encodeURIComponent(apiKey)}`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ token: customToken, returnSecureToken: true }),
      signal: AbortSignal.timeout(20_000),
    });
  } catch {
    fail("Firebase custom-token exchange is unavailable");
  }
  if (!response.ok) fail("Firebase custom-token exchange was rejected");
  const payload = await response.json();
  if (!payload || typeof payload.idToken !== "string" || payload.idToken.length === 0) {
    fail("Firebase custom-token exchange returned no ID token");
  }
  return payload.idToken;
}

async function writePrivate(path, contents) {
  await writeFile(path, contents, { mode: 0o600, flag: "wx" });
  await chmod(path, 0o600);
}

async function grantTokenReader(path, uid) {
  await new Promise((resolvePromise, reject) => {
    const child = spawn("setfacl", ["-m", `u:${uid}:r`, path], { stdio: "ignore" });
    child.once("error", () => reject(new Error("setfacl is required to grant the k6 container read-only token access")));
    child.once("exit", (code) => {
      if (code === 0) resolvePromise();
      else reject(new Error("could not grant the k6 container read-only token access"));
    });
  });
}

function publicManifest({ runId, projectId, createdAt, users, tokenFile }) {
  return {
    schemaVersion: "lewo-k6-identities/1",
    runId,
    projectId,
    createdAt,
    tokenFile,
    users: users.map(({ uid }) => ({
      issuer: `https://securetoken.google.com/${projectId}`,
      subject: uid,
    })),
  };
}

export async function prepare(options, dependencies = {}) {
  const env = dependencies.environment ?? requireEnvironment();
  const serviceAccount = dependencies.serviceAccount ?? await readServiceAccount(env.projectId);
  const auth = dependencies.auth ?? initializeFirebase(serviceAccount, env.projectId);
  const exchange = dependencies.exchange ?? exchangeCustomToken;
  const hook = dependencies.hook ?? runHook;
  const grantReader = dependencies.grantReader ?? grantTokenReader;
  const runId = dependencies.runId ?? fixtureRunId();
  const manifestFile = options.manifestFile ?? `${options.tokenFile}.manifest.json`;
  const users = [];
  const createdUids = [];
  let provisionAttempted = false;
  try {
    for (let index = 1; index <= options.count; index += 1) {
      const uid = `${FIXTURE_PREFIX}${runId}-${String(index).padStart(2, "0")}`;
      await auth.createUser({ uid, disabled: false });
      createdUids.push(uid);
      users.push({ uid });
    }
    await writePrivate(manifestFile, `${JSON.stringify(publicManifest({ runId, projectId: env.projectId, createdAt: new Date().toISOString(), users, tokenFile: options.tokenFile }), null, 2)}\n`);
    await grantReader(manifestFile, POLICY_FIXTURE_UID);
    provisionAttempted = true;
    await hook(env.hook, "provision", manifestFile);
    const tokens = [];
    for (const user of users) {
      const customToken = await auth.createCustomToken(user.uid);
      tokens.push(await exchange(customToken, env.apiKey));
    }
    await writePrivate(options.tokenFile, `${tokens.join("\n")}\n`);
    await grantReader(options.tokenFile, options.tokenReaderUid);
    return { manifestFile, count: tokens.length, runId };
  } catch (error) {
    if (provisionAttempted) await Promise.allSettled([hook(env.hook, "cleanup", manifestFile)]);
    await Promise.allSettled([unlink(options.tokenFile), unlink(manifestFile)]);
    if (!options.keepUsers) await Promise.allSettled(createdUids.map((uid) => auth.deleteUser(uid)));
    throw error;
  }
}

export async function cleanup(options, dependencies = {}) {
  const manifest = JSON.parse(await readFile(options.manifestFile, "utf8"));
  if (manifest.schemaVersion !== "lewo-k6-identities/1" || !Array.isArray(manifest.users)) {
    fail("manifest is not a k6 identity fixture manifest");
  }
  const env = dependencies.environment ?? requireEnvironment({ needsApiKey: false });
  if (manifest.projectId !== env.projectId) fail("manifest project does not match LEWO_FIREBASE_PROJECT_ID");
  const serviceAccount = dependencies.serviceAccount ?? await readServiceAccount(env.projectId);
  const auth = dependencies.auth ?? initializeFirebase(serviceAccount, env.projectId);
  const hook = dependencies.hook ?? runHook;
  await hook(env.hook, "cleanup", options.manifestFile);
  const removals = await Promise.allSettled(manifest.users.map(({ subject }) => auth.deleteUser(subject)));
  if (removals.some((result) => result.status === "rejected")) {
    fail("one or more Firebase fixture users could not be deleted");
  }
  if (typeof manifest.tokenFile === "string" && isAbsolute(manifest.tokenFile)) {
    await unlink(manifest.tokenFile).catch((error) => {
      if (error?.code !== "ENOENT") throw error;
    });
  }
  await unlink(options.manifestFile);
}

async function main() {
  const options = parseArgs(process.argv.slice(2));
  if (options.command === "help") {
    process.stdout.write(usage());
    return;
  }
  if (options.command === "cleanup") {
    await cleanup(options);
    process.stdout.write(JSON.stringify({ status: "cleaned" }) + "\n");
    return;
  }
  const result = await prepare(options);
  process.stdout.write(JSON.stringify({ status: "prepared", ...result }) + "\n");
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  main().catch((error) => {
    process.stderr.write(`${error instanceof Error ? error.message : "k6 identity fixture failed"}\n`);
    process.exitCode = 1;
  });
}
