/**
 * Start the guided backend for T222 with the exact process command
 * `cargo run -p api_runtime --bin guided_server`.
 *
 * The binary loads process environment (HMAC material, schema-scoped pools,
 * trusted-proxy, Firebase project). This helper provisions a disposable
 * PostgreSQL 19.0 container and reviewed migrations so `/live` can answer.
 * It does not log connection secrets.
 */
import { spawn, type ChildProcess } from "node:child_process";
import { existsSync } from "node:fs";
import { mkdir, mkdtemp, writeFile } from "node:fs/promises";
import { createConnection } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { GUIDED_API_PROXY_TARGET } from "../../vite-playwright-origin";
import { FAKE_AUTH_TOKEN } from "../../src/app/auth/fake_auth_token_provider";

/** Exact argv required by T142/T222. Spawned from the Cargo workspace root. */
export const GUIDED_SERVER_COMMAND = [
  "cargo",
  "run",
  "-p",
  "api_runtime",
  "--bin",
  "guided_server",
] as const;

/** Same PostgreSQL 19.0 pin as `test_support::postgres::PG_IMAGE_TAG`. */
const PG_IMAGE =
  "postgres:19.0@sha256:f8f9045d6c44914ba11f543c384de341695e210d2af440c6b82a409de20a80c6";

const HMAC_BYTES = 32;
const LIVE_TIMEOUT_MS = 180_000;
const POSTGRES_READY_TIMEOUT_MS = 90_000;

const cargoWorkspace = resolveCargoWorkspace();

export type GuidedServerHandle = {
  readonly command: string;
  readonly liveUrl: string;
  readonly readyUrl: string;
  loadPersistedLanguageSetVersionOne(): Promise<PersistedLanguageSetVersionOne>;
  countPersistedLanguageSets(): Promise<number>;
  expireAuthorizedOperation(operationId: string): Promise<void>;
  stop(): Promise<void>;
};

export type PersistedLanguageSetVersionOne = {
  readonly version: number;
  readonly nativeOptionId: string;
  readonly learningOptionId: string;
  readonly targetOptionIds: readonly string[];
};

/** Explicit guided test-auth composition (not production Firebase). */
export const GUIDED_TEST_AUTH_COMPOSITION = "test";
export const GUIDED_TEST_ISSUER = "https://securetoken.google.com/demo-project";
export const GUIDED_TEST_SUBJECT = "e2e-onboarding-online";

function commandLine(): string {
  return GUIDED_SERVER_COMMAND.join(" ");
}

function liveUrl(): string {
  return `${GUIDED_API_PROXY_TARGET}/live`;
}

function readyUrl(): string {
  return `${GUIDED_API_PROXY_TARGET}/ready`;
}

async function isHostPortOpen(port: number): Promise<boolean> {
  return new Promise((resolve) => {
    const socket = createConnection({ host: "127.0.0.1", port });
    socket.once("connect", () => {
      socket.end();
      resolve(true);
    });
    socket.once("error", () => {
      socket.destroy();
      resolve(false);
    });
  });
}

function resolveCargoWorkspace(): string {
  const candidates = [
    join(process.cwd(), "backend"),
    join(process.cwd(), "../backend"),
  ];
  for (const candidate of candidates) {
    if (existsSync(join(candidate, "Cargo.toml"))) {
      return candidate;
    }
  }
  throw new Error("Cargo workspace was not found from the Playwright working directory");
}

async function waitForHostPort(port: number): Promise<void> {
  const deadline = Date.now() + POSTGRES_READY_TIMEOUT_MS;
  let lastError = "not attempted";
  while (Date.now() < deadline) {
    const reachable = await new Promise<boolean>((resolve) => {
      const socket = createConnection({ host: "127.0.0.1", port });
      socket.once("connect", () => {
        socket.end();
        resolve(true);
      });
      socket.once("error", (error) => {
        lastError = error.message;
        socket.destroy();
        resolve(false);
      });
    });
    if (reachable) {
      return;
    }
    await new Promise((resolve) => setTimeout(resolve, 250));
  }
  throw new Error(`host PostgreSQL port was not reachable: ${lastError}`);
}

function databaseUrl(role: string, port: number): string {
  return `postgres://${role}:lewo_e2e@127.0.0.1:${port}/lewo`;
}

function redactSecrets(text: string): string {
  return text.replace(/postgres(?:ql)?:\/\/[^\s]+/gi, "postgres://REDACTED");
}

async function runCaptured(
  command: string,
  args: readonly string[],
  options: {
    readonly cwd?: string;
    readonly env?: NodeJS.ProcessEnv;
    readonly timeoutMs: number;
  },
): Promise<{ readonly stdout: string; readonly stderr: string }> {
  return new Promise((resolve, reject) => {
    const child = spawn(command, [...args], {
      cwd: options.cwd,
      env: options.env,
      stdio: ["ignore", "pipe", "pipe"],
    });
    const stdout: Buffer[] = [];
    const stderr: Buffer[] = [];
    child.stdout.on("data", (chunk: Buffer) => {
      stdout.push(chunk);
    });
    child.stderr.on("data", (chunk: Buffer) => {
      stderr.push(chunk);
    });
    const timer = setTimeout(() => {
      child.kill("SIGTERM");
      reject(new Error(`${command} timed out`));
    }, options.timeoutMs);
    child.on("error", (error) => {
      clearTimeout(timer);
      reject(error);
    });
    child.on("close", (code) => {
      clearTimeout(timer);
      if (code === 0) {
        resolve({
          stdout: Buffer.concat(stdout).toString("utf8"),
          stderr: Buffer.concat(stderr).toString("utf8"),
        });
        return;
      }
      reject(
        new Error(
          `${command} exited ${code}: ${redactSecrets(
            `${Buffer.concat(stdout).toString("utf8")}\n${Buffer.concat(stderr).toString("utf8")}`
              .trim()
              .slice(-800),
          )}`,
        ),
      );
    });
  });
}

async function waitForHttpOk(url: string, timeoutMs: number): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  let lastError = "not attempted";
  while (Date.now() < deadline) {
    try {
      const response = await fetch(url);
      if (response.ok) {
        return;
      }
      lastError = `HTTP ${response.status}`;
    } catch (error) {
      lastError = error instanceof Error ? error.message : "fetch failed";
    }
    await new Promise((resolve) => setTimeout(resolve, 500));
  }
  throw new Error(`timed out waiting for ${url}: ${lastError}`);
}

async function dockerPort(containerId: string): Promise<number> {
  const { stdout } = await runCaptured(
    "docker",
    ["port", containerId, "5432/tcp"],
    { timeoutMs: 10_000 },
  );
  const match = stdout.match(/:(\d+)\s*$/m);
  if (match === null || match[1] === undefined) {
    throw new Error("docker port mapping for PostgreSQL was unavailable");
  }
  return Number.parseInt(match[1], 10);
}

async function waitForPostgres(containerId: string): Promise<void> {
  const deadline = Date.now() + POSTGRES_READY_TIMEOUT_MS;
  let lastError = "not attempted";
  while (Date.now() < deadline) {
    try {
      await runCaptured(
        "docker",
        ["exec", containerId, "pg_isready", "-U", "lewo_e2e", "-d", "lewo"],
        { timeoutMs: 10_000 },
      );
      return;
    } catch (error) {
      lastError = error instanceof Error ? error.message : "pg_isready failed";
    }
    await new Promise((resolve) => setTimeout(resolve, 500));
  }
  throw new Error(`PostgreSQL was not ready: ${lastError}`);
}

function writeHmac(directory: string, name: string, fill: number): Promise<string> {
  const path = join(directory, name);
  return writeFile(path, Buffer.alloc(HMAC_BYTES, fill)).then(() => path);
}

async function stopProcess(child: ChildProcess): Promise<void> {
  if (child.exitCode !== null || child.killed) {
    return;
  }
  child.kill("SIGTERM");
  await Promise.race([
    new Promise<void>((resolve) => {
      child.once("close", () => {
        resolve();
      });
    }),
    new Promise<void>((resolve) => {
      setTimeout(() => {
        child.kill("SIGKILL");
        resolve();
      }, 5_000);
    }),
  ]);
}

async function dockerPsql(containerId: string, sql: string): Promise<string> {
  const { stdout } = await runCaptured(
    "docker",
    [
      "exec",
      containerId,
      "psql",
      "-U",
      "lewo_e2e",
      "-d",
      "lewo",
      "-v",
      "ON_ERROR_STOP=1",
      "-t",
      "-A",
      "-c",
      sql,
    ],
    { timeoutMs: 15_000 },
  );
  // psql -t still emits command-tag footers such as "UPDATE 1" for DML.
  return stdout
    .split("\n")
    .map((line) => line.trim())
    .filter(
      (line) => line.length > 0 && !/^(UPDATE|INSERT|DELETE|SELECT)\s+\d+$/i.test(line),
    )
    .join("\n");
}

const OPERATION_ID_TEXT =
  /^[0-9a-f]{8}-[0-9a-f]{4}-[1-8][0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/i;

function requireOperationIdText(operationId: string): string {
  if (!OPERATION_ID_TEXT.test(operationId)) {
    throw new Error("operation id was not a UUID");
  }
  return operationId;
}

async function countPersistedLanguageSetsFromContainer(
  containerId: string,
): Promise<number> {
  const row = await dockerPsql(
    containerId,
    "SELECT count(*)::text FROM language_profile.language_sets",
  );
  const count = Number.parseInt(row, 10);
  if (!Number.isInteger(count) || count < 0) {
    throw new Error("language_sets count was unavailable");
  }
  return count;
}

async function expireAuthorizedOperationInContainer(
  containerId: string,
  operationId: string,
): Promise<void> {
  const id = requireOperationIdText(operationId);
  const existing = await dockerPsql(
    containerId,
    `SELECT operation_id::text
       FROM language_profile.profile_operations
      WHERE operation_id = '${id}'::uuid`,
  );
  if (existing.toLowerCase() !== id.toLowerCase()) {
    const storedCount = await dockerPsql(
      containerId,
      "SELECT count(*)::text FROM language_profile.profile_operations",
    );
    throw new Error(
      `authorized operation was not stored for expiry (operations=${storedCount})`,
    );
  }
  // Move the stored server-issued expires_at behind wall-clock now. classify_submission
  // reads PostgreSQL clock_timestamp() from already-prepared statements, so replacing
  // language_profile.clock_timestamp() is not sufficient by itself.
  const updated = await dockerPsql(
    containerId,
    `UPDATE language_profile.profile_operations
        SET expires_at = authorized_at + INTERVAL '1 microsecond'
      WHERE operation_id = '${id}'::uuid
      RETURNING operation_id::text`,
  );
  if (updated.toLowerCase() !== id.toLowerCase()) {
    throw new Error(`expiry update stdout=${JSON.stringify(updated)}`);
  }
}

async function loadPersistedLanguageSetVersionOneFromContainer(
  containerId: string,
): Promise<PersistedLanguageSetVersionOne> {
  const row = await dockerPsql(
    containerId,
    `SELECT ls.version::text || E'\\t' || ls.native_option_id::text || E'\\t' ||
            ls.learning_option_id::text || E'\\t' ||
            COALESCE(
              (SELECT string_agg(lst.target_option_id::text, ',' ORDER BY lst.target_option_id::text)
                 FROM language_profile.language_set_targets lst
                WHERE lst.language_set_id = ls.language_set_id),
              '')
       FROM language_profile.language_sets ls
      WHERE ls.version = 1`,
  );
  const lines = row.split("\n").filter((line) => line.length > 0);
  if (lines.length !== 1) {
    throw new Error(`expected one LanguageSet version 1 row, got ${String(lines.length)}`);
  }
  const fields = lines[0]?.split("\t");
  if (fields === undefined || fields.length !== 4) {
    throw new Error("LanguageSet version 1 row was malformed");
  }
  const version = Number.parseInt(fields[0] ?? "", 10);
  const nativeOptionId = fields[1];
  const learningOptionId = fields[2];
  const targetField = fields[3];
  if (
    version !== 1 ||
    nativeOptionId === undefined ||
    learningOptionId === undefined ||
    targetField === undefined
  ) {
    throw new Error("LanguageSet version 1 columns were unavailable");
  }
  return {
    version,
    nativeOptionId,
    learningOptionId,
    targetOptionIds: targetField.length === 0 ? [] : targetField.split(","),
  };
}

/**
 * Start PostgreSQL, apply reviewed migrations, then run guided_server.
 * Synthetic allowed+satisfied policy input is provisioned by the guided test
 * composition through the identity_access ProvisionPolicyPrincipal port during
 * server prepare — this helper does not write private identity_access tables.
 * Callers must invoke {@link GuidedServerHandle.stop}.
 */
export async function startGuidedServer(): Promise<GuidedServerHandle> {
  const work = await mkdtemp(join(tmpdir(), "lewo-t222-"));
  const assets = join(work, "dist");
  await mkdir(assets);
  const deleted = await writeHmac(work, "deleted-identity.hmac", 0x5a);
  const operation = await writeHmac(work, "operation-digest.hmac", 0x5b);
  const event = await writeHmac(work, "event-digest.hmac", 0x5c);
  const timing = await writeHmac(work, "timing-anchor.hmac", 0x5d);

  const { stdout: containerOut } = await runCaptured(
    "docker",
    [
      "run",
      "-d",
      "--rm",
      "-e",
      "POSTGRES_USER=lewo_e2e",
      "-e",
      "POSTGRES_PASSWORD=lewo_e2e",
      "-e",
      "POSTGRES_DB=lewo",
      "-p",
      "127.0.0.1::5432",
      PG_IMAGE,
    ],
    { timeoutMs: 120_000 },
  );
  const containerId = containerOut.trim();
  if (containerId.length === 0) {
    throw new Error("docker run did not return a container id");
  }

  const stopContainer = async (): Promise<void> => {
    try {
      await runCaptured("docker", ["stop", containerId], { timeoutMs: 30_000 });
    } catch {
      /* container may already have exited */
    }
  };

  let server: ChildProcess | undefined;
  try {
    await waitForPostgres(containerId);
    const port = await dockerPort(containerId);
    await waitForHostPort(port);
    const adminUrl = databaseUrl("lewo_e2e", port);
    let migrated = false;
    let lastMigrateError = "not attempted";
    for (let attempt = 0; attempt < 5; attempt += 1) {
      try {
        await runCaptured("cargo", ["run", "-p", "api_runtime", "--bin", "migrate"], {
          cwd: cargoWorkspace,
          env: {
            ...process.env,
            LEWO_DATABASE_MIGRATION_URL: adminUrl,
          },
          timeoutMs: 180_000,
        });
        migrated = true;
        break;
      } catch (error) {
        lastMigrateError = error instanceof Error ? error.message : "migrate failed";
        await new Promise((resolve) => setTimeout(resolve, 1000));
      }
    }
    if (!migrated) {
      throw new Error(`reviewed migrations failed: ${lastMigrateError}`);
    }

    await runCaptured(
      "docker",
      [
        "exec",
        containerId,
        "psql",
        "-U",
        "lewo_e2e",
        "-d",
        "lewo",
        "-v",
        "ON_ERROR_STOP=1",
        "-c",
        `CREATE ROLE lewo_e2e_identity LOGIN PASSWORD 'lewo_e2e' IN ROLE lewo_identity_access;
         CREATE ROLE lewo_e2e_profile LOGIN PASSWORD 'lewo_e2e' IN ROLE lewo_language_profile;
         CREATE ROLE lewo_e2e_onboarding LOGIN PASSWORD 'lewo_e2e' IN ROLE lewo_onboarding;
         CREATE ROLE lewo_e2e_catalogue LOGIN PASSWORD 'lewo_e2e' IN ROLE lewo_catalogue_publisher;
         CREATE ROLE lewo_e2e_account_policy LOGIN PASSWORD 'lewo_e2e' IN ROLE lewo_account_policy_runtime;
         GRANT CONNECT ON DATABASE lewo TO lewo_e2e_identity, lewo_e2e_profile,
           lewo_e2e_onboarding, lewo_e2e_catalogue, lewo_e2e_account_policy;`,
      ],
      { timeoutMs: 15_000 },
    );

    const identityUrl = databaseUrl("lewo_e2e_identity", port);
    const profileUrl = databaseUrl("lewo_e2e_profile", port);
    const onboardingUrl = databaseUrl("lewo_e2e_onboarding", port);
    const catalogueUrl = databaseUrl("lewo_e2e_catalogue", port);

    await runCaptured("cargo", ["run", "-p", "api_runtime", "--bin", "import_catalogue"], {
      cwd: cargoWorkspace,
      env: {
        ...process.env,
        LEWO_DATABASE_CATALOGUE_PUBLISH_URL: catalogueUrl,
      },
      timeoutMs: 180_000,
    });

    if (await isHostPortOpen(8080)) {
      throw new Error("guided_server bind 127.0.0.1:8080 is already in use");
    }

    const env: NodeJS.ProcessEnv = {
      ...process.env,
      LEWO_FIREBASE_PROJECT_ID: "demo-project",
      LEWO_TRUSTED_PROXY_PEER: "127.0.0.1",
      LEWO_KEY_DELETED_IDENTITY_HMAC_PATH: deleted,
      LEWO_KEY_OPERATION_DIGEST_HMAC_PATH: operation,
      LEWO_KEY_EVENT_DIGEST_HMAC_PATH: event,
      LEWO_KEY_TIMING_ANCHOR_HMAC_PATH: timing,
      LEWO_DATABASE_IDENTITY_ACCESS_URL: identityUrl,
      LEWO_DATABASE_LANGUAGE_PROFILE_URL: profileUrl,
      LEWO_DATABASE_ONBOARDING_URL: onboardingUrl,
      LEWO_DATABASE_ACCOUNT_POLICY_URL: databaseUrl("lewo_e2e_account_policy", port),
      LEWO_STATIC_ASSETS_ROOT: assets,
      LEWO_HTTP_BIND_ADDR: "127.0.0.1:8080",
      LEWO_GUIDED_AUTH_COMPOSITION: GUIDED_TEST_AUTH_COMPOSITION,
      LEWO_GUIDED_TEST_BEARER: FAKE_AUTH_TOKEN,
      LEWO_GUIDED_TEST_ISSUER: GUIDED_TEST_ISSUER,
      LEWO_GUIDED_TEST_SUBJECT: GUIDED_TEST_SUBJECT,
    };

    server = spawn(GUIDED_SERVER_COMMAND[0], [...GUIDED_SERVER_COMMAND.slice(1)], {
      cwd: cargoWorkspace,
      env,
      stdio: ["ignore", "pipe", "pipe"],
    });
    const child = server;
    const serverLogs: Buffer[] = [];
    if (child.stderr === null || child.stdout === null) {
      throw new Error("guided_server stdio pipes were unavailable");
    }
    child.stderr.on("data", (chunk: Buffer) => {
      serverLogs.push(chunk);
    });
    child.stdout.on("data", (chunk: Buffer) => {
      serverLogs.push(chunk);
    });
    let listeningForStartup = true;
    const earlyExit = new Promise<never>((_, reject) => {
      child.once("close", (code) => {
        if (!listeningForStartup) {
          return;
        }
        const log = Buffer.concat(serverLogs).toString("utf8").trim();
        const hint = log.length === 0 ? "no process output" : log.slice(-500);
        reject(new Error(`guided_server exited ${code}: ${hint}`));
      });
    });
    await Promise.race([waitForHttpOk(liveUrl(), LIVE_TIMEOUT_MS), earlyExit]);
    if (child.exitCode !== null) {
      throw new Error(`guided_server exited ${String(child.exitCode)} before serving`);
    }
    await Promise.race([waitForHttpOk(readyUrl(), LIVE_TIMEOUT_MS), earlyExit]);
    listeningForStartup = false;
    if (child.exitCode !== null) {
      throw new Error(`guided_server exited ${String(child.exitCode)} after /ready`);
    }

    return {
      command: commandLine(),
      liveUrl: liveUrl(),
      readyUrl: readyUrl(),
      loadPersistedLanguageSetVersionOne() {
        return loadPersistedLanguageSetVersionOneFromContainer(containerId);
      },
      countPersistedLanguageSets() {
        return countPersistedLanguageSetsFromContainer(containerId);
      },
      expireAuthorizedOperation(operationId: string) {
        return expireAuthorizedOperationInContainer(containerId, operationId);
      },
      async stop() {
        await stopProcess(child);
        await stopContainer();
      },
    };
  } catch (error) {
    if (server !== undefined) {
      await stopProcess(server);
    }
    await stopContainer();
    throw error;
  }
}
