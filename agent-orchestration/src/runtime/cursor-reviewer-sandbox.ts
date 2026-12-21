/**
 * Cursor reviewer OS/filesystem confinement (TA029).
 *
 * Ask mode (`--mode ask`) is documented read-only exploration. It is NOT the
 * filesystem security proof. `--print` is a powerful automation mode.
 * `--workspace` selects the project root, not a sandbox. `--trust` is
 * workspace-trust handling, not reviewer readable-root policy.
 *
 * Containment layers (do not collapse these):
 * 1. LEWO bubblewrap owns outer filesystem confinement (reviewer view RO,
 *    output dir RW, sealed HOME, no repository/HOME/storage-root/SSH/Docker).
 *    Cursor `--trust` and its sandbox helper write under `$HOME/.cursor`
 *    (`projects/.workspace-trusted`, `sandbox-policies`). That directory is a
 *    writable overlay in the provider state root. Each launch copies the
 *    sealed `cli-config.json` into that overlay as a normal file: the CLI
 *    atomically replaces it on startup, and a read-only bind makes that
 *    rename fail with EBUSY. The sealed source file and auth stay read-only.
 * 2. Cursor permission deny owns model-tool denial (Shell/Write/WebFetch/MCP
 *    /credential Read). Provider process network is retained for Cursor API
 *    transport and is distinct from model WebFetch/shell authority.
 * 3. Reviewer workspace is a trusted passive projection (`subject-index.json`
 *    + opaque `subject-data/` objects + `evidence/`). Product-controlled
 *    original pathnames never become Cursor workspace paths. Nested AGENTS.md,
 *    `.cursor/`, skills, and MCP files therefore cannot be auto-discovered.
 *    Installed CLI 2026.08.25-3e8eec8 does not document
 *    `--disable-project-configs`. A `subject/` prefix alone is insufficient:
 *    Cursor applies nested AGENTS.md and discovers nested `.cursor` /
 *    `.agents` / `.claude` / `.codex` skill and MCP surfaces.
 */

import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { spawnSync } from "node:child_process";
import { randomUUID } from "node:crypto";
import { accessSync, constants } from "node:fs";
import type { ProviderInvocation } from "../executor/providers/types.js";
import { failBoundary } from "../storage/errors.js";
import { ensureDirContained } from "../storage/safe-path.js";
import {
  BUBBLEWRAP_EXECUTABLE,
  isBubblewrapAvailable,
  wrapProviderInvocationForSandbox,
  type ProviderSandboxMount,
  type ProviderSandboxPlan,
} from "./provider-sandbox.js";

const HOST_CURSOR_AUTH_RELATIVE = [".config", "cursor", "auth.json"] as const;
const CAPABILITY_PROBE_TIMEOUT_MS = 45_000;
const CAPABILITY_PROBE_MAX_BUFFER = 256 * 1024;

/**
 * Proven from installed Cursor CLI 2026.08.25-3e8eec8:
 * permission entries are `Kind(pattern)` and `matchGlob` treats `*` as a
 * wildcard. MCP requires `server:tool` (`Mcp(*:*)`). Path kinds (Read/Write)
 * match `Kind(path-or-glob)`. Shell matches `Shell(command-or-glob)`.
 * WebFetch matches `WebFetch(domain-or-glob)`.
 *
 * Installed `agent --help` does not document `--disable-project-configs`.
 */
export const CURSOR_CLI_DOCUMENTS_DISABLE_PROJECT_CONFIGS = false;
export const CURSOR_REVIEWER_PROJECT_CONFIG_ISOLATION =
  "passive-subject-objects" as const;

export const CURSOR_PERMISSION_DENY_SHELL = "Shell(*)";
export const CURSOR_PERMISSION_DENY_WRITE = "Write(*)";
export const CURSOR_PERMISSION_DENY_WEBFETCH = "WebFetch(*)";
export const CURSOR_PERMISSION_DENY_WEBSEARCH = "WebSearch(*)";
export const CURSOR_PERMISSION_DENY_MCP = "Mcp(*:*)";
export const CURSOR_PERMISSION_DENY_TASK = "Task(*)";

export interface CursorReviewerSealedHome {
  readonly homeAbs: string;
  readonly configAbs: string;
  readonly authDestAbs: string;
  readonly hostAuthAbs: string | null;
  readonly sealedConfigJson: string;
  /**
   * Writable host directory bind-mounted over `homeAbs/.cursor`.
   * Holds Cursor trust, sandbox-policy, and the per-launch cli-config copy.
   */
  readonly cursorStateAbs: string;
}

export interface CursorReviewerSandboxInput {
  readonly invocation: ProviderInvocation;
  readonly reviewerViewAbsPath: string;
  readonly outputDirAbs: string;
  readonly providerStateRoot: string;
  readonly parentEnv: NodeJS.ProcessEnv;
  readonly bubblewrapAvailable?: boolean;
  readonly cliProtocol?: "cursor" | "grok";
}

export interface CursorReviewerExecutableRuntime {
  readonly executableAbs: string;
  readonly exactBinarySufficient: boolean;
  readonly installRootAbs: string | null;
  readonly extraReadOnlyMounts: readonly ProviderSandboxMount[];
}

export interface SandboxedCursorCapabilityProof {
  readonly version: string | null;
  readonly authenticated: boolean;
  readonly targetCatalogPresent: boolean;
  readonly sealedConfigAccepted: boolean;
  readonly bubblewrapUsed: true;
  readonly hostHomeMounted: false;
  readonly hostCliConfigMounted: false;
  readonly projectConfigsMechanism: typeof CURSOR_REVIEWER_PROJECT_CONFIG_ISOLATION;
  readonly modelInference: "not_invoked";
  readonly exactBinarySufficient: boolean;
  readonly installRootAbs: string | null;
  readonly executableAbs: string;
}

/**
 * Fail closed when the OS sandbox substrate is missing. Cursor reviewer
 * must not run unsandboxed in development.
 */
export function assertCursorReviewerSandboxAvailable(
  available: boolean = isBubblewrapAvailable(),
): void {
  if (!available) {
    failBoundary(
      "orchestration_invariant_failed",
      "Cursor reviewer requires bubblewrap sandbox substrate; refusing unsandboxed reviewer",
    );
  }
}

function assertSafeAbsolutePath(value: string, label: string): string {
  if (value.includes("\0") || value.includes("..")) {
    failBoundary(
      "orchestration_invariant_failed",
      `${label} path is invalid`,
    );
  }
  if (!path.isAbsolute(value)) {
    failBoundary(
      "orchestration_invariant_failed",
      `${label} must be an absolute path`,
    );
  }
  return value;
}

/**
 * Host browser-login credential must be the exact expected file.
 * Never logs credential bytes. Symlinks, special files, and overly
 * permissive modes fail closed.
 */
export function validateHostCursorAuthFile(
  authAbs: string,
  expectedAbs: string,
): string | null {
  if (
    authAbs.includes("\0") ||
    expectedAbs.includes("\0") ||
    !path.isAbsolute(authAbs) ||
    !path.isAbsolute(expectedAbs)
  ) {
    return null;
  }
  if (path.normalize(authAbs) !== path.normalize(expectedAbs)) {
    return null;
  }
  let st: fs.Stats;
  try {
    st = fs.lstatSync(authAbs);
  } catch {
    return null;
  }
  if (st.isSymbolicLink() || !st.isFile()) {
    return null;
  }
  let real: string;
  try {
    real = fs.realpathSync(authAbs);
  } catch {
    return null;
  }
  if (real !== expectedAbs && path.normalize(real) !== path.normalize(expectedAbs)) {
    const expectedRoot = path.dirname(expectedAbs);
    let realRoot: string;
    try {
      realRoot = fs.realpathSync(expectedRoot);
    } catch {
      return null;
    }
    if (path.dirname(real) !== realRoot || path.basename(real) !== "auth.json") {
      return null;
    }
  }
  if (typeof process.geteuid === "function" && st.uid !== process.geteuid()) {
    return null;
  }
  const mode = st.mode & 0o777;
  if ((mode & 0o022) !== 0) {
    return null;
  }
  // Bearer credential: group/other read is forbidden.
  if ((mode & 0o044) !== 0) {
    return null;
  }
  try {
    accessSync(authAbs, constants.R_OK);
  } catch {
    return null;
  }
  return real;
}

export function expectedHostCursorAuthPath(
  parentEnv: NodeJS.ProcessEnv,
): string | null {
  const home = parentEnv.HOME?.trim() || os.homedir();
  if (home.length === 0 || !path.isAbsolute(home) || home.includes("\0")) {
    return null;
  }
  return path.join(home, ...HOST_CURSOR_AUTH_RELATIVE);
}

function hostCursorAuthPath(parentEnv: NodeJS.ProcessEnv): string | null {
  const expected = expectedHostCursorAuthPath(parentEnv);
  if (expected === null) {
    return null;
  }
  return validateHostCursorAuthFile(expected, expected);
}

export function cursorPermissionDenyRead(absPath: string): string {
  return `Read(${absPath})`;
}

export function buildCursorReviewerPermissionDeny(input: {
  readonly authDestAbs: string;
  readonly configAbs: string;
}): readonly string[] {
  return [
    CURSOR_PERMISSION_DENY_SHELL,
    CURSOR_PERMISSION_DENY_WRITE,
    CURSOR_PERMISSION_DENY_WEBFETCH,
    CURSOR_PERMISSION_DENY_WEBSEARCH,
    CURSOR_PERMISSION_DENY_MCP,
    CURSOR_PERMISSION_DENY_TASK,
    cursorPermissionDenyRead(input.authDestAbs),
    cursorPermissionDenyRead(input.configAbs),
  ];
}

/**
 * Exact sealed cli-config for installed Cursor 2026.08.25-3e8eec8.
 * Required documented fields: version, editor.vimMode, permissions.allow,
 * permissions.deny. approvalMode/sandbox are the supported confinement
 * knobs used by this CLI. `autoAcceptWebSearch` is omitted (not required
 * by the current schema and not independently proven as a deny).
 */
export function buildSealedCursorCliConfig(input: {
  readonly authDestAbs: string;
  readonly configAbs: string;
}): string {
  const deny = buildCursorReviewerPermissionDeny(input);
  return `${JSON.stringify({
    version: 1,
    editor: { vimMode: false },
    approvalMode: "allowlist",
    sandbox: { mode: "enabled" },
    permissions: {
      allow: [],
      deny,
    },
  })}\n`;
}

export function parseSealedCursorCliConfig(text: string): {
  readonly version: number;
  readonly editor: { readonly vimMode: boolean };
  readonly approvalMode: string;
  readonly sandbox: { readonly mode: string };
  readonly permissions: {
    readonly allow: readonly string[];
    readonly deny: readonly string[];
  };
} {
  const parsed: unknown = JSON.parse(text);
  if (parsed === null || typeof parsed !== "object") {
    failBoundary(
      "orchestration_invariant_failed",
      "sealed Cursor cli-config is not an object",
    );
  }
  const rec = parsed as Record<string, unknown>;
  if ("autoAcceptWebSearch" in rec) {
    failBoundary(
      "orchestration_invariant_failed",
      "sealed Cursor cli-config must not include autoAcceptWebSearch",
    );
  }
  const editor =
    rec.editor !== null && typeof rec.editor === "object"
      ? (rec.editor as Record<string, unknown>)
      : null;
  const sandbox =
    rec.sandbox !== null && typeof rec.sandbox === "object"
      ? (rec.sandbox as Record<string, unknown>)
      : null;
  const permissions =
    rec.permissions !== null && typeof rec.permissions === "object"
      ? (rec.permissions as Record<string, unknown>)
      : null;
  if (
    rec.version !== 1 ||
    editor === null ||
    editor.vimMode !== false ||
    rec.approvalMode !== "allowlist" ||
    sandbox === null ||
    sandbox.mode !== "enabled" ||
    permissions === null ||
    !Array.isArray(permissions.allow) ||
    !Array.isArray(permissions.deny)
  ) {
    failBoundary(
      "orchestration_invariant_failed",
      "sealed Cursor cli-config does not match the required schema",
    );
  }
  return {
    version: 1,
    editor: { vimMode: false },
    approvalMode: "allowlist",
    sandbox: { mode: "enabled" },
    permissions: {
      allow: permissions.allow.map((item) => String(item)),
      deny: permissions.deny.map((item) => String(item)),
    },
  };
}

/**
 * Minimal sealed Cursor HOME. Does not mount the real user HOME.
 * Host `~/.config/cursor/auth.json` is bind-mounted read-only only after
 * hardening validation. Host `~/.cursor/cli-config.json` is NOT copied.
 * Empty `{}` auth is never manufactured.
 */
export function ensureReviewerCursorHome(input: {
  readonly providerStateRoot: string;
  readonly parentEnv?: NodeJS.ProcessEnv;
}): CursorReviewerSealedHome {
  const homeAbs = ensureDirContained(input.providerStateRoot, [
    "reviewer-runtime",
    "cursor-home",
  ]);
  const cursorDir = ensureDirContained(input.providerStateRoot, [
    "reviewer-runtime",
    "cursor-home",
    ".cursor",
  ]);
  const configDir = ensureDirContained(input.providerStateRoot, [
    "reviewer-runtime",
    "cursor-home",
    ".config",
    "cursor",
  ]);
  const configAbs = path.join(cursorDir, "cli-config.json");
  const authDestAbs = path.join(configDir, "auth.json");
  // Writable store for Cursor's own `$HOME/.cursor` runtime files.
  // The sealed config is copied here on every launch. The CLI replaces that
  // copy with an atomic rename; binding the sealed inode read-only fails
  // that rename with EBUSY and the reviewer exits before it can review.
  const cursorStateAbs = ensureDirContained(input.providerStateRoot, [
    "reviewer-runtime",
    "cursor-dotdir-state",
  ]);
  const sealedConfigJson = buildSealedCursorCliConfig({
    authDestAbs,
    configAbs,
  });
  writeSealedReadonlyFile(configAbs, sealedConfigJson);
  const configCopyAbs = path.join(cursorStateAbs, "cli-config.json");
  try {
    fs.chmodSync(configCopyAbs, 0o600);
  } catch {
    // copy may not exist yet
  }
  fs.writeFileSync(configCopyAbs, sealedConfigJson, {
    encoding: "utf8",
    mode: 0o600,
  });
  const hostAuthAbs = hostCursorAuthPath(input.parentEnv ?? {});
  if (hostAuthAbs !== null) {
    // Bind-target inode only. HOME is later mounted read-only, so bwrap
    // cannot create dest. This is not a manufactured credential.
    writeSealedReadonlyFileIfAbsent(authDestAbs, "");
  } else {
    try {
      fs.unlinkSync(authDestAbs);
    } catch {
      // Absent dest is required when host auth is unproven.
    }
  }
  return {
    homeAbs,
    configAbs,
    authDestAbs,
    hostAuthAbs,
    sealedConfigJson,
    cursorStateAbs,
  };
}

function writeSealedReadonlyFile(abs: string, contents: string): void {
  try {
    if (fs.readFileSync(abs, "utf8") === contents) {
      return;
    }
  } catch {
    // write below
  }
  try {
    fs.chmodSync(abs, 0o600);
  } catch {
    // file may not exist yet
  }
  fs.writeFileSync(abs, contents, { encoding: "utf8", mode: 0o600 });
  fs.chmodSync(abs, 0o440);
}

function writeSealedReadonlyFileIfAbsent(abs: string, contents: string): void {
  try {
    fs.accessSync(abs, constants.F_OK);
    return;
  } catch {
    fs.writeFileSync(abs, contents, { encoding: "utf8", mode: 0o600 });
    fs.chmodSync(abs, 0o440);
  }
}

export function resolveProviderExecutablePath(executable: string): string {
  if (executable.includes("\0") || executable.includes("..")) {
    failBoundary(
      "orchestration_invariant_failed",
      "cursor reviewer executable path is invalid",
    );
  }
  if (executable.includes("/")) {
    try {
      accessSync(executable, constants.X_OK);
      return fs.realpathSync(executable);
    } catch {
      failBoundary(
        "orchestration_invariant_failed",
        "cursor reviewer executable is not executable",
      );
    }
  }
  const pathEnv = process.env.PATH ?? "";
  for (const dir of pathEnv.split(":")) {
    if (!dir) {
      continue;
    }
    const candidate = path.join(dir, executable);
    try {
      accessSync(candidate, constants.X_OK);
      return fs.realpathSync(candidate);
    } catch {
      // continue
    }
  }
  failBoundary(
    "orchestration_invariant_failed",
    "cursor reviewer executable is not resolvable for sandbox bind",
  );
}

const CURSOR_VERSIONED_INSTALL_PATTERN =
  /(?:^|\/)\.local\/share\/cursor-agent\/versions\/[0-9]{4}\.[0-9]{2}\.[0-9]{2}-[0-9a-f]+$/;

function isForbiddenBroadMountDir(dir: string): boolean {
  const home = os.homedir();
  const normalized = path.normalize(dir);
  if (normalized === home || normalized === path.join(home, ".local", "bin")) {
    return true;
  }
  if (normalized === path.join(home, ".local")) {
    return true;
  }
  return false;
}

function isProvenCursorVersionedInstallRoot(dirAbs: string): boolean {
  if (!CURSOR_VERSIONED_INSTALL_PATTERN.test(dirAbs)) {
    return false;
  }
  try {
    accessSync(path.join(dirAbs, "cursor-agent"), constants.X_OK);
    accessSync(path.join(dirAbs, "node"), constants.X_OK);
    accessSync(path.join(dirAbs, "index.js"), constants.R_OK);
    return true;
  } catch {
    return false;
  }
}

/**
 * Mount only the exact executable, or the proven Cursor versioned install
 * root that the launcher actually requires (`node` + `index.js` siblings).
 * Never mount ~/.local/bin, $HOME, or a generic parent merely because the
 * binary lives there.
 */
export function resolveCursorReviewerExecutableRuntime(
  executableAbs: string,
): CursorReviewerExecutableRuntime {
  const resolved = assertSafeAbsolutePath(
    executableAbs,
    "cursor reviewer executable",
  );
  const execDir = path.dirname(resolved);
  if (isProvenCursorVersionedInstallRoot(execDir)) {
    return {
      executableAbs: resolved,
      exactBinarySufficient: false,
      installRootAbs: execDir,
      extraReadOnlyMounts: [{ hostPath: execDir, readOnly: true }],
    };
  }
  if (isForbiddenBroadMountDir(execDir)) {
    return {
      executableAbs: resolved,
      exactBinarySufficient: true,
      installRootAbs: null,
      extraReadOnlyMounts: [],
    };
  }
  return {
    executableAbs: resolved,
    exactBinarySufficient: true,
    installRootAbs: null,
    extraReadOnlyMounts: [],
  };
}

/**
 * Exact mount plan used by Cursor reviewer. Tests must wrap with this plan,
 * not a reconstructed approximation.
 */
export function buildCursorReviewerSandboxPlan(input: {
  readonly reviewerViewAbsPath: string;
  readonly outputDirAbs: string;
  readonly sealed: CursorReviewerSealedHome;
  readonly executableAbs: string;
}): ProviderSandboxPlan {
  const runtime = resolveCursorReviewerExecutableRuntime(input.executableAbs);
  const readOnlyMounts: ProviderSandboxMount[] = [
    { hostPath: input.reviewerViewAbsPath, readOnly: true },
    { hostPath: input.sealed.homeAbs, readOnly: true },
    { hostPath: runtime.executableAbs, readOnly: true },
    ...runtime.extraReadOnlyMounts,
  ];
  if (input.sealed.hostAuthAbs !== null) {
    readOnlyMounts.push({
      hostPath: input.sealed.hostAuthAbs,
      destPath: input.sealed.authDestAbs,
      readOnly: true,
    });
  }
  return {
    role: "reviewer",
    readWriteMounts: [
      { hostPath: input.outputDirAbs },
      {
        hostPath: input.sealed.cursorStateAbs,
        destPath: path.join(input.sealed.homeAbs, ".cursor"),
      },
    ],
    readOnlyMounts,
    extraArgs: [
      "--setenv",
      "HOME",
      input.sealed.homeAbs,
      "--setenv",
      "TMPDIR",
      "/tmp",
      "--setenv",
      "NODE_COMPILE_CACHE",
      "/tmp/cursor-compile-cache",
    ],
  };
}

function cursorReviewerChildEnv(
  invocation: ProviderInvocation,
  sealedHomeAbs: string,
  executableAbs: string,
): NodeJS.ProcessEnv {
  const env: NodeJS.ProcessEnv = { ...invocation.env };
  env.HOME = sealedHomeAbs;
  env.TMPDIR = "/tmp";
  env.NODE_COMPILE_CACHE = "/tmp/cursor-compile-cache";
  env.PATH = `/usr/bin:/bin:${path.dirname(executableAbs)}`;
  delete env.XDG_CONFIG_HOME;
  delete env.XDG_CACHE_HOME;
  delete env.XDG_DATA_HOME;
  delete env.XDG_RUNTIME_DIR;
  delete env.CODEX_HOME;
  delete env.CODEX_API_KEY;
  delete env.OPENAI_API_KEY;
  delete env.CURSOR_API_KEY;
  delete env.ANTHROPIC_API_KEY;
  delete env.CLAUDE_CODE_OAUTH_TOKEN;
  delete env.CLAUDE_CONFIG_DIR;
  return env;
}

/**
 * Wrap a Cursor reviewer invocation with the reviewer-specific OS sandbox.
 * Always required (development is not a special unsandboxed case).
 */
export function wrapCursorReviewerInvocation(
  input: CursorReviewerSandboxInput,
): ProviderInvocation {
  assertCursorReviewerSandboxAvailable(input.bubblewrapAvailable);
  const executableAbs = resolveProviderExecutablePath(
    input.invocation.executable,
  );
  if (input.cliProtocol === "grok") {
    return wrapGrokReviewerInvocation(input, executableAbs);
  }
  const sealed = ensureReviewerCursorHome({
    providerStateRoot: input.providerStateRoot,
    parentEnv: input.parentEnv,
  });
  const plan = buildCursorReviewerSandboxPlan({
    reviewerViewAbsPath: input.reviewerViewAbsPath,
    outputDirAbs: input.outputDirAbs,
    sealed,
    executableAbs,
  });
  const invocation: ProviderInvocation = {
    ...input.invocation,
    executable: executableAbs,
    cwd: input.reviewerViewAbsPath,
    env: cursorReviewerChildEnv(
      input.invocation,
      sealed.homeAbs,
      executableAbs,
    ),
  };
  return wrapProviderInvocationForSandbox(invocation, {
    env: input.parentEnv,
    plan,
    requirement: "always",
    ...(input.bubblewrapAvailable !== undefined
      ? { bubblewrapAvailable: input.bubblewrapAvailable }
      : {}),
  });
}

function wrapGrokReviewerInvocation(input: CursorReviewerSandboxInput, executableAbs: string): ProviderInvocation {
  const hostHome = input.parentEnv.HOME?.trim() || os.homedir();
  const hostAuth = path.join(hostHome, ".grok", "auth.json");
  if (validateHostCursorAuthFile(hostAuth, hostAuth) === null) {
    failBoundary("orchestration_invariant_failed", "Grok reviewer authentication file is unavailable or unsafe");
  }
  const home = ensureDirContained(input.providerStateRoot, ["reviewer-runtime", "grok-home"]);
  const state = ensureDirContained(input.providerStateRoot, ["reviewer-runtime", "grok-state", randomUUID()]);
  const dotDir = ensureDirContained(input.providerStateRoot, ["reviewer-runtime", "grok-home", ".grok"]);
  const authDest = path.join(dotDir, "auth.json");
  const stateAuthDest = path.join(state, "auth.json");
  writeSealedReadonlyFileIfAbsent(stateAuthDest, "");
  const invocation: ProviderInvocation = {
    ...input.invocation, executable: executableAbs, cwd: input.reviewerViewAbsPath,
    args: input.invocation.args.includes("--single") ? [
      "--deny", `Read(${home}/**)`, "--deny", `Grep(${home}/**)`,
      "--deny", "Read(/proc/**)", "--deny", "Grep(/proc/**)",
      "--deny", "Read(/dev/**)", "--deny", "Grep(/dev/**)",
      ...input.invocation.args,
    ] : input.invocation.args,
    env: { ...cursorReviewerChildEnv(input.invocation, home, executableAbs), GROK_HOME: dotDir },
  };
  const plan: ProviderSandboxPlan = {
    role: "reviewer",
    readOnlyMounts: [
      { hostPath: input.reviewerViewAbsPath, readOnly: true },
      { hostPath: home, readOnly: true },
      { hostPath: executableAbs, readOnly: true },
    ],
    readWriteMounts: [{ hostPath: input.outputDirAbs }, { hostPath: state, destPath: dotDir }],
    extraArgs: ["--ro-bind", hostAuth, authDest, "--setenv", "HOME", home,
      "--setenv", "GROK_HOME", dotDir, "--setenv", "TMPDIR", "/tmp"],
  };
  return wrapProviderInvocationForSandbox(invocation, { env: input.parentEnv, plan, requirement: "always",
    ...(input.bubblewrapAvailable !== undefined ? { bubblewrapAvailable: input.bubblewrapAvailable } : {}) });
}

export function cursorReviewerSandboxArgvPreview(
  input: CursorReviewerSandboxInput,
): { executable: string; args: string[] } {
  const wrapped = wrapCursorReviewerInvocation(input);
  if (wrapped.executable !== BUBBLEWRAP_EXECUTABLE) {
    failBoundary(
      "orchestration_invariant_failed",
      "Cursor reviewer sandbox wrap did not select bubblewrap",
    );
  }
  return { executable: wrapped.executable, args: [...wrapped.args] };
}

function boundedProbeText(text: string): string {
  if (text.length <= 32 * 1024) {
    return text;
  }
  return text.slice(0, 32 * 1024);
}

function parseAuthenticatedFromStatusOutput(text: string): boolean {
  const trimmed = text.trim();
  if (trimmed.startsWith("{")) {
    try {
      const parsed: unknown = JSON.parse(trimmed);
      if (
        parsed !== null &&
        typeof parsed === "object" &&
        "isAuthenticated" in parsed
      ) {
        return (parsed as { isAuthenticated: unknown }).isAuthenticated === true;
      }
    } catch {
      // fall through to text
    }
  }
  return /\blogged in\b/i.test(text) && !/\bnot logged\b/i.test(text);
}

function parseVersionFromOutput(text: string): string | null {
  const match = /\b(20\d{2}\.\d{2}\.\d{2}-[0-9a-f]+)\b/.exec(text);
  return match?.[1] ?? (text.trim().length > 0 ? text.trim().split(/\s+/)[0]! : null);
}

function runSandboxedCursorArgv(input: {
  readonly executable: string;
  readonly args: readonly string[];
  readonly reviewerViewAbsPath: string;
  readonly outputDirAbs: string;
  readonly providerStateRoot: string;
  readonly parentEnv: NodeJS.ProcessEnv;
  readonly bubblewrapAvailable?: boolean;
  readonly cliProtocol?: "cursor" | "grok";
}): { status: number | null; stdout: string; stderr: string } {
  const wrapped = wrapCursorReviewerInvocation({
    invocation: {
      backend: "cursor",
      executable: input.executable,
      args: [...input.args],
      cwd: input.reviewerViewAbsPath,
      env: {
        PATH: input.parentEnv.PATH,
        HOME: input.parentEnv.HOME,
      },
    },
    reviewerViewAbsPath: input.reviewerViewAbsPath,
    outputDirAbs: input.outputDirAbs,
    providerStateRoot: input.providerStateRoot,
    parentEnv: input.parentEnv,
    ...(input.cliProtocol ? { cliProtocol: input.cliProtocol } : {}),
    ...(input.bubblewrapAvailable !== undefined
      ? { bubblewrapAvailable: input.bubblewrapAvailable }
      : {}),
  });
  const result = spawnSync(wrapped.executable, wrapped.args, {
    cwd: wrapped.cwd,
    env: wrapped.env,
    encoding: "utf8",
    timeout: CAPABILITY_PROBE_TIMEOUT_MS,
    maxBuffer: CAPABILITY_PROBE_MAX_BUFFER,
    shell: false,
  });
  return {
    status: result.status,
    stdout: boundedProbeText(result.stdout ?? ""),
    stderr: boundedProbeText(result.stderr ?? ""),
  };
}

/**
 * No-inference Cursor capability proof inside the exact reviewer sandbox.
 * Never sends a model prompt. Redacts account identity from returned fields.
 */
export function probeSandboxedCursorReviewerCapability(input: {
  readonly executable: string;
  readonly reviewerViewAbsPath: string;
  readonly outputDirAbs: string;
  readonly providerStateRoot: string;
  readonly parentEnv: NodeJS.ProcessEnv;
  readonly requiredCatalogId?: string;
  readonly bubblewrapAvailable?: boolean;
  readonly cliProtocol?: "cursor" | "grok";
}): SandboxedCursorCapabilityProof {
  assertCursorReviewerSandboxAvailable(input.bubblewrapAvailable);
  const executableAbs = resolveProviderExecutablePath(input.executable);
  const runtime = resolveCursorReviewerExecutableRuntime(executableAbs);
  const sealedBefore = ensureReviewerCursorHome({
    providerStateRoot: input.providerStateRoot,
    parentEnv: input.parentEnv,
  });
  const configBefore = fs.readFileSync(sealedBefore.configAbs, "utf8");
  const versionRun = runSandboxedCursorArgv({
    ...input,
    executable: executableAbs,
    args: ["--version"],
  });
  const statusRun = runSandboxedCursorArgv({
    ...input,
    executable: executableAbs,
    args: input.cliProtocol === "grok" ? ["models"] : ["status", "--format", "json"],
  });
  const modelsRun = runSandboxedCursorArgv({
    ...input,
    executable: executableAbs,
    args: ["models"],
  });
  const configAfter = fs.readFileSync(sealedBefore.configAbs, "utf8");
  const catalogId = input.requiredCatalogId ?? "cursor-grok-4.6-high";
  const modelsText = `${modelsRun.stdout}\n${modelsRun.stderr}`;
  const authenticated = parseAuthenticatedFromStatusOutput(
    `${statusRun.stdout}\n${statusRun.stderr}`,
  );
  return {
    version: parseVersionFromOutput(
      `${versionRun.stdout}\n${versionRun.stderr}`,
    ),
    authenticated,
    targetCatalogPresent: modelsText.includes(catalogId),
    sealedConfigAccepted: configAfter === configBefore,
    bubblewrapUsed: true,
    hostHomeMounted: false,
    hostCliConfigMounted: false,
    projectConfigsMechanism: CURSOR_REVIEWER_PROJECT_CONFIG_ISOLATION,
    modelInference: "not_invoked",
    exactBinarySufficient: runtime.exactBinarySufficient,
    installRootAbs: runtime.installRootAbs,
    executableAbs,
  };
}

export function assertSandboxedCursorReviewerReady(
  proof: SandboxedCursorCapabilityProof,
  requiredCatalogId = "cursor-grok-4.6-high",
): void {
  if (!proof.authenticated) {
    failBoundary(
      "orchestration_invariant_failed",
      "sandboxed Cursor reviewer is unauthenticated; refusing capability",
    );
  }
  if (!proof.targetCatalogPresent) {
    failBoundary(
      "orchestration_invariant_failed",
      `sandboxed Cursor catalog does not prove ${requiredCatalogId}`,
    );
  }
  if (!proof.sealedConfigAccepted) {
    failBoundary(
      "orchestration_invariant_failed",
      "sandboxed Cursor mutated sealed cli-config (self-repair is forbidden)",
    );
  }
}

export function cursorHelpDocumentsDisableProjectConfigs(
  helpText: string,
): boolean {
  return /--disable-project-configs\b/.test(helpText);
}
