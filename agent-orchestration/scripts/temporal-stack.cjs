#!/usr/bin/env node
"use strict";

/**
 * Local Temporal Compose lifecycle for TA003.
 *
 * Commands: config | up | down | reset | status | verify
 */

const { spawnSync } = require("node:child_process");
const http = require("node:http");
const net = require("node:net");
const path = require("node:path");

const ROOT = path.resolve(__dirname, "..");
const COMPOSE_FILE = path.join(ROOT, "compose.yaml");
const PROJECT_NAME = "lewo-agent-orchestration";
const SERVICE = "temporal";

const IMAGE_PIN =
  "temporalio/temporal:1.10.1@sha256:b228dadf9cdb6c7c02a1394b89dd76f827aac9760e458fce42f0899a10141225";
const EXPECTED_IMAGE_TAG = "temporalio/temporal:1.10.1";
const EXPECTED_DIGEST =
  "sha256:b228dadf9cdb6c7c02a1394b89dd76f827aac9760e458fce42f0899a10141225";
const EXPECTED_SERVER_VERSION = "1.32.2";
const VOLUME_KEY = "temporal-persistence";
/** Project-owned Docker volume name; reset may delete only this volume. */
const EXPECTED_VOLUME_NAME = `${PROJECT_NAME}_${VOLUME_KEY}`;
const EXPECTED_VOLUME_DRIVER = "local";
const LABEL_COMPOSE_PROJECT = "com.docker.compose.project";
const LABEL_COMPOSE_VOLUME = "com.docker.compose.volume";
const VOLUME_TARGET = "/home/temporal";
const DB_FILENAME = `${VOLUME_TARGET}/temporal.db`;

const FRONTEND_HOST = "127.0.0.1";
const FRONTEND_PORT = 7233;
const UI_HOST = "127.0.0.1";
const UI_PORT = 8233;
const UI_URL = `http://${UI_HOST}:${UI_PORT}/`;

/** Bounded readiness wait for compose --wait (seconds). */
const WAIT_TIMEOUT_SEC = 120;

function fail(message) {
  console.error(`temporal-stack: ${message}`);
  process.exit(1);
}

function info(message) {
  console.log(`temporal-stack: ${message}`);
}

function runDocker(args, options = {}) {
  const result = spawnSync("docker", args, {
    cwd: ROOT,
    encoding: "utf8",
    stdio: options.stdio ?? ["ignore", "pipe", "pipe"],
    env: process.env,
  });
  return result;
}

function composeArgs(args) {
  return ["compose", "-f", COMPOSE_FILE, "-p", PROJECT_NAME, ...args];
}

function runCompose(args, options = {}) {
  return runDocker(composeArgs(args), options);
}

function requireOk(result, label) {
  if (result.error) {
    fail(`${label}: failed to spawn docker (${result.error.message})`);
  }
  if (result.status !== 0) {
    const stderr = (result.stderr || "").trim();
    const stdout = (result.stdout || "").trim();
    const detail = stderr || stdout || `exit ${result.status}`;
    fail(`${label}: ${detail}`);
  }
}

function parseJsonStdout(result, label) {
  requireOk(result, label);
  try {
    return JSON.parse(result.stdout);
  } catch (err) {
    fail(`${label}: invalid JSON (${err.message})`);
  }
}

function validateExactServiceMount(temporal) {
  const mounts = temporal.volumes || [];
  if (!Array.isArray(mounts) || mounts.length !== 1) {
    fail(
      `service "${SERVICE}" must have exactly one mount, got ${
        Array.isArray(mounts) ? mounts.length : typeof mounts
      }`,
    );
  }

  const mount = mounts[0];
  if (mount == null || typeof mount !== "object" || Array.isArray(mount)) {
    fail(
      `service mount must be a normalized named-volume object ` +
        `(type=volume, source=${VOLUME_KEY}, target=${VOLUME_TARGET}); got ${JSON.stringify(mount)}`,
    );
  }

  const type = mount.type || mount.Type || "";
  const source = mount.source || mount.Source || "";
  const target = mount.target || mount.Target || "";
  const bind = mount.bind || mount.Bind;
  const tmpfs = mount.tmpfs || mount.Tmpfs;
  const image = mount.image || mount.Image;

  if (type !== "volume") {
    fail(
      `service mount type must be "volume" (no bind/anonymous/tmpfs/socket mounts); got type=${JSON.stringify(type)}`,
    );
  }
  if (source !== VOLUME_KEY) {
    fail(`service mount source must be "${VOLUME_KEY}", got ${JSON.stringify(source)}`);
  }
  if (target !== VOLUME_TARGET) {
    fail(`service mount target must be "${VOLUME_TARGET}", got ${JSON.stringify(target)}`);
  }
  if (bind || tmpfs || image) {
    fail(`service mount must not declare bind/tmpfs/image fields: ${JSON.stringify(mount)}`);
  }
  // Reject short-form leftovers / host paths disguised as sources.
  if (source.includes("/") || source.includes("\\") || source.includes("docker.sock")) {
    fail(`service mount source looks like a path/socket, not a Compose volume key: ${source}`);
  }
}

function validateExactTopLevelVolumes(config) {
  const topVolumes = config.volumes || {};
  const topKeys = Object.keys(topVolumes);
  if (topKeys.length !== 1 || topKeys[0] !== VOLUME_KEY) {
    fail(
      `compose must declare exactly one top-level volume "${VOLUME_KEY}", got: ${
        topKeys.join(", ") || "(none)"
      }`,
    );
  }

  const vol = topVolumes[VOLUME_KEY];
  // Normalized Compose may emit null/{} for a plain named volume.
  if (vol != null && typeof vol !== "object") {
    fail(`volume "${VOLUME_KEY}" definition must be an object or null, got ${typeof vol}`);
  }
  const def = vol && typeof vol === "object" ? vol : {};

  if (def.external === true || (def.external && typeof def.external === "object")) {
    fail(
      `volume "${VOLUME_KEY}" must not be external (refusing alias to unrelated/product volumes)`,
    );
  }

  const resolvedName = def.name || def.Name;
  if (resolvedName !== undefined && resolvedName !== null && String(resolvedName) !== "") {
    if (String(resolvedName) !== EXPECTED_VOLUME_NAME) {
      fail(
        `volume "${VOLUME_KEY}" must resolve to project-owned ` +
          `"${EXPECTED_VOLUME_NAME}", got ${JSON.stringify(resolvedName)}`,
      );
    }
  } else {
    // If Compose omits the resolved name, still require project-owned naming via
    // compose project name + volume key (the only name reset will delete).
    info(
      `volume "${VOLUME_KEY}" has no explicit resolved name in config; ` +
        `reset targets only ${EXPECTED_VOLUME_NAME}`,
    );
  }
}

function validateConfigModel(config) {
  const services = config.services || {};
  const names = Object.keys(services);
  if (names.length !== 1 || names[0] !== SERVICE) {
    fail(`expected exactly one service "${SERVICE}", got: ${names.join(", ") || "(none)"}`);
  }

  const temporal = services[SERVICE];
  const image = temporal.image || "";
  if (image !== IMAGE_PIN) {
    fail(`image pin mismatch:\n  expected: ${IMAGE_PIN}\n  actual:   ${image}`);
  }
  if (!image.includes(EXPECTED_IMAGE_TAG) || !image.includes(EXPECTED_DIGEST)) {
    fail(`image must include exact tag and full digest: ${IMAGE_PIN}`);
  }
  if (image.includes(":latest") || /temporalio\/temporal@sha256:/.test(image) && !image.includes(":1.10.1@")) {
    fail(`refusing floating or digest-only image reference: ${image}`);
  }

  if (temporal.network_mode === "host" || temporal.networkMode === "host") {
    fail("host networking is forbidden");
  }
  if (temporal.container_name || temporal.containerName) {
    fail("container_name is forbidden; use Compose project isolation");
  }

  validateExactServiceMount(temporal);
  validateExactTopLevelVolumes(config);

  const command = temporal.command;
  const cmdParts = Array.isArray(command)
    ? command.map(String)
    : String(command || "").split(/\s+/).filter(Boolean);
  const cmdJoined = cmdParts.join(" ");
  if (!cmdParts.includes("start-dev")) {
    fail(`command must include start-dev, got: ${cmdJoined}`);
  }
  if (!cmdJoined.includes("--ip") || !cmdJoined.includes("0.0.0.0")) {
    fail(`command must bind --ip 0.0.0.0, got: ${cmdJoined}`);
  }
  if (!cmdJoined.includes("--db-filename") || !cmdJoined.includes(DB_FILENAME)) {
    fail(`command must use --db-filename ${DB_FILENAME}, got: ${cmdJoined}`);
  }
  if (cmdJoined.includes(":memory:") || /in-?memory/i.test(cmdJoined)) {
    fail("in-memory Temporal DB is forbidden");
  }

  const health = temporal.healthcheck || temporal.health_check;
  if (!health) {
    fail("healthcheck is required");
  }
  const test = health.test || health.Test || [];
  const testJoined = Array.isArray(test) ? test.join(" ") : String(test);
  if (!/operator\s+cluster\s+health/.test(testJoined)) {
    fail(`healthcheck must use temporal operator cluster health, got: ${testJoined}`);
  }

  const ports = temporal.ports || [];
  if (ports.length !== 2) {
    fail(`expected exactly two published ports, got ${ports.length}`);
  }

  const seenTargets = new Set();
  for (const p of ports) {
    // compose config --format json normalizes published ports to long form
    if (typeof p === "string") {
      if (!p.startsWith("127.0.0.1:")) {
        fail(`ports must be loopback-only, got: ${p}`);
      }
      const m = /^127\.0\.0\.1:(\d+):(\d+)/.exec(p);
      if (!m) {
        fail(`unexpected short port syntax: ${p}`);
      }
      seenTargets.add(Number(m[2]));
      continue;
    }
    const published = Array.isArray(p.published) ? p.published[0] : p.published;
    const target = Number(p.target);
    const hostIp = p.host_ip || p.hostIp || "";
    if (hostIp !== "127.0.0.1") {
      fail(`published ports must use host_ip 127.0.0.1, got ${JSON.stringify(hostIp)}`);
    }
    if (![FRONTEND_PORT, UI_PORT].includes(target)) {
      fail(`unexpected target port ${target}`);
    }
    if (published === undefined || Number(published) !== target) {
      fail(`host/container port mismatch for target ${target} (published=${published})`);
    }
    seenTargets.add(target);
  }
  if (!seenTargets.has(FRONTEND_PORT) || !seenTargets.has(UI_PORT)) {
    fail(`ports must publish both ${FRONTEND_PORT} and ${UI_PORT}; saw ${[...seenTargets].join(",")}`);
  }

  const rendered = runCompose(["config"], { stdio: ["ignore", "pipe", "pipe"] });
  requireOk(rendered, "compose config render");
  const yaml = rendered.stdout;
  if (!/host_ip:\s*127\.0\.0\.1/.test(yaml)) {
    fail("rendered compose config must set host_ip 127.0.0.1 on published ports");
  }
  if (!/target:\s*7233/.test(yaml) || !/target:\s*8233/.test(yaml)) {
    fail("rendered compose config must publish targets 7233 and 8233");
  }
  if (/host_ip:\s*0\.0\.0\.0/.test(yaml) || /["']0\.0\.0\.0:(7233|8233)/.test(yaml)) {
    fail("rendered compose config must not bind 0.0.0.0 for Temporal ports");
  }
  if (yaml.includes("/var/run/docker.sock") || yaml.includes("docker.sock")) {
    fail("Docker socket must not be mounted");
  }
}

function cmdConfig() {
  const quiet = runCompose(["config", "--quiet"]);
  requireOk(quiet, "compose config --quiet");

  const jsonResult = runCompose(["config", "--format", "json"]);
  const config = parseJsonStdout(jsonResult, "compose config --format json");
  validateConfigModel(config);

  const volumesList = runCompose(["config", "--volumes"]);
  requireOk(volumesList, "compose config --volumes");
  const volumeLines = (volumesList.stdout || "")
    .split("\n")
    .map((line) => line.trim())
    .filter(Boolean);
  if (volumeLines.length !== 1 || volumeLines[0] !== VOLUME_KEY) {
    fail(
      `compose config --volumes must list exactly "${VOLUME_KEY}", got: ${
        volumeLines.join(", ") || "(none)"
      }`,
    );
  }

  info("compose configuration OK");
  info(`image: ${IMAGE_PIN}`);
  info(`expected Temporal Server: ${EXPECTED_SERVER_VERSION}`);
  info(`persistence volume key: ${VOLUME_KEY}`);
  info(`persistence volume name: ${EXPECTED_VOLUME_NAME}`);
}

function isPortFree(host, port) {
  return new Promise((resolve) => {
    const socket = net.createServer();
    socket.unref();
    socket.once("error", () => resolve(false));
    socket.once("listening", () => {
      socket.close(() => resolve(true));
    });
    socket.listen(port, host);
  });
}

function serviceIsRunning() {
  const result = runCompose(["ps", "--status", "running", "--format", "json"]);
  if (result.status !== 0) {
    return false;
  }
  const text = (result.stdout || "").trim();
  if (!text) return false;
  // compose may emit NDJSON (one object per line) or a JSON array
  try {
    if (text.startsWith("[")) {
      const arr = JSON.parse(text);
      return Array.isArray(arr) && arr.some((row) => row.Service === SERVICE || row.Name?.includes(SERVICE));
    }
    const lines = text.split("\n").filter(Boolean);
    return lines.some((line) => {
      const row = JSON.parse(line);
      return row.Service === SERVICE || String(row.Name || "").includes(SERVICE);
    });
  } catch {
    return text.includes(SERVICE);
  }
}

async function assertPortsAvailableOrOurs() {
  if (serviceIsRunning()) {
    return;
  }
  for (const [host, port] of [
    [FRONTEND_HOST, FRONTEND_PORT],
    [UI_HOST, UI_PORT],
  ]) {
    // eslint-disable-next-line no-await-in-loop
    const free = await isPortFree(host, port);
    if (!free) {
      fail(
        `port ${host}:${port} is occupied by a non-Compose process; refusing to change canonical ports`,
      );
    }
  }
}

function cmdUp() {
  cmdConfig();
  // Fail closed on same-name foreign/unlabelled volumes before Compose can mount them.
  assertTemporalPersistenceVolumeOwnership({ required: false });
  return assertPortsAvailableOrOurs().then(() => {
    info(`starting Temporal (wait-timeout ${WAIT_TIMEOUT_SEC}s)`);
    const result = runCompose(
      ["up", "-d", "--wait", "--wait-timeout", String(WAIT_TIMEOUT_SEC)],
      { stdio: "inherit" },
    );
    if (result.error) {
      fail(`up: failed to spawn docker (${result.error.message})`);
    }
    if (result.status !== 0) {
      fail(`up: readiness not reached within ${WAIT_TIMEOUT_SEC}s (exit ${result.status})`);
    }
    assertTemporalPersistenceVolumeOwnership({ required: true });
    info("Temporal is up and healthy");
  });
}

function cmdDown() {
  // Preserve named volume / Temporal SQLite state (no -v).
  info("stopping Temporal containers (persistence preserved)");
  const result = runCompose(["down", "--remove-orphans"], { stdio: "inherit" });
  if (result.error) {
    fail(`down: failed to spawn docker (${result.error.message})`);
  }
  if (result.status !== 0) {
    fail(`down: exit ${result.status}`);
  }
  info("Temporal containers stopped; volume preserved");
}

function temporalPersistenceVolumeExists() {
  const result = runDocker(["volume", "inspect", EXPECTED_VOLUME_NAME], {
    stdio: ["ignore", "pipe", "pipe"],
  });
  return result.status === 0;
}

/**
 * Inspect the Temporal persistence volume, or return null if absent.
 * Does not create, mount, delete, or relabel anything.
 */
function inspectTemporalPersistenceVolume() {
  const result = runDocker(
    ["volume", "inspect", "--format", "{{json .}}", "--", EXPECTED_VOLUME_NAME],
    { stdio: ["ignore", "pipe", "pipe"] },
  );
  if (result.status !== 0) {
    return null;
  }
  try {
    const parsed = JSON.parse((result.stdout || "").trim());
    return Array.isArray(parsed) ? parsed[0] : parsed;
  } catch (err) {
    fail(
      `volume inspect for ${EXPECTED_VOLUME_NAME} returned invalid JSON (${err.message})`,
    );
  }
}

/**
 * Runtime ownership assertion for an existing Temporal persistence volume.
 *
 * When the volume is absent: OK unless required=true (first-run / post-delete).
 * When present: Name, Compose ownership labels, and local driver must match.
 * On mismatch: FAIL CLOSED — caller must not mount, delete, or relabel it.
 *
 * @param {{ required?: boolean }} [options]
 * @returns {object|null} inspected volume, or null when absent and allowed
 */
function assertTemporalPersistenceVolumeOwnership(options = {}) {
  const required = options.required === true;
  const vol = inspectTemporalPersistenceVolume();
  if (!vol) {
    if (required) {
      fail(
        `Temporal persistence volume ${EXPECTED_VOLUME_NAME} is required but absent`,
      );
    }
    info(
      `Temporal persistence volume absent (${EXPECTED_VOLUME_NAME}); ownership check skipped`,
    );
    return null;
  }

  const name = vol.Name || vol.name || "";
  if (name !== EXPECTED_VOLUME_NAME) {
    fail(
      `volume Name mismatch: expected ${EXPECTED_VOLUME_NAME}, got ${JSON.stringify(name)}`,
    );
  }

  const driver = vol.Driver || vol.driver || "";
  if (driver !== EXPECTED_VOLUME_DRIVER) {
    fail(
      `volume ${EXPECTED_VOLUME_NAME} driver must be "${EXPECTED_VOLUME_DRIVER}", got ${JSON.stringify(driver)}`,
    );
  }

  const labels = vol.Labels || vol.labels || null;
  if (!labels || typeof labels !== "object") {
    fail(
      `volume ${EXPECTED_VOLUME_NAME} lacks Docker Compose ownership labels ` +
        `(refusing foreign/unlabelled same-name volume; not mounting or deleting)`,
    );
  }

  const project = labels[LABEL_COMPOSE_PROJECT];
  const volumeKey = labels[LABEL_COMPOSE_VOLUME];
  if (project !== PROJECT_NAME) {
    fail(
      `volume ${EXPECTED_VOLUME_NAME} ${LABEL_COMPOSE_PROJECT} must be ` +
        `"${PROJECT_NAME}", got ${JSON.stringify(project)} ` +
        `(refusing foreign/unlabelled same-name volume; not mounting or deleting)`,
    );
  }
  if (volumeKey !== VOLUME_KEY) {
    fail(
      `volume ${EXPECTED_VOLUME_NAME} ${LABEL_COMPOSE_VOLUME} must be ` +
        `"${VOLUME_KEY}", got ${JSON.stringify(volumeKey)} ` +
        `(refusing foreign/unlabelled same-name volume; not mounting or deleting)`,
    );
  }

  info(
    `volume ownership OK: ${EXPECTED_VOLUME_NAME} ` +
      `(${LABEL_COMPOSE_PROJECT}=${project}, ${LABEL_COMPOSE_VOLUME}=${volumeKey}, driver=${driver})`,
  );
  return vol;
}

/**
 * Delete ONLY the ownership-verified Temporal persistence volume.
 * Never uses `docker compose down -v` (project-wide volume deletion).
 * Absent volume (first run / already reset) is a successful no-op.
 * Foreign/unlabelled same-name volumes FAIL CLOSED and are not deleted.
 */
function deleteTemporalPersistenceVolumeOnly() {
  if (!temporalPersistenceVolumeExists()) {
    info(
      `Temporal persistence volume absent (${EXPECTED_VOLUME_NAME}); nothing to delete`,
    );
    return;
  }
  // Ownership must already have been proven; re-check immediately before rm.
  assertTemporalPersistenceVolumeOwnership({ required: true });
  info(`deleting ONLY owned Temporal persistence volume: ${EXPECTED_VOLUME_NAME}`);
  const rm = runDocker(["volume", "rm", "--", EXPECTED_VOLUME_NAME], {
    stdio: ["ignore", "pipe", "pipe"],
  });
  if (rm.error) {
    fail(`volume rm: failed to spawn docker (${rm.error.message})`);
  }
  if (rm.status !== 0) {
    const detail = ((rm.stderr || rm.stdout || "")).trim() || `exit ${rm.status}`;
    fail(`failed to delete ${EXPECTED_VOLUME_NAME}: ${detail}`);
  }
  if (temporalPersistenceVolumeExists()) {
    fail(`volume ${EXPECTED_VOLUME_NAME} still exists after docker volume rm`);
  }
  info(`deleted ${EXPECTED_VOLUME_NAME}`);
}

function cmdReset() {
  // Fail closed on Compose topology AND runtime volume ownership before any
  // destructive action. Never restore `docker compose down -v`.
  cmdConfig();
  assertTemporalPersistenceVolumeOwnership({ required: false });

  info("reset: stopping containers (without compose -v)");
  const down = runCompose(["down", "--remove-orphans"], { stdio: "inherit" });
  if (down.error) {
    fail(`reset down: failed to spawn docker (${down.error.message})`);
  }
  if (down.status !== 0) {
    fail(`reset down: exit ${down.status}`);
  }

  deleteTemporalPersistenceVolumeOnly();

  return assertPortsAvailableOrOurs().then(() => {
    info(`reset: starting fresh Temporal (wait-timeout ${WAIT_TIMEOUT_SEC}s)`);
    const up = runCompose(
      ["up", "-d", "--wait", "--wait-timeout", String(WAIT_TIMEOUT_SEC)],
      { stdio: "inherit" },
    );
    if (up.error) {
      fail(`reset up: failed to spawn docker (${up.error.message})`);
    }
    if (up.status !== 0) {
      fail(`reset up: readiness not reached within ${WAIT_TIMEOUT_SEC}s (exit ${up.status})`);
    }
    assertTemporalPersistenceVolumeOwnership({ required: true });
    info("reset complete; fresh Temporal instance is healthy");
  });
}

function cmdStatus() {
  const result = runCompose(["ps"], { stdio: "inherit" });
  if (result.error) {
    fail(`status: failed to spawn docker (${result.error.message})`);
  }
  if (result.status !== 0) {
    fail(`status: exit ${result.status}`);
  }
}

function httpGetStatus(url, timeoutMs = 5000) {
  return new Promise((resolve, reject) => {
    const req = http.get(url, { timeout: timeoutMs }, (res) => {
      res.resume();
      resolve(res.statusCode ?? 0);
    });
    req.on("error", reject);
    req.on("timeout", () => {
      req.destroy();
      reject(new Error(`timeout after ${timeoutMs}ms`));
    });
  });
}

function clusterHealth() {
  // docker exec does not use image ENTRYPOINT — invoke temporal explicitly.
  const result = runCompose(
    ["exec", "-T", SERVICE, "temporal", "operator", "cluster", "health"],
    { stdio: ["ignore", "pipe", "pipe"] },
  );
  requireOk(result, "operator cluster health");
  const out = `${result.stdout || ""}${result.stderr || ""}`.trim();
  if (!/SERVING/i.test(out) && out.length > 0 && !/healthy|ok/i.test(out)) {
    // CLI prints "SERVING" on success in current Temporal CLI; also accept empty+exit0.
    fail(`WorkflowService health unexpected output: ${out || "(empty)"}`);
  }
  return out || "SERVING";
}

function captureTemporalVersion() {
  const result = runCompose(["exec", "-T", SERVICE, "temporal", "--version"], {
    stdio: ["ignore", "pipe", "pipe"],
  });
  requireOk(result, "temporal --version");
  const out = (result.stdout || result.stderr || "").trim();
  if (!out.includes(`Server ${EXPECTED_SERVER_VERSION}`)) {
    fail(`expected Server ${EXPECTED_SERVER_VERSION} in version output, got: ${out}`);
  }
  return out;
}

function assertLoopbackBindings() {
  const result = runDocker(
    [
      "ps",
      "--filter",
      `label=com.docker.compose.project=${PROJECT_NAME}`,
      "--filter",
      `label=com.docker.compose.service=${SERVICE}`,
      "--format",
      "{{.Ports}}",
    ],
    { stdio: ["ignore", "pipe", "pipe"] },
  );
  requireOk(result, "docker ps ports");
  const ports = (result.stdout || "").trim();
  if (!ports) {
    fail("could not inspect published ports (is Temporal up?)");
  }
  // Accept 127.0.0.1:7233->7233/tcp and 127.0.0.1:8233->8233/tcp
  if (!/127\.0\.0\.1:7233->7233/.test(ports) || !/127\.0\.0\.1:8233->8233/.test(ports)) {
    fail(`expected loopback bindings for 7233 and 8233, got: ${ports}`);
  }
  if (/0\.0\.0\.0:(7233|8233)/.test(ports) || /\[::\]:(7233|8233)/.test(ports)) {
    fail(`Temporal ports must not bind 0.0.0.0 or [::], got: ${ports}`);
  }
  return ports;
}

async function cmdVerify() {
  cmdConfig();

  if (!serviceIsRunning()) {
    fail("Temporal service is not running; start with npm run temporal:up");
  }

  assertTemporalPersistenceVolumeOwnership({ required: true });

  const version = captureTemporalVersion();
  info(`version: ${version}`);

  const health = clusterHealth();
  info(`WorkflowService health: ${health}`);

  let statusCode;
  try {
    statusCode = await httpGetStatus(UI_URL);
  } catch (err) {
    fail(`Temporal UI check failed for ${UI_URL}: ${err.message}`);
  }
  if (statusCode < 200 || statusCode >= 400) {
    fail(`Temporal UI HTTP status ${statusCode} from ${UI_URL}`);
  }
  info(`UI HTTP ${statusCode} from ${UI_URL}`);

  const ports = assertLoopbackBindings();
  info(`published ports: ${ports}`);
  info("verify OK");
}

/**
 * Idempotent namespace ensure for local DevelopmentRun runtime.
 * Creates the namespace only when absent; never silently falls back to default.
 */
function cmdEnsureNamespace(argv) {
  let namespace = DEFAULT_TEMPORAL_NAMESPACE_ENSURE;
  let address = `${FRONTEND_HOST}:${FRONTEND_PORT}`;
  for (let i = 0; i < argv.length; i += 1) {
    const token = argv[i];
    if (token === "--namespace") {
      namespace = argv[i + 1];
      i += 1;
      continue;
    }
    if (token === "--address") {
      address = argv[i + 1];
      i += 1;
      continue;
    }
    fail(`ensure-namespace: unknown argument ${token}`);
  }
  if (!namespace || !address) {
    fail("ensure-namespace requires --namespace and --address");
  }
  if (namespace === "default") {
    fail(
      'ensure-namespace refuses namespace "default"; configure TEMPORAL_NAMESPACE explicitly',
    );
  }

  if (!serviceIsRunning()) {
    fail("Temporal service is not running; start with npm run temporal:up");
  }

  const describe = spawnSync(
    "temporal",
    [
      "operator",
      "namespace",
      "describe",
      "--namespace",
      namespace,
      "--address",
      address,
    ],
    { encoding: "utf8", stdio: ["ignore", "pipe", "pipe"], env: process.env },
  );
  if (describe.status === 0) {
    info(`namespace already exists: ${namespace}`);
    return;
  }

  info(`creating namespace ${namespace} at ${address}`);
  const create = spawnSync(
    "temporal",
    [
      "operator",
      "namespace",
      "create",
      "--namespace",
      namespace,
      "--retention",
      "72h",
      "--address",
      address,
    ],
    { encoding: "utf8", stdio: ["ignore", "pipe", "pipe"], env: process.env },
  );
  if (create.error) {
    fail(`namespace create failed to spawn temporal (${create.error.message})`);
  }
  if (create.status !== 0) {
    const detail =
      ((create.stderr || create.stdout || "")).trim() || `exit ${create.status}`;
    // Race: another process may have created it between describe and create.
    const describeAgain = spawnSync(
      "temporal",
      [
        "operator",
        "namespace",
        "describe",
        "--namespace",
        namespace,
        "--address",
        address,
      ],
      { encoding: "utf8", stdio: ["ignore", "pipe", "pipe"], env: process.env },
    );
    if (describeAgain.status === 0) {
      info(`namespace exists after create race: ${namespace}`);
      return;
    }
    fail(`namespace create failed: ${detail}`);
  }
  info(`namespace created: ${namespace}`);
}

const DEFAULT_TEMPORAL_NAMESPACE_ENSURE = "lewo-agent-dev";

async function main() {
  const command = process.argv[2];
  switch (command) {
    case "config":
      cmdConfig();
      break;
    case "up":
      await cmdUp();
      break;
    case "down":
      cmdDown();
      break;
    case "reset":
      await cmdReset();
      break;
    case "status":
      cmdStatus();
      break;
    case "verify":
      await cmdVerify();
      break;
    case "ensure-namespace":
      cmdEnsureNamespace(process.argv.slice(3));
      break;
    default:
      fail(
        "usage: node scripts/temporal-stack.cjs <config|up|down|reset|status|verify|ensure-namespace>",
      );
  }
}

main().catch((err) => {
  fail(err && err.stack ? err.stack : String(err));
});
