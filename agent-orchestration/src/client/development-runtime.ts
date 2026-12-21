/**
 * Local DevelopmentRun runtime process supervisor (TA020).
 *
 * One foreground command owns Temporal readiness, core Worker children,
 * prefixed logs, graceful shutdown, and fail-stop supervision.
 *
 * Process ownership fencing:
 *   - PID values in supervisor state are diagnostic only.
 *   - Ownership/signaling requires PID + Linux /proc starttime ticks.
 *   - Stale or PID-reused state never authorizes signals.
 *
 * Temporal ownership policy:
 *   - If this supervisor started Temporal from a stopped state, Ctrl+C leaves
 *     Temporal running by default (fast restart). Use development:runtime:down
 *     to stop Workers/runtime state AND Temporal.
 *   - If Temporal was already running before supervisor start, never stop it
 *     on Ctrl+C either (same default UX).
 *   - development:runtime:down stops owned Workers (when ownership state is
 *     valid/absent) and the repository Temporal stack (idempotent; does not
 *     delete persistence volume). Unreadable ownership state fails closed and
 *     does not signal processes, clear state, or stop Temporal.
 */

import { randomUUID } from "node:crypto";
import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { spawnSync } from "node:child_process";
import { loadCommitRuntimeConfig } from "../commit/config.js";
import { loadExecutorRuntimeConfig } from "../executor/config.js";
import { loadPublisherRuntimeConfig } from "../publication/config.js";
import { loadReportValidatorRuntimeConfig } from "../report-validator/config.js";
import { loadReviewerRuntimeConfig } from "../reviewer/config.js";
import { assertReviewerProviderCapabilities } from "../reviewer/provider-capability.js";
import { loadValidationRuntimeConfig } from "../validation/config.js";
import { loadWorkspaceRuntimeConfig } from "../workspace/config.js";
import { isOrchestrationBoundaryError } from "../storage/errors.js";
import {
  DEFAULT_TEMPORAL_ADDRESS,
  DEFAULT_TEMPORAL_NAMESPACE,
  loadTemporalConnectionConfig,
} from "../runtime/temporal-connection.js";
import { applyDevelopmentLocalDefaults } from "../runtime/development-local-defaults.js";
import {
  parseWorkerReadyLine,
  resolveDevelopmentRuntimeRoles,
  type DevelopmentRuntimeRoleDescriptor,
  type DevelopmentRuntimeRoleId,
} from "../runtime/development-runtime-roles.js";
import {
  computeDevelopmentRuntimeIdentity,
  isDevelopmentRuntimeIdentityDigest,
  LEWO_RUNTIME_IDENTITY_ENV,
  LEWO_RUNTIME_INSTANCE_ID_ENV,
  type DevelopmentRuntimeIdentityDigest,
} from "../runtime/development-runtime-identity.js";
import {
  loadRequiredModelRuntimeProfile,
} from "../runtime/model-runtime-profile.js";
import {
  resolveModelRuntimeAuthority,
} from "../runtime/model-runtime-authority.js";
import {
  createProcessIdentityFence,
  defaultProcessIdentityFence,
  isValidLocalProcessIdentity,
  type LocalProcessIdentity,
  type ProcessIdentityFence,
  type ProcessIdentityStatus,
} from "../runtime/local-process-identity.js";
import { loadRuntimeMode } from "../runtime/mode.js";

export const DEVELOPMENT_RUNTIME_STATE_DIR_NAME = "runtime";
export const DEVELOPMENT_RUNTIME_STATE_FILE = "supervisor.json";
/** TA026: adds live runtimeIdentity + repository/config bindings. */
export const DEVELOPMENT_RUNTIME_SUPERVISOR_SCHEMA =
  "development-runtime-supervisor/3" as const;

export const DEFAULT_WORKER_READY_TIMEOUT_MS = 120_000;
export const DEFAULT_GRACEFUL_SHUTDOWN_MS = 15_000;
/** Heartbeat freshness bound for status reporting only — not ownership. */
export const DEFAULT_HEARTBEAT_FRESH_MS = 30_000;

const TEMPORAL_UI_URL = "http://127.0.0.1:8233/";
const STATE_DIR_MODE = 0o700;
const STATE_FILE_MODE = 0o600;

export interface DevelopmentRuntimeChildState {
  readonly role: DevelopmentRuntimeRoleId;
  readonly identity: LocalProcessIdentity;
  readonly taskQueue: string;
  readonly ready: boolean;
}

export interface DevelopmentRuntimeSupervisorState {
  readonly schemaVersion: typeof DEVELOPMENT_RUNTIME_SUPERVISOR_SCHEMA;
  /** Correlation id for this supervisor start — not an ownership fence. */
  readonly runtimeInstanceId: string;
  /**
   * Deterministic control-plane implementation identity loaded by this live
   * runtime (TA026). Not a timestamp; not product HEAD.
   */
  readonly runtimeIdentity: DevelopmentRuntimeIdentityDigest;
  readonly repositoryKey: string;
  /** Canonical realpath of the configured repository root. */
  readonly repositoryRoot: string;
  readonly nodeVersion: string;
  readonly supervisor: LocalProcessIdentity;
  readonly startedAtUtc: string;
  readonly packageRoot: string;
  readonly withPublisher: boolean;
  readonly temporalWasRunningAtStart: boolean;
  readonly temporalStartedBySupervisor: boolean;
  readonly temporalAddress: string;
  readonly temporalNamespace: string;
  readonly temporalUiUrl: string;
  readonly children: readonly DevelopmentRuntimeChildState[];
  readonly ready: boolean;
  readonly heartbeatAtUtc: string;
}

export interface SpawnChildRequest {
  readonly role: DevelopmentRuntimeRoleId;
  readonly argv: readonly string[];
  readonly cwd: string;
  readonly env: NodeJS.ProcessEnv;
}

export interface SpawnedChild {
  readonly role: DevelopmentRuntimeRoleId;
  readonly pid: number;
  readonly stdout: NodeJS.ReadableStream;
  readonly stderr: NodeJS.ReadableStream;
  kill(signal?: NodeJS.Signals): boolean;
  readonly exitCode: number | null;
  readonly signalCode: NodeJS.Signals | null;
  on(
    event: "exit",
    listener: (code: number | null, signal: NodeJS.Signals | null) => void,
  ): void;
  off?(
    event: "exit",
    listener: (code: number | null, signal: NodeJS.Signals | null) => void,
  ): void;
}

export interface DevelopmentRuntimeDeps {
  readonly packageRoot: string;
  readonly now?: () => Date;
  readonly spawnChild?: (request: SpawnChildRequest) => SpawnedChild;
  readonly runNpmBuild?: (cwd: string, env: NodeJS.ProcessEnv) => void;
  readonly temporalUp?: () => void;
  readonly temporalVerify?: () => void;
  readonly temporalDown?: () => void;
  readonly temporalIsRunning?: () => boolean;
  readonly ensureNamespace?: (input: {
    address: string;
    namespace: string;
  }) => void;
  readonly writeState?: (state: DevelopmentRuntimeSupervisorState) => void;
  readonly clearState?: () => void;
  /** Prefer over ambiguous null; absent ≠ unreadable. */
  readonly readStateResult?: () => DevelopmentRuntimeStateReadResult;
  readonly log?: (line: string) => void;
  readonly setTerminalTitle?: (title: string) => void;
  readonly workerReadyTimeoutMs?: number;
  readonly gracefulShutdownMs?: number;
  readonly heartbeatFreshMs?: number;
  readonly installSignalHandlers?: boolean;
  readonly processIdentityFence?: ProcessIdentityFence;
  readonly createRuntimeInstanceId?: () => string;
  /** Override static config validation (unit tests). */
  readonly validateConfigs?: (
    env: NodeJS.ProcessEnv,
    withPublisher: boolean,
  ) => void;
  /** Override identity computation (unit tests with fake package roots). */
  readonly computeRuntimeIdentity?: typeof computeDevelopmentRuntimeIdentity;
  /** Override TA029 profile digest (unit tests). */
  readonly modelRuntimeProfileDigest?: string;
}

function readStatusModels(env: NodeJS.ProcessEnv): DevelopmentRuntimeStatusReport["models"] {
  const storageRoot = env.LEWO_STORAGE_ROOT;
  if (storageRoot === undefined || storageRoot.trim().length === 0) {
    return { executor: null, reviewer: null };
  }
  try {
    const loaded = loadRequiredModelRuntimeProfile(storageRoot);
    return {
      executor: {
        backend: loaded.profile.roles.executor.backend,
        model: loaded.profile.roles.executor.model,
        reasoningEffort: loaded.profile.roles.executor.reasoningEffort,
      },
      reviewer: {
        backend: loaded.profile.roles.reviewer.backend,
        model: loaded.profile.roles.reviewer.model,
        reasoningEffort: loaded.profile.roles.reviewer.reasoningEffort,
      },
    };
  } catch {
    return { executor: null, reviewer: null };
  }
}

function resolveIdentityProfileDigest(input: {
  readonly env: NodeJS.ProcessEnv;
  readonly storageRoot: string;
  readonly deps?: Partial<DevelopmentRuntimeDeps> | undefined;
}): string {
  if (input.deps?.modelRuntimeProfileDigest !== undefined) {
    return input.deps.modelRuntimeProfileDigest;
  }
  if (input.deps?.computeRuntimeIdentity !== undefined) {
    return `model-runtime-profile/1:sha256:${"0".repeat(64)}`;
  }
  return loadRequiredModelRuntimeProfile(input.storageRoot).digest;
}

function packageRootFromModule(): string {
  return path.resolve(__dirname, "../..");
}

/** Public package-root resolver for freshness proofs and tests. */
export function resolveDevelopmentRuntimePackageRoot(): string {
  return packageRootFromModule();
}

export function developmentRuntimeStateDir(
  storageRoot: string = applyDevelopmentLocalDefaults({}).LEWO_STORAGE_ROOT!,
): string {
  return path.join(storageRoot, DEVELOPMENT_RUNTIME_STATE_DIR_NAME);
}

export function developmentRuntimeStatePath(storageRoot?: string): string {
  return path.join(
    developmentRuntimeStateDir(storageRoot),
    DEVELOPMENT_RUNTIME_STATE_FILE,
  );
}

export type DevelopmentRuntimeStateUnreadableReason =
  | "invalid_json"
  | "unsupported_schema"
  | "invalid_shape"
  | "permission_denied"
  | "io_error";

export type DevelopmentRuntimeStateReadResult =
  | { readonly kind: "absent" }
  | {
      readonly kind: "valid";
      readonly state: DevelopmentRuntimeSupervisorState;
    }
  | {
      readonly kind: "unreadable";
      readonly reason: DevelopmentRuntimeStateUnreadableReason;
      readonly stateFile: string;
    };

export type DevelopmentRuntimeStateFileStatus =
  | "absent"
  | "valid"
  | "unreadable";

export type DevelopmentRuntimeOwnershipStatus =
  | "absent"
  | "established"
  | "unverifiable";

type SupervisorStateFileRead =
  | { readonly kind: "absent" }
  | { readonly kind: "raw"; readonly text: string }
  | {
      readonly kind: "unreadable";
      readonly reason: "permission_denied" | "io_error";
    };

type ParseSupervisorStateResult =
  | {
      readonly kind: "valid";
      readonly state: DevelopmentRuntimeSupervisorState;
    }
  | {
      readonly kind: "invalid";
      readonly reason: "unsupported_schema" | "invalid_shape";
    };

/**
 * Pure parse of already-decoded JSON. Distinguishes unsupported schema from
 * invalid shape — never treats either as "absent".
 */
export function parseSupervisorState(raw: unknown): ParseSupervisorStateResult {
  if (raw === null || typeof raw !== "object") {
    return { kind: "invalid", reason: "invalid_shape" };
  }
  const parsed = raw as Partial<DevelopmentRuntimeSupervisorState> & {
    schemaVersion?: unknown;
  };
  if (parsed.schemaVersion !== DEVELOPMENT_RUNTIME_SUPERVISOR_SCHEMA) {
    return { kind: "invalid", reason: "unsupported_schema" };
  }
  if (
    typeof parsed.runtimeInstanceId !== "string" ||
    parsed.runtimeInstanceId.length === 0 ||
    !isDevelopmentRuntimeIdentityDigest(parsed.runtimeIdentity) ||
    typeof parsed.repositoryKey !== "string" ||
    parsed.repositoryKey.length === 0 ||
    typeof parsed.repositoryRoot !== "string" ||
    parsed.repositoryRoot.length === 0 ||
    typeof parsed.nodeVersion !== "string" ||
    parsed.nodeVersion.length === 0 ||
    !isValidLocalProcessIdentity(parsed.supervisor) ||
    parsed.supervisor.expectedKind !== "supervisor" ||
    typeof parsed.startedAtUtc !== "string" ||
    typeof parsed.heartbeatAtUtc !== "string" ||
    typeof parsed.ready !== "boolean" ||
    !Array.isArray(parsed.children)
  ) {
    return { kind: "invalid", reason: "invalid_shape" };
  }
  for (const child of parsed.children) {
    if (
      child === null ||
      typeof child !== "object" ||
      typeof child.role !== "string" ||
      typeof child.taskQueue !== "string" ||
      typeof child.ready !== "boolean" ||
      !isValidLocalProcessIdentity(child.identity) ||
      child.identity.expectedKind !== child.role
    ) {
      return { kind: "invalid", reason: "invalid_shape" };
    }
  }
  return {
    kind: "valid",
    state: parsed as DevelopmentRuntimeSupervisorState,
  };
}

function readSupervisorStateFile(filePath: string): SupervisorStateFileRead {
  try {
    const text = fs.readFileSync(filePath, "utf8");
    return { kind: "raw", text };
  } catch (error) {
    const code =
      error !== null &&
      typeof error === "object" &&
      "code" in error &&
      typeof (error as { code?: unknown }).code === "string"
        ? (error as { code: string }).code
        : undefined;
    if (code === "ENOENT") {
      return { kind: "absent" };
    }
    if (code === "EACCES" || code === "EPERM") {
      return { kind: "unreadable", reason: "permission_denied" };
    }
    return { kind: "unreadable", reason: "io_error" };
  }
}

/**
 * Authoritative supervisor state read boundary.
 * `absent` means no ownership record. `unreadable` means ownership cannot be
 * established safely and must fail closed for start/down.
 */
export function readDevelopmentRuntimeState(
  storageRoot?: string,
): DevelopmentRuntimeStateReadResult {
  const stateFile = developmentRuntimeStatePath(storageRoot);
  const file = readSupervisorStateFile(stateFile);
  if (file.kind === "absent") {
    return { kind: "absent" };
  }
  if (file.kind === "unreadable") {
    return { kind: "unreadable", reason: file.reason, stateFile };
  }
  let decoded: unknown;
  try {
    decoded = JSON.parse(file.text);
  } catch {
    return { kind: "unreadable", reason: "invalid_json", stateFile };
  }
  const parsed = parseSupervisorState(decoded);
  if (parsed.kind === "valid") {
    return { kind: "valid", state: parsed.state };
  }
  return { kind: "unreadable", reason: parsed.reason, stateFile };
}

function resolveStateRead(
  deps: Partial<DevelopmentRuntimeDeps> | undefined,
  storageRoot: string,
): DevelopmentRuntimeStateReadResult {
  return deps?.readStateResult?.() ?? readDevelopmentRuntimeState(storageRoot);
}

function unreadableStateError(
  operation: "development:runtime" | "development:runtime:down",
  result: Extract<DevelopmentRuntimeStateReadResult, { kind: "unreadable" }>,
): Error {
  return new Error(
    `${operation} fail-closed: supervisor state exists but cannot be safely decoded (${result.reason}); inspect ${result.stateFile} after confirming no LEWO runtime is running`,
  );
}

function ensureStateDirPermissions(dir: string): void {
  fs.mkdirSync(dir, { recursive: true, mode: STATE_DIR_MODE });
  try {
    fs.chmodSync(dir, STATE_DIR_MODE);
  } catch {
    // Best-effort on filesystems that ignore mode bits.
  }
}

function writeStateFile(
  state: DevelopmentRuntimeSupervisorState,
  storageRoot: string,
): void {
  const dir = developmentRuntimeStateDir(storageRoot);
  ensureStateDirPermissions(dir);
  const tmp = path.join(dir, `.${DEVELOPMENT_RUNTIME_STATE_FILE}.tmp`);
  const target = developmentRuntimeStatePath(storageRoot);
  fs.writeFileSync(tmp, `${JSON.stringify(state, null, 2)}\n`, {
    encoding: "utf8",
    mode: STATE_FILE_MODE,
  });
  try {
    fs.chmodSync(tmp, STATE_FILE_MODE);
  } catch {
    // Best-effort.
  }
  fs.renameSync(tmp, target);
  try {
    fs.chmodSync(target, STATE_FILE_MODE);
  } catch {
    // Best-effort.
  }
}

function clearStateFile(storageRoot: string): void {
  const target = developmentRuntimeStatePath(storageRoot);
  try {
    fs.unlinkSync(target);
  } catch {
    // idempotent
  }
}

function defaultLog(line: string): void {
  process.stderr.write(`${line}\n`);
}

function defaultSetTerminalTitle(title: string): void {
  if (!process.stderr.isTTY) {
    return;
  }
  try {
    process.stderr.write(`\x1b]0;${title}\x07`);
  } catch {
    // optional
  }
}

function runNodeScript(
  packageRoot: string,
  scriptArgs: readonly string[],
  env: NodeJS.ProcessEnv,
): void {
  const result = spawnSync(process.execPath, scriptArgs, {
    cwd: packageRoot,
    env,
    encoding: "utf8",
    shell: false,
    stdio: ["ignore", "pipe", "pipe"],
  });
  if (result.status !== 0) {
    const detail =
      (result.stderr || result.stdout || "").trim() ||
      `exit ${result.status ?? "null"}`;
    throw new Error(detail);
  }
}

function defaultTemporalIsRunning(packageRoot: string): boolean {
  const result = spawnSync(
    process.execPath,
    ["scripts/temporal-stack.cjs", "status"],
    {
      cwd: packageRoot,
      encoding: "utf8",
      shell: false,
      stdio: ["ignore", "pipe", "pipe"],
    },
  );
  if (result.status !== 0) {
    return false;
  }
  const out = `${result.stdout ?? ""}${result.stderr ?? ""}`;
  return /\bUp\b/i.test(out) || /running/i.test(out);
}

function defaultTemporalUp(packageRoot: string, env: NodeJS.ProcessEnv): void {
  const result = spawnSync(
    process.execPath,
    ["scripts/temporal-stack.cjs", "up"],
    {
      cwd: packageRoot,
      env,
      encoding: "utf8",
      shell: false,
      stdio: ["ignore", "inherit", "inherit"],
    },
  );
  if (result.status !== 0) {
    throw new Error(`temporal:up failed (exit ${result.status ?? "null"})`);
  }
}

function defaultTemporalVerify(
  packageRoot: string,
  env: NodeJS.ProcessEnv,
): void {
  const result = spawnSync(
    process.execPath,
    ["scripts/temporal-stack.cjs", "verify"],
    {
      cwd: packageRoot,
      env,
      encoding: "utf8",
      shell: false,
      stdio: ["ignore", "inherit", "inherit"],
    },
  );
  if (result.status !== 0) {
    throw new Error(`temporal:verify failed (exit ${result.status ?? "null"})`);
  }
}

function defaultTemporalDown(
  packageRoot: string,
  env: NodeJS.ProcessEnv,
): void {
  const result = spawnSync(
    process.execPath,
    ["scripts/temporal-stack.cjs", "down"],
    {
      cwd: packageRoot,
      env,
      encoding: "utf8",
      shell: false,
      stdio: ["ignore", "inherit", "inherit"],
    },
  );
  if (result.status !== 0) {
    throw new Error(`temporal:down failed (exit ${result.status ?? "null"})`);
  }
}

function defaultEnsureNamespace(input: {
  address: string;
  namespace: string;
  packageRoot: string;
  env: NodeJS.ProcessEnv;
}): void {
  const result = spawnSync(
    process.execPath,
    [
      "scripts/temporal-stack.cjs",
      "ensure-namespace",
      "--namespace",
      input.namespace,
      "--address",
      input.address,
    ],
    {
      cwd: input.packageRoot,
      env: input.env,
      encoding: "utf8",
      shell: false,
      stdio: ["ignore", "pipe", "pipe"],
    },
  );
  if (result.status !== 0) {
    const detail =
      (result.stderr || result.stdout || "").trim() ||
      `exit ${result.status ?? "null"}`;
    throw new Error(`ensure-namespace failed: ${detail}`);
  }
}

function defaultSpawnChild(request: SpawnChildRequest): SpawnedChild {
  const child = spawn(process.execPath, [...request.argv], {
    cwd: request.cwd,
    env: request.env,
    shell: false,
    stdio: ["ignore", "pipe", "pipe"],
  });

  if (child.pid === undefined) {
    throw new Error(`failed to spawn role ${request.role}`);
  }
  if (child.stdout === null || child.stderr === null) {
    throw new Error(`failed to pipe stdio for role ${request.role}`);
  }

  return {
    role: request.role,
    pid: child.pid,
    stdout: child.stdout,
    stderr: child.stderr,
    kill: (signal) => child.kill(signal),
    get exitCode() {
      return child.exitCode;
    },
    get signalCode() {
      return child.signalCode;
    },
    on: (event, listener) => {
      child.on(event, listener);
    },
  };
}

function defaultNpmBuild(cwd: string, env: NodeJS.ProcessEnv): void {
  const npmExecPath = process.env.npm_execpath;
  const argv =
    npmExecPath !== undefined && npmExecPath.length > 0
      ? [npmExecPath, "run", "build"]
      : undefined;
  if (argv === undefined) {
    const result = spawnSync("npm", ["run", "build"], {
      cwd,
      env,
      encoding: "utf8",
      shell: false,
      stdio: ["ignore", "inherit", "inherit"],
    });
    if (result.status !== 0) {
      throw new Error(`npm run build failed (exit ${result.status ?? "null"})`);
    }
    return;
  }
  const result = spawnSync(process.execPath, argv, {
    cwd,
    env,
    encoding: "utf8",
    shell: false,
    stdio: ["ignore", "inherit", "inherit"],
  });
  if (result.status !== 0) {
    throw new Error(`npm run build failed (exit ${result.status ?? "null"})`);
  }
}

function validateStaticCoreConfigs(
  env: NodeJS.ProcessEnv,
  withPublisher: boolean,
  log: (line: string) => void,
): void {
  try {
    const mode = loadRuntimeMode(env);
    if (mode !== "development") {
      throw new Error(
        "development:runtime requires LEWO_RUNTIME_MODE=development",
      );
    }
    loadTemporalConnectionConfig(env);
    loadWorkspaceRuntimeConfig(env);
    loadExecutorRuntimeConfig(env);
    loadValidationRuntimeConfig(env);
    loadReportValidatorRuntimeConfig(env);
    const reviewer = loadReviewerRuntimeConfig(env);
    assertReviewerProviderCapabilities(reviewer);
    loadCommitRuntimeConfig(env);
    if (withPublisher) {
      loadPublisherRuntimeConfig(env);
    }
  } catch (error) {
    if (isOrchestrationBoundaryError(error)) {
      throw new Error(`role configuration: ${error.message}`);
    }
    throw error;
  }
  log("[runtime] static core role configuration validated");
  if (withPublisher) {
    log("[runtime] optional publisher configuration validated");
  }
}

function prefixChildOutput(
  role: string,
  stream: NodeJS.ReadableStream,
  log: (line: string) => void,
  onLine?: (line: string) => void,
): void {
  let buffer = "";
  stream.setEncoding("utf8");
  stream.on("data", (chunk: string) => {
    buffer += chunk;
    let idx = buffer.indexOf("\n");
    while (idx !== -1) {
      const line = buffer.slice(0, idx).replace(/\r$/, "");
      buffer = buffer.slice(idx + 1);
      log(`[${role}] ${line}`);
      onLine?.(line);
      idx = buffer.indexOf("\n");
    }
  });
  stream.on("end", () => {
    if (buffer.length > 0) {
      const line = buffer.replace(/\r$/, "");
      log(`[${role}] ${line}`);
      onLine?.(line);
      buffer = "";
    }
  });
}

function syncWaitUntil(deadlineMs: number): void {
  while (Date.now() < deadlineMs) {
    // sync backoff without shell sleep
  }
}

function resolveFence(
  deps?: Partial<DevelopmentRuntimeDeps>,
): ProcessIdentityFence {
  return deps?.processIdentityFence ?? defaultProcessIdentityFence;
}

/**
 * Evaluate existing supervisor state for start / recovery decisions.
 * Never signals processes.
 */
export function classifyExistingSupervisorState(
  state: DevelopmentRuntimeSupervisorState,
  fence: ProcessIdentityFence = defaultProcessIdentityFence,
): {
  readonly supervisorStatus: ProcessIdentityStatus;
  readonly childStatuses: readonly ProcessIdentityStatus[];
  readonly anyUnverifiable: boolean;
  readonly allGoneOrStale: boolean;
} {
  const supervisorStatus = fence.classifyProcessIdentity(state.supervisor);
  const childStatuses = state.children.map((child) =>
    fence.classifyProcessIdentity(child.identity),
  );
  const allStatuses = [supervisorStatus, ...childStatuses];
  return {
    supervisorStatus,
    childStatuses,
    anyUnverifiable: allStatuses.some((s) => s === "unverifiable"),
    allGoneOrStale: allStatuses.every((s) => s === "absent" || s === "stale"),
  };
}

export interface StartDevelopmentRuntimeOptions {
  readonly withPublisher?: boolean;
  /** When true, exit successfully immediately after READY (smoke harness). */
  readonly smoke?: boolean;
  readonly env?: NodeJS.ProcessEnv;
  readonly deps?: Partial<DevelopmentRuntimeDeps>;
}

export interface DevelopmentRuntimeStatusChildReport {
  readonly role: string;
  readonly pid: number | null;
  readonly alive: boolean;
  readonly ready: boolean;
  readonly identityStatus: ProcessIdentityStatus | "none";
}

export interface DevelopmentRuntimeStatusReport {
  readonly supervisorRunning: boolean;
  readonly supervisorPid: number | null;
  readonly supervisorIdentityStatus: ProcessIdentityStatus | "none";
  readonly stateFileStatus: DevelopmentRuntimeStateFileStatus;
  readonly ownershipStatus: DevelopmentRuntimeOwnershipStatus;
  readonly unreadableReason: DevelopmentRuntimeStateUnreadableReason | null;
  readonly runtimeInstanceId: string | null;
  /** Live runtime implementation identity from supervisor state, if present. */
  readonly liveRuntimeIdentity: string | null;
  readonly repositoryKey: string | null;
  readonly ready: boolean;
  readonly coreRolesReady: boolean;
  readonly heartbeatFresh: boolean;
  readonly startedAtUtc: string | null;
  readonly heartbeatAtUtc: string | null;
  readonly temporalRunning: boolean;
  readonly temporalAddress: string;
  readonly temporalNamespace: string;
  readonly temporalUiUrl: string;
  readonly coreRolesExpected: readonly string[];
  readonly children: readonly DevelopmentRuntimeStatusChildReport[];
  readonly publisherRunning: boolean;
  readonly stateFile: string;
  readonly note: string;
  readonly models: {
    readonly executor: {
      readonly backend: string;
      readonly model: string;
      readonly reasoningEffort: string;
    } | null;
    readonly reviewer: {
      readonly backend: string;
      readonly model: string;
      readonly reasoningEffort: string;
    } | null;
  };
}

/**
 * Report local runtime status (no secrets).
 * Liveness requires saved process identity to match the live kernel identity.
 * Absent state ≠ unreadable state.
 */
export function getDevelopmentRuntimeStatus(options?: {
  readonly env?: NodeJS.ProcessEnv;
  readonly packageRoot?: string;
  readonly deps?: Partial<DevelopmentRuntimeDeps>;
  readonly now?: () => Date;
}): DevelopmentRuntimeStatusReport {
  const env = applyDevelopmentLocalDefaults({
    ...(options?.env ?? process.env),
  });
  const packageRoot =
    options?.packageRoot ??
    options?.deps?.packageRoot ??
    packageRootFromModule();
  const storageRoot = env.LEWO_STORAGE_ROOT!;
  const fence = resolveFence(options?.deps);
  const stateFile = developmentRuntimeStatePath(storageRoot);
  const readResult = resolveStateRead(options?.deps, storageRoot);
  const temporalRunning = defaultTemporalIsRunning(packageRoot);
  const coreRoles = resolveDevelopmentRuntimeRoles({
    withPublisher: false,
  }).map((d) => d.role);
  const nowMs = (
    options?.now ??
    options?.deps?.now ??
    (() => new Date())
  )().getTime();
  const heartbeatFreshMs =
    options?.deps?.heartbeatFreshMs ?? DEFAULT_HEARTBEAT_FRESH_MS;

  const emptyChildren: DevelopmentRuntimeStatusChildReport[] = coreRoles.map(
    (role) => ({
      role,
      pid: null as number | null,
      alive: false,
      ready: false,
      identityStatus: "none" as const,
    }),
  );

  if (readResult.kind === "absent") {
    return {
      supervisorRunning: false,
      supervisorPid: null,
      supervisorIdentityStatus: "none",
      stateFileStatus: "absent",
      ownershipStatus: "absent",
      unreadableReason: null,
      runtimeInstanceId: null,
      liveRuntimeIdentity: null,
      repositoryKey: null,
      ready: false,
      coreRolesReady: false,
      heartbeatFresh: false,
      startedAtUtc: null,
      heartbeatAtUtc: null,
      temporalRunning,
      temporalAddress: env.TEMPORAL_ADDRESS ?? DEFAULT_TEMPORAL_ADDRESS,
      temporalNamespace: env.TEMPORAL_NAMESPACE ?? DEFAULT_TEMPORAL_NAMESPACE,
      temporalUiUrl: TEMPORAL_UI_URL,
      coreRolesExpected: coreRoles,
      children: emptyChildren,
      publisherRunning: false,
      stateFile,
      models: readStatusModels(env),
      note:
        "No supervisor state file. PID values are diagnostic only; ownership requires PID + Linux /proc starttime identity.",
    };
  }

  if (readResult.kind === "unreadable") {
    return {
      supervisorRunning: false,
      supervisorPid: null,
      supervisorIdentityStatus: "none",
      stateFileStatus: "unreadable",
      ownershipStatus: "unverifiable",
      unreadableReason: readResult.reason,
      runtimeInstanceId: null,
      liveRuntimeIdentity: null,
      repositoryKey: null,
      ready: false,
      coreRolesReady: false,
      heartbeatFresh: false,
      startedAtUtc: null,
      heartbeatAtUtc: null,
      temporalRunning,
      temporalAddress: env.TEMPORAL_ADDRESS ?? DEFAULT_TEMPORAL_ADDRESS,
      temporalNamespace: env.TEMPORAL_NAMESPACE ?? DEFAULT_TEMPORAL_NAMESPACE,
      temporalUiUrl: TEMPORAL_UI_URL,
      coreRolesExpected: coreRoles,
      children: emptyChildren,
      publisherRunning: false,
      stateFile: readResult.stateFile,
      models: readStatusModels(env),
      note:
        "Supervisor state exists but cannot be safely decoded (absent ≠ unreadable). Ownership is unverifiable; start/down fail closed until resolved. Do not blindly delete the state file.",
    };
  }

  const state = readResult.state;
  const supervisorStatus = fence.classifyProcessIdentity(state.supervisor);
  const supervisorMatched = supervisorStatus === "matched";

  const children: DevelopmentRuntimeStatusChildReport[] = state.children.map(
    (child) => {
      const identityStatus = fence.classifyProcessIdentity(child.identity);
      return {
        role: child.role,
        pid: child.identity.pid,
        alive: identityStatus === "matched",
        ready: supervisorMatched && child.ready && identityStatus === "matched",
        identityStatus,
      };
    },
  );

  const publisherChild = state.children.find((c) => c.role === "publisher");
  const publisherRunning =
    publisherChild !== undefined &&
    fence.classifyProcessIdentity(publisherChild.identity) === "matched";

  const coreRolesReady =
    supervisorMatched &&
    state.ready === true &&
    coreRoles.every((role) => {
      const child = children.find((c) => c.role === role);
      return child !== undefined && child.alive && child.ready;
    });

  const heartbeatAtUtc = state.heartbeatAtUtc;
  const heartbeatMs = Date.parse(heartbeatAtUtc);
  const heartbeatAge = nowMs - heartbeatMs;
  const heartbeatFresh =
    Number.isFinite(heartbeatMs) &&
    heartbeatAge >= 0 &&
    heartbeatAge <= heartbeatFreshMs;

  return {
    supervisorRunning: supervisorMatched,
    supervisorPid: supervisorMatched ? state.supervisor.pid : null,
    supervisorIdentityStatus: supervisorStatus,
    stateFileStatus: "valid",
    ownershipStatus: "established",
    unreadableReason: null,
    runtimeInstanceId: state.runtimeInstanceId,
    liveRuntimeIdentity: state.runtimeIdentity,
    repositoryKey: state.repositoryKey,
    ready: coreRolesReady,
    coreRolesReady,
    heartbeatFresh,
    startedAtUtc: state.startedAtUtc,
    heartbeatAtUtc,
    temporalRunning,
    temporalAddress: env.TEMPORAL_ADDRESS ?? DEFAULT_TEMPORAL_ADDRESS,
    temporalNamespace: env.TEMPORAL_NAMESPACE ?? DEFAULT_TEMPORAL_NAMESPACE,
    temporalUiUrl: TEMPORAL_UI_URL,
    coreRolesExpected: coreRoles,
    children,
    publisherRunning,
    stateFile,
    models: readStatusModels(env),
    note:
      "PID values are diagnostic only. Process ownership requires PID + Linux /proc starttime identity. Stale or PID-reused state never authorizes signals or implies active pollers. Positive READY requires all required core roles identity-matched under the supervisor runtimeIdentity.",
  };
}

function logSignalResult(
  log: (line: string) => void,
  label: string,
  identity: LocalProcessIdentity,
  result: ReturnType<ProcessIdentityFence["signalOwnedProcess"]>,
): void {
  if (result.outcome === "signaled") {
    log(
      `[runtime] signaled ${label} pid=${identity.pid} ${result.signal} (identity matched)`,
    );
    return;
  }
  if (result.outcome === "skipped") {
    log(
      `[runtime] skipped ${label} pid=${identity.pid}: identity ${result.reason} (no signal)`,
    );
    return;
  }
  log(`[runtime] signal error ${label} pid=${identity.pid}: ${result.message}`);
}

/**
 * Stop owned Workers (identity-fenced) and repository Temporal stack.
 * Idempotent when ownership state is absent or valid. Does not delete Temporal
 * persistence volume / ArtifactStore / workspace history / campaign history.
 *
 * Never signals a process merely because a stale state file recorded its PID.
 * Unreadable ownership state fails closed: no process signal, no state clear,
 * and Temporal is left untouched.
 */
export function stopDevelopmentRuntime(options?: {
  readonly env?: NodeJS.ProcessEnv;
  readonly packageRoot?: string;
  readonly deps?: Partial<DevelopmentRuntimeDeps>;
}): void {
  const env = applyDevelopmentLocalDefaults({
    ...(options?.env ?? process.env),
  });
  const packageRoot =
    options?.packageRoot ??
    options?.deps?.packageRoot ??
    packageRootFromModule();
  const log = options?.deps?.log ?? defaultLog;
  const storageRoot = env.LEWO_STORAGE_ROOT!;
  const fence = resolveFence(options?.deps);
  const gracefulMs =
    options?.deps?.gracefulShutdownMs ?? DEFAULT_GRACEFUL_SHUTDOWN_MS;
  const readResult = resolveStateRead(options?.deps, storageRoot);
  const clearState =
    options?.deps?.clearState ?? (() => clearStateFile(storageRoot));

  if (readResult.kind === "unreadable") {
    throw unreadableStateError("development:runtime:down", readResult);
  }

  if (readResult.kind === "valid") {
    const state = readResult.state;
    const classification = classifyExistingSupervisorState(state, fence);
    if (classification.anyUnverifiable) {
      throw new Error(
        "development:runtime:down fail-closed: at least one saved process identity is unverifiable on this platform/host; refusing to signal PIDs or clear ambiguous supervisor state. Inspect the state file and resolve ownership manually.",
      );
    }

    const supervisorMatched =
      classification.supervisorStatus === "matched" &&
      state.supervisor.pid !== process.pid;

    if (supervisorMatched) {
      // Preferred path: signal verified supervisor; let it stop owned children.
      const term = fence.signalOwnedProcess(state.supervisor, "SIGTERM");
      logSignalResult(log, "supervisor", state.supervisor, term);

      const deadline = Date.now() + gracefulMs;
      while (Date.now() < deadline) {
        if (fence.classifyProcessIdentity(state.supervisor) !== "matched") {
          break;
        }
        syncWaitUntil(Date.now() + 100);
      }

      // Re-check before escalating supervisor — never reuse a stale match.
      if (fence.classifyProcessIdentity(state.supervisor) === "matched") {
        const kill = fence.signalOwnedProcess(state.supervisor, "SIGKILL");
        logSignalResult(log, "supervisor", state.supervisor, kill);
        syncWaitUntil(Date.now() + 200);
      }
    }

    // Recovery: orphan Workers only when supervisor is definitely gone and
    // each child's saved identity still matches the live kernel process.
    const supervisorStillMatched =
      fence.classifyProcessIdentity(state.supervisor) === "matched";
    if (!supervisorStillMatched) {
      for (const child of state.children) {
        const result = fence.signalOwnedProcess(child.identity, "SIGTERM");
        logSignalResult(log, child.role, child.identity, result);
      }

      const orphanDeadline = Date.now() + Math.min(gracefulMs, 5_000);
      while (Date.now() < orphanDeadline) {
        const anyMatched = state.children.some(
          (c) => fence.classifyProcessIdentity(c.identity) === "matched",
        );
        if (!anyMatched) {
          break;
        }
        syncWaitUntil(Date.now() + 100);
      }

      for (const child of state.children) {
        // Fresh classify immediately before SIGKILL — never reuse TERM match.
        if (fence.classifyProcessIdentity(child.identity) === "matched") {
          const kill = fence.signalOwnedProcess(child.identity, "SIGKILL");
          logSignalResult(log, child.role, child.identity, kill);
        }
      }
    } else {
      log(
        "[runtime] supervisor still identity-matched after wait; orphan Worker signaling skipped (supervisor owns ChildProcess handles)",
      );
    }

    const after = classifyExistingSupervisorState(state, fence);
    if (after.anyUnverifiable) {
      throw new Error(
        "development:runtime:down fail-closed after signaling: process identity became unverifiable; supervisor state left in place",
      );
    }
    if (!after.allGoneOrStale) {
      throw new Error(
        "development:runtime:down fail-closed: one or more claimed processes remain identity-matched; supervisor state left in place",
      );
    }
    clearState();
    log("[runtime] cleared supervisor state file");
  } else {
    log("[runtime] no supervisor state file; Worker stop skipped");
  }

  try {
    (options?.deps?.temporalDown ??
      (() => defaultTemporalDown(packageRoot, env)))();
    log("[runtime] Temporal stack stopped (persistence volume preserved)");
  } catch (error) {
    log(
      `[runtime] Temporal down: ${
        error instanceof Error ? error.message : String(error)
      }`,
    );
  }
}

/**
 * Resolve how to treat a *valid* on-disk supervisor state before starting.
 * Unreadable state is rejected by the caller before this helper runs.
 */
export function resolveStartupAgainstExistingState(
  existing: DevelopmentRuntimeSupervisorState | null,
  fence: ProcessIdentityFence,
): {
  readonly action: "reject_running" | "clear_stale" | "fail_closed" | "none";
  readonly message?: string;
} {
  if (existing === null) {
    return { action: "none" };
  }
  const classification = classifyExistingSupervisorState(existing, fence);
  if (classification.supervisorStatus === "matched") {
    return {
      action: "reject_running",
      message: `development runtime already running (supervisor pid=${existing.supervisor.pid} runtimeInstanceId=${existing.runtimeInstanceId})`,
    };
  }
  if (classification.anyUnverifiable) {
    return {
      action: "fail_closed",
      message:
        "development:runtime fail-closed: existing supervisor state has unverifiable process identity; refusing to overwrite ambiguously-owned state or signal PIDs. Inspect/remove the state only after confirming no LEWO runtime owns those processes.",
    };
  }
  // absent or stale supervisor (and no unverifiable children) → discard.
  return {
    action: "clear_stale",
    message:
      classification.supervisorStatus === "stale"
        ? `discarding stale supervisor state (pid=${existing.supervisor.pid} reused or start identity mismatch)`
        : `discarding stale supervisor state (supervisor pid=${existing.supervisor.pid} absent)`,
  };
}

/**
 * Start and supervise the local DevelopmentRun runtime (foreground).
 */
export async function startDevelopmentRuntime(
  options: StartDevelopmentRuntimeOptions = {},
): Promise<void> {
  const withPublisher = options.withPublisher === true;
  const smoke = options.smoke === true;
  const env = applyDevelopmentLocalDefaults({
    ...(options.env ?? process.env),
  });
  const packageRoot = options.deps?.packageRoot ?? packageRootFromModule();
  const log = options.deps?.log ?? defaultLog;
  const setTitle = options.deps?.setTerminalTitle ?? defaultSetTerminalTitle;
  const spawnChild = options.deps?.spawnChild ?? defaultSpawnChild;
  const runBuild = options.deps?.runNpmBuild ?? defaultNpmBuild;
  const readyTimeoutMs =
    options.deps?.workerReadyTimeoutMs ?? DEFAULT_WORKER_READY_TIMEOUT_MS;
  const gracefulMs =
    options.deps?.gracefulShutdownMs ?? DEFAULT_GRACEFUL_SHUTDOWN_MS;
  const installSignals = options.deps?.installSignalHandlers !== false;
  const storageRoot = env.LEWO_STORAGE_ROOT!;
  const fence = resolveFence(options.deps);
  const now = options.deps?.now ?? (() => new Date());
  const createRuntimeInstanceId =
    options.deps?.createRuntimeInstanceId ?? (() => randomUUID());

  setTitle("LEWO runtime");

  if (loadRuntimeMode(env) !== "development") {
    throw new Error(
      "development:runtime requires LEWO_RUNTIME_MODE=development",
    );
  }

  if (!fence.platformSupportsIdentity()) {
    throw new Error(
      "development:runtime fail-closed: process identity fencing requires Linux /proc; refusing to start without ownership proof",
    );
  }

  const existingRead = resolveStateRead(options.deps, storageRoot);
  if (existingRead.kind === "unreadable") {
    throw unreadableStateError("development:runtime", existingRead);
  }
  const existing =
    existingRead.kind === "valid" ? existingRead.state : null;
  const startup = resolveStartupAgainstExistingState(existing, fence);
  if (startup.action === "reject_running") {
    throw new Error(startup.message!);
  }
  if (startup.action === "fail_closed") {
    throw new Error(startup.message!);
  }
  if (startup.action === "clear_stale") {
    log(`[runtime] ${startup.message}`);
    (options.deps?.clearState ?? (() => clearStateFile(storageRoot)))();
  }

  const startedAtUtc = now().toISOString();
  const runtimeInstanceId = createRuntimeInstanceId();
  const supervisorIdentity = fence.captureProcessIdentity(
    process.pid,
    "supervisor",
  );

  const temporalWasRunning =
    options.deps?.temporalIsRunning?.() ??
    defaultTemporalIsRunning(packageRoot);
  let temporalStartedBySupervisor = false;

  if (!temporalWasRunning) {
    log("[runtime] Temporal was stopped; starting repository Temporal stack");
    (options.deps?.temporalUp ?? (() => defaultTemporalUp(packageRoot, env)))();
    temporalStartedBySupervisor = true;
  } else {
    log("[runtime] Temporal already running; reusing repository stack");
  }

  (options.deps?.temporalVerify ??
    (() => defaultTemporalVerify(packageRoot, env)))();

  const temporal = loadTemporalConnectionConfig(env);
  (options.deps?.ensureNamespace ??
    ((input) =>
      defaultEnsureNamespace({
        ...input,
        packageRoot,
        env,
      })))({
    address: temporal.address,
    namespace: temporal.namespace,
  });
  log(
    `[runtime] Temporal: running address=${temporal.address} namespace=${temporal.namespace} ui=${TEMPORAL_UI_URL}`,
  );

  if (options.deps?.validateConfigs !== undefined) {
    options.deps.validateConfigs(env, withPublisher);
  } else {
    validateStaticCoreConfigs(env, withPublisher, log);
  }

  const workspaceConfig = loadWorkspaceRuntimeConfig(env);
  const repositoryKey =
    workspaceConfig.capabilities.repository.repositoryKey;
  const repositoryRoot =
    workspaceConfig.capabilities.repository.repositoryRoot;
  const computeIdentity =
    options.deps?.computeRuntimeIdentity ?? computeDevelopmentRuntimeIdentity;
  const modelRuntimeProfileDigest = resolveIdentityProfileDigest({
    env,
    storageRoot,
    deps: options.deps,
  });
  if (options.deps?.computeRuntimeIdentity === undefined) {
    resolveModelRuntimeAuthority(env);
  }

  // Build snapshot fence: identity must be identical before and after the
  // production build so injected Workers cannot load dist A under identity B.
  let identityBefore;
  try {
    identityBefore = computeIdentity({
      packageRoot,
      repositoryKey,
      repositoryRoot,
      modelRuntimeProfileDigest,
    });
  } catch (error) {
    const detail = error instanceof Error ? error.message : String(error);
    throw new Error(
      `development:runtime fail-closed: runtime identity unverifiable before build (${detail}); refusing to spawn Workers`,
    );
  }
  log(`[runtime] pre-build runtimeIdentity = ${identityBefore.runtimeIdentity}`);

  log("[runtime] building agent-orchestration once");
  runBuild(packageRoot, env);

  let identity;
  try {
    identity = computeIdentity({
      packageRoot,
      repositoryKey,
      repositoryRoot,
      modelRuntimeProfileDigest,
    });
  } catch (error) {
    const detail = error instanceof Error ? error.message : String(error);
    throw new Error(
      `development:runtime fail-closed: runtime identity unverifiable after build (${detail}); refusing to spawn Workers`,
    );
  }
  if (identity.runtimeIdentity !== identityBefore.runtimeIdentity) {
    throw new Error(
      `development:runtime fail-closed: runtime identity changed during build ` +
        `(before=${identityBefore.runtimeIdentity} after=${identity.runtimeIdentity}); ` +
        `refusing to spawn Workers — retry from a stable working tree`,
    );
  }
  log(`[runtime] runtimeIdentity = ${identity.runtimeIdentity}`);
  log(
    `[runtime] models executor=${env.LEWO_EXECUTOR_BACKEND ?? "unset"}/${env.LEWO_EXECUTOR_CODEX_MODEL ?? env.LEWO_EXECUTOR_CURSOR_MODEL ?? env.LEWO_EXECUTOR_CLAUDE_MODEL ?? "unset"}/${env.LEWO_EXECUTOR_REASONING_EFFORT ?? "unset"} reviewer=${env.LEWO_REVIEWER_BACKEND ?? "unset"}/${env.LEWO_REVIEWER_CODEX_MODEL ?? env.LEWO_REVIEWER_CURSOR_MODEL ?? env.LEWO_REVIEWER_CLAUDE_MODEL ?? "unset"}/${env.LEWO_REVIEWER_REASONING_EFFORT ?? "unset"}`,
  );
  log(`[runtime] runtimeInstanceId = ${runtimeInstanceId}`);

  const roles = resolveDevelopmentRuntimeRoles({ withPublisher });
  log(`[runtime] starting Workers: ${roles.map((r) => r.role).join(", ")}`);

  type LiveChild = {
    descriptor: DevelopmentRuntimeRoleDescriptor;
    child: SpawnedChild;
    identity: LocalProcessIdentity;
    ready: boolean;
  };

  const live: LiveChild[] = [];
  let shuttingDown = false;
  let readyReported = false;
  let failReason: string | null = null;
  /** Once true, positive READY authority is revoked for freshness proofs. */
  let positiveAuthorityRevoked = false;

  const persist = (ready: boolean) => {
    const effectiveReady = ready && !positiveAuthorityRevoked;
    const state: DevelopmentRuntimeSupervisorState = {
      schemaVersion: DEVELOPMENT_RUNTIME_SUPERVISOR_SCHEMA,
      runtimeInstanceId,
      runtimeIdentity: identity.runtimeIdentity,
      repositoryKey,
      repositoryRoot,
      nodeVersion: identity.bindings.nodeVersion,
      supervisor: supervisorIdentity,
      startedAtUtc,
      packageRoot: identity.bindings.packageRoot,
      withPublisher,
      temporalWasRunningAtStart: temporalWasRunning,
      temporalStartedBySupervisor,
      temporalAddress: temporal.address,
      temporalNamespace: temporal.namespace,
      temporalUiUrl: TEMPORAL_UI_URL,
      children: live.map((entry) => ({
        role: entry.descriptor.role,
        identity: entry.identity,
        taskQueue: entry.descriptor.taskQueue,
        ready: entry.ready,
      })),
      ready: effectiveReady,
      heartbeatAtUtc: now().toISOString(),
    };
    (options.deps?.writeState ?? ((s) => writeStateFile(s, storageRoot)))(state);
  };

  const stopAllChildren = async (signal: NodeJS.Signals = "SIGTERM") => {
    for (const entry of live) {
      try {
        entry.child.kill(signal);
      } catch {
        // best-effort — ChildProcess handle is owned by this supervisor
      }
    }
    const deadline = Date.now() + gracefulMs;
    while (Date.now() < deadline) {
      const anyAlive = live.some(
        (entry) =>
          entry.child.exitCode === null && entry.child.signalCode === null,
      );
      if (!anyAlive) {
        break;
      }
      await new Promise((r) => setTimeout(r, 100));
    }
    for (const entry of live) {
      if (entry.child.exitCode === null && entry.child.signalCode === null) {
        try {
          entry.child.kill("SIGKILL");
        } catch {
          // best-effort
        }
      }
    }
  };

  const shutdown = async (reason: string, exitCode: number) => {
    if (shuttingDown) {
      return;
    }
    shuttingDown = true;
    failReason = reason;
    // Revoke positive READY authority before signaling children so freshness
    // proofs cannot observe a half-dead "ready" runtime.
    positiveAuthorityRevoked = true;
    persist(false);
    log(`[runtime] shutting down: ${reason}`);
    await stopAllChildren("SIGTERM");
    (options.deps?.clearState ?? (() => clearStateFile(storageRoot)))();
    log(
      "[runtime] Temporal left running: use development:runtime:down to stop.",
    );
    if (exitCode !== 0) {
      process.exitCode = exitCode;
    }
  };

  const childEnv: NodeJS.ProcessEnv = {
    ...env,
    [LEWO_RUNTIME_IDENTITY_ENV]: identity.runtimeIdentity,
    [LEWO_RUNTIME_INSTANCE_ID_ENV]: runtimeInstanceId,
  };

  for (const descriptor of roles) {
    const child = spawnChild({
      role: descriptor.role,
      argv: descriptor.argv,
      cwd: packageRoot,
      env: childEnv,
    });
    // Capture kernel identity immediately after process creation.
    const childIdentity = fence.captureProcessIdentity(
      child.pid,
      descriptor.role,
    );
    const entry: LiveChild = {
      descriptor,
      child,
      identity: childIdentity,
      ready: false,
    };
    live.push(entry);

    const onReadyLine = (line: string) => {
      const parsed = parseWorkerReadyLine(line);
      if (parsed === null) {
        return;
      }
      if (
        parsed.role === descriptor.role &&
        parsed.taskQueue === descriptor.taskQueue
      ) {
        entry.ready = true;
        persist(readyReported);
      }
    };

    prefixChildOutput(descriptor.logPrefix, child.stdout, log, onReadyLine);
    prefixChildOutput(descriptor.logPrefix, child.stderr, log, onReadyLine);

    child.on("exit", (code, signal) => {
      if (shuttingDown) {
        return;
      }
      const detail =
        signal !== null ? `signal ${signal}` : `exit ${code ?? "null"}`;
      void shutdown(
        `mandatory Worker ${descriptor.role} exited unexpectedly (${detail})`,
        1,
      ).then(() => {
        // Foreground supervisor ends after fail-stop.
      });
    });
  }

  persist(false);

  const readyDeadline = Date.now() + readyTimeoutMs;
  while (Date.now() < readyDeadline) {
    if (failReason !== null) {
      throw new Error(failReason);
    }
    if (live.every((entry) => entry.ready)) {
      break;
    }
    const exitedEarly = live.find(
      (entry) =>
        !entry.ready &&
        (entry.child.exitCode !== null || entry.child.signalCode !== null),
    );
    if (exitedEarly !== undefined) {
      await shutdown(
        `Worker ${exitedEarly.descriptor.role} exited before READY`,
        1,
      );
      throw new Error(
        `Worker ${exitedEarly.descriptor.role} exited before READY`,
      );
    }
    await new Promise((r) => setTimeout(r, 50));
  }

  if (!live.every((entry) => entry.ready)) {
    const pending = live
      .filter((e) => !e.ready)
      .map((e) => e.descriptor.role)
      .join(", ");
    await shutdown(`Workers not READY before timeout: ${pending}`, 1);
    throw new Error(`Workers not READY before timeout: ${pending}`);
  }

  readyReported = true;
  persist(true);
  log(
    "[runtime] READY — core campaign Workers are up (no DevelopmentRun started)",
  );
  log(`[runtime] runtimeIdentity = ${identity.runtimeIdentity}`);
  log(`[runtime] runtimeInstanceId = ${runtimeInstanceId}`);
  log(
    `[runtime] Temporal: running address=${temporal.address} namespace=${temporal.namespace} ui=${TEMPORAL_UI_URL}`,
  );

  if (smoke) {
    await shutdown("smoke mode: READY reached", 0);
    return;
  }

  if (installSignals) {
    const onSignal = (signal: NodeJS.Signals) => {
      void shutdown(`received ${signal}`, 0);
    };
    process.on("SIGINT", () => onSignal("SIGINT"));
    process.on("SIGTERM", () => onSignal("SIGTERM"));
    if (process.platform !== "win32") {
      process.on("SIGHUP", () => onSignal("SIGHUP"));
    }
  }

  // Stay foreground until shutdown completes (child exit handler or signal).
  await new Promise<void>((resolve) => {
    let lastPersist = Date.now();
    const timer = setInterval(() => {
      if (shuttingDown) {
        clearInterval(timer);
        resolve();
        return;
      }
      if (Date.now() - lastPersist >= 5_000) {
        persist(true);
        lastPersist = Date.now();
      }
    }, 100);
  });

  if (failReason !== null && process.exitCode === undefined) {
    process.exitCode = 1;
  }
}

/** @internal test helper */
export const _developmentRuntimeInternals = {
  defaultSpawnChild,
  runNodeScript,
  packageRootFromModule,
  osHomedir: () => os.homedir(),
  writeStateFile,
  clearStateFile,
  parseSupervisorState,
  readSupervisorStateFile,
  ensureStateDirPermissions,
  createProcessIdentityFence,
};
