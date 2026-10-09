#!/usr/bin/env node
/** Recover local-only Compose settings from the stopped development containers.
 * Secret values are never printed and the existing PostgreSQL volume is untouched.
 */
import { execFile } from "node:child_process";
import { randomBytes } from "node:crypto";
import { constants } from "node:fs";
import { access, chmod, mkdir, writeFile } from "node:fs/promises";
import { homedir } from "node:os";
import { resolve } from "node:path";
import { promisify } from "node:util";

const execute = promisify(execFile);
const APP = "lewo-language-profile-onboarding-app-1";
const POSTGRES = "lewo-language-profile-onboarding-postgres-1";
const LOGIN_ROLES = "lewo-language-profile-onboarding-login-roles-1";
const OUTPUT_DIRECTORY = resolve(homedir(), ".config", "lewo-secrets");
const OUTPUT_FILE = resolve(OUTPUT_DIRECTORY, "lewo-k6-runtime.env");
const KEY_FILES = [
  "deleted-identity.hmac",
  "operation-digest.hmac",
  "event-digest.hmac",
  "timing-anchor.hmac",
];

function fail(message) {
  throw new Error(`recover-local-runtime-config: ${message}`);
}

async function inspect(name) {
  let stdout;
  try {
    ({ stdout } = await execute("docker", ["inspect", name], {
      maxBuffer: 2 * 1024 * 1024,
    }));
  } catch {
    fail("required stopped development containers are unavailable");
  }
  const payload = JSON.parse(stdout);
  if (!Array.isArray(payload) || payload.length !== 1) fail("unexpected Docker metadata");
  return payload[0];
}

function environment(container) {
  const result = new Map();
  for (const entry of container?.Config?.Env ?? []) {
    const separator = entry.indexOf("=");
    if (separator > 0) result.set(entry.slice(0, separator), entry.slice(separator + 1));
  }
  return result;
}

function requireValue(values, name) {
  const value = values.get(name);
  if (!value || /[\r\n]/.test(value)) fail("required local runtime setting is unavailable");
  return value;
}

function shellQuote(value) {
  return `'${value.replaceAll("'", `'"'"'`)}'`;
}

async function hasReadableKeyMaterial(directory) {
  try {
    await Promise.all(
      KEY_FILES.map((name) => access(resolve(directory, name), constants.R_OK)),
    );
    return true;
  } catch {
    return false;
  }
}

async function createKeyMaterial() {
  const directory = resolve(OUTPUT_DIRECTORY, "lewo-k6-keys");
  try {
    await mkdir(directory, { mode: 0o755 });
    await Promise.all(
      KEY_FILES.map((name) =>
        writeFile(resolve(directory, name), randomBytes(32), {
          flag: "wx",
          mode: 0o644,
        }),
      ),
    );
  } catch {
    fail("fresh local key-material directory could not be created safely");
  }
  return directory;
}

const [app, postgres, loginRoles] = await Promise.all([
  inspect(APP),
  inspect(POSTGRES),
  inspect(LOGIN_ROLES),
]);
const appEnvironment = environment(app);
const postgresEnvironment = environment(postgres);
const roleEnvironment = environment(loginRoles);
const keyMount = (app.Mounts ?? []).find((mount) => mount.Destination === "/run/lewo/keys");
if (keyMount?.Source && /[\r\n]/.test(keyMount.Source)) {
  fail("existing key-material mount is invalid");
}

await mkdir(OUTPUT_DIRECTORY, { recursive: true, mode: 0o700 });
const keyMaterialDirectory =
  keyMount?.Source && (await hasReadableKeyMaterial(keyMount.Source))
    ? keyMount.Source
    : await createKeyMaterial();

const settings = new Map([
  ["LEWO_POSTGRES_PASSWORD", requireValue(postgresEnvironment, "POSTGRES_PASSWORD")],
  ["LEWO_ACCOUNT_POLICY_ADMIN_PASSWORD", requireValue(roleEnvironment, "LEWO_ACCOUNT_POLICY_ADMIN_PASSWORD")],
  ["LEWO_ACCOUNT_POLICY_PASSWORD", requireValue(roleEnvironment, "LEWO_ACCOUNT_POLICY_PASSWORD")],
  ["LEWO_IDENTITY_ACCESS_PASSWORD", requireValue(roleEnvironment, "LEWO_IDENTITY_ACCESS_PASSWORD")],
  ["LEWO_LANGUAGE_PROFILE_PASSWORD", requireValue(roleEnvironment, "LEWO_LANGUAGE_PROFILE_PASSWORD")],
  ["LEWO_ONBOARDING_PASSWORD", requireValue(roleEnvironment, "LEWO_ONBOARDING_PASSWORD")],
  ["LEWO_CATALOGUE_PUBLISH_PASSWORD", requireValue(roleEnvironment, "LEWO_CATALOGUE_PUBLISH_PASSWORD")],
  ["LEWO_TRUSTED_PROXY_PEER", requireValue(appEnvironment, "LEWO_TRUSTED_PROXY_PEER")],
  ["LEWO_KEY_MATERIAL_DIR", keyMaterialDirectory],
]);

const contents = [
  "# Recovered local Compose configuration. Never commit or print this file.",
  ...[...settings].map(([name, value]) => `export ${name}=${shellQuote(value)}`),
  "",
].join("\n");
try {
  await writeFile(OUTPUT_FILE, contents, { mode: 0o600, flag: "wx" });
} catch (error) {
  if (error?.code !== "EEXIST") throw error;
  fail("output already exists; refusing to overwrite local secrets");
}
await chmod(OUTPUT_FILE, 0o600);
process.stdout.write(`Recovered local runtime configuration: ${OUTPUT_FILE}\n`);
