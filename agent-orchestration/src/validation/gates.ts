/**
 * Deterministic required-gate selection for TA009 / TA027.
 *
 * Authority: `.agent/policies/testing.md` selection mechanism + repository-owned
 * trusted validation command authority (family gates + sparse taskNamedCommands).
 * Executor self-reported command lists are NEVER sufficient authority for the
 * complete required gate set.
 *
 * Unsupported required command identities fail closed — they are never silently
 * dropped. The catalog may contain known fixed gates, but cannot pretend those
 * six entries are the complete repository policy.
 *
 * TA027: backend Rust path family selects scope-appropriate Cargo gates against
 * the nested `backend/Cargo.toml` workspace via `--manifest-path` (no shell `cd`).
 *
 * Ordinary web checks are fixed command identities (typecheck, unit, build,
 * browser). Relevant ones are selected from changed paths only when the
 * campaign froze ordinary-checks verification authority. That same authority
 * selects the orchestrator unit suite for orchestrator paths. Legacy
 * campaigns keep typecheck-only orchestrator selection and no web path
 * family. No script-name parameter and no shell.
 */

import fs from "node:fs";
import path from "node:path";
import { failBoundary } from "../storage/errors.js";
import { isInsideRoot } from "../storage/safe-path.js";
import {
  LEWO_BACKEND_RUST_FAMILY_COMMANDS,
  parseCargoCommandIdentity,
} from "./cargo-grammar.js";
import { isSafeRepoRelativePath } from "./gates-path.js";
import { isOrdinaryChecksVerificationAuthority } from "../plan/verification-authority.js";

export { isSafeRepoRelativePath } from "./gates-path.js";

export interface ValidationGate {
  /** Stable identity for evidence (not a filesystem path). */
  id: string;
  /** Exact argv (no shell). First element is the executable basename/path from Worker PATH. */
  argv: readonly string[];
  /** Human-readable command identity recorded in evidence/reports. */
  commandIdentity: string;
  required: true;
  selectionReason: string;
  /** Exact repository-relative output paths this trusted gate may change. */
  allowedMutationPaths?: readonly string[];
}

export interface UnresolvedRequiredGate {
  commandIdentity: string;
  reason: "unsupported_command_grammar";
  notes: string;
}

export interface GateSelectionInput {
  /**
   * Proven configured repositoryKey from Validation Worker authority.
   * Required — never defaulted to `"lewo"`. LEWO backend family gates are
   * selected only when this exact key is `"lewo"`.
   */
  repositoryKey: string;
  /** Paths observed from trusted live Git porcelain against the owned worktree. */
  changedPaths: readonly string[];
  /**
   * Trusted task-named / checkpoint / quickstart command identity strings from
   * orchestration/task context (not agent-authored).
   */
  taskNamedCommands: readonly string[];
  /**
   * Campaign-frozen verification authority. Omit for legacy campaigns.
   * Ordinary-checks authority selects web path gates and the orchestrator
   * unit suite. Any other string fails closed.
   */
  verificationAuthority?: string | undefined;
  /** When true, skip git diff --check (documentation-only / empty textual diff). */
  documentationOnly?: boolean | undefined;
}

export interface GateSelectionResult {
  gates: ValidationGate[];
  unresolvedRequired: readonly UnresolvedRequiredGate[];
}

/** Fixed ordinary web checks. Tokens are argv; none is a shell string. */
export const WEB_TYPECHECK_COMMAND = "npm --prefix web run typecheck";
export const WEB_UNIT_COMMAND = "npm --prefix web run test:unit";
export const WEB_BUILD_COMMAND = "npm --prefix web run build";
export const WEB_BROWSER_COMMAND = "npm --prefix web run test:e2e";
const FIREBASE_TAB_SESSION_SPEC = "tests/e2e/firebase-tab-session.spec.ts";
const WEB_FIREBASE_SESSION_ARGV = [
  "npm", "--prefix", "web", "run", "test:e2e", "--", FIREBASE_TAB_SESSION_SPEC,
  "--project=chromium", "--project=firefox",
] as const;
export const WEB_FIREBASE_SESSION_COMMAND = WEB_FIREBASE_SESSION_ARGV.join(" ");
export const QUICKSTART_RUN_COMMAND = "bash deploy/scripts/verify-quickstart-filters.sh --run";

const WEB_COMMANDS_IN_ORDER = [
  WEB_TYPECHECK_COMMAND,
  WEB_UNIT_COMMAND,
  WEB_BUILD_COMMAND,
  WEB_BROWSER_COMMAND,
] as const;

/** Closed catalog of well-known deterministic gates. */
const GATE_CATALOG: Readonly<
  Record<
    string,
    {
      id: string;
      argv: readonly string[];
      selectionReason: string;
      allowedMutationPaths?: readonly string[];
    }
  >
> = {
  "git diff --check": {
    id: "git-diff-check",
    argv: ["git", "diff", "--check"],
    selectionReason: "RV-TEST-005 minimum repository hygiene gate",
  },
  "python3 scripts/verify-agent-policies.py": {
    id: "verify-agent-policies",
    argv: ["python3", "scripts/verify-agent-policies.py"],
    selectionReason: "policy package family gate (testing.md)",
  },
  "python3 -m unittest scripts.tests.test_verify_agent_policies": {
    id: "unittest-verify-agent-policies",
    argv: [
      "python3",
      "-m",
      "unittest",
      "scripts.tests.test_verify_agent_policies",
    ],
    selectionReason: "policy package family gate (testing.md)",
  },
  "npm --prefix agent-orchestration run typecheck": {
    id: "ao-typecheck",
    argv: ["npm", "--prefix", "agent-orchestration", "run", "typecheck"],
    selectionReason: "agent-orchestration TypeScript family gate",
  },
  "npm --prefix agent-orchestration run test:unit": {
    id: "ao-test-unit",
    argv: ["npm", "--prefix", "agent-orchestration", "run", "test:unit"],
    selectionReason: "agent-orchestration unit family gate",
  },
  [WEB_TYPECHECK_COMMAND]: {
    id: "web-typecheck",
    argv: ["npm", "--prefix", "web", "run", "typecheck"],
    selectionReason: "fixed ordinary web typecheck",
  },
  [WEB_UNIT_COMMAND]: {
    id: "web-test-unit",
    argv: ["npm", "--prefix", "web", "run", "test:unit"],
    selectionReason: "fixed ordinary web unit",
  },
  [WEB_BUILD_COMMAND]: {
    id: "web-build",
    argv: ["npm", "--prefix", "web", "run", "build"],
    selectionReason: "fixed ordinary web build",
  },
  [WEB_BROWSER_COMMAND]: {
    id: "web-browser",
    argv: ["npm", "--prefix", "web", "run", "test:e2e"],
    selectionReason: "fixed ordinary web browser",
  },
  [WEB_FIREBASE_SESSION_COMMAND]: {
    id: "web-browser-firebase-session",
    argv: WEB_FIREBASE_SESSION_ARGV,
    selectionReason: "Firebase tab-session regression in Chromium and Firefox",
  },
  "bash scripts/contracts/verify-generated.sh": {
    id: "contracts-verify-generated",
    argv: ["bash", "scripts/contracts/verify-generated.sh"],
    selectionReason: "TypeSpec/contracts family gate (testing.md)",
  },
  [QUICKSTART_RUN_COMMAND]: {
    id: "quickstart-run",
    argv: ["bash", "deploy/scripts/verify-quickstart-filters.sh", "--run"],
    selectionReason: "Quickstart filter discovery and integration tests with Docker",
  },
  "docker compose build app": {
    id: "docker-compose-build-app",
    argv: ["docker", "compose", "build", "app"],
    selectionReason: "T297 immutable non-root application image build",
  },
  "bash deploy/scripts/record-image-digest.sh": {
    id: "record-image-digest",
    argv: ["bash", "deploy/scripts/record-image-digest.sh"],
    selectionReason: "T297 immutable image digest recording",
    allowedMutationPaths: ["artifacts/security/image-digest.txt"],
  },
  "bash deploy/scripts/smoke-local.sh --up": {
    id: "smoke-local-up",
    argv: ["bash", "deploy/scripts/smoke-local.sh", "--up"],
    selectionReason: "T297 local Compose smoke validation",
  },
};

/**
 * Safe deterministic command grammars beyond the fixed catalog.
 * Shell metacharacters and absolute paths are rejected.
 */
const SAFE_PYTHON_SCRIPT =
  /^python3 (scripts\/[A-Za-z0-9._/-]+\.py)((?: --[A-Za-z0-9][A-Za-z0-9_-]*)*)$/;
const SAFE_PYTHON_UNITTEST =
  /^python3 -m unittest ([A-Za-z0-9._]+)$/;
const SAFE_NPM_PREFIX_RUN =
  /^npm --prefix ([A-Za-z0-9._-]+) run ([A-Za-z0-9:_-]+)$/;
const SAFE_BASH_SCRIPT =
  /^bash (scripts\/[A-Za-z0-9._/-]+\.sh)$/;
const SAFE_GIT_DIFF_CHECK = /^git diff --check$/;

function resolveCommandIdentity(commandIdentity: string):
  | { kind: "resolved"; gate: Omit<ValidationGate, "required"> }
  | { kind: "unresolved"; unresolved: UnresolvedRequiredGate } {
  const trimmed = commandIdentity.trim();
  if (trimmed.length === 0 || trimmed.length > 4_096) {
    return {
      kind: "unresolved",
      unresolved: {
        commandIdentity: trimmed.slice(0, 4_096),
        reason: "unsupported_command_grammar",
        notes: "empty or oversized required command identity",
      },
    };
  }
  if (
    /[;&|`$<>\\\n\r\0]/.test(trimmed) ||
    trimmed.includes("&&") ||
    trimmed.includes("||")
  ) {
    return {
      kind: "unresolved",
      unresolved: {
        commandIdentity: trimmed,
        reason: "unsupported_command_grammar",
        notes: "required command contains forbidden shell metacharacters",
      },
    };
  }

  const catalog = GATE_CATALOG[trimmed];
  if (catalog !== undefined) {
    return {
      kind: "resolved",
      gate: {
        id: catalog.id,
        argv: catalog.argv,
        commandIdentity: trimmed,
        selectionReason: catalog.selectionReason,
        ...(catalog.allowedMutationPaths !== undefined
          ? { allowedMutationPaths: catalog.allowedMutationPaths }
          : {}),
      },
    };
  }

  let match: RegExpMatchArray | null;

  if (SAFE_GIT_DIFF_CHECK.test(trimmed)) {
    return {
      kind: "resolved",
      gate: {
        id: "git-diff-check",
        argv: ["git", "diff", "--check"],
        commandIdentity: trimmed,
        selectionReason: "RV-TEST-005 minimum repository hygiene gate",
      },
    };
  }

  match = trimmed.match(SAFE_PYTHON_SCRIPT);
  if (match) {
    const script = match[1]!;
    if (!isSafeRepoRelativePath(script, { requireScriptsPrefix: true })) {
      return unresolvedGrammar(trimmed, "python script path is unsafe");
    }
    const flags = (match[2] ?? "").trim();
    const argv = ["python3", script, ...tokenizeFlags(flags)];
    return {
      kind: "resolved",
      gate: {
        id: `python3:${script}${flags}`,
        argv,
        commandIdentity: trimmed,
        selectionReason: "trusted python3 script grammar (testing.md family)",
      },
    };
  }

  match = trimmed.match(SAFE_PYTHON_UNITTEST);
  if (match) {
    const mod = match[1]!;
    return {
      kind: "resolved",
      gate: {
        id: `unittest:${mod}`,
        argv: ["python3", "-m", "unittest", mod],
        commandIdentity: trimmed,
        selectionReason: "trusted python3 -m unittest grammar",
      },
    };
  }

  match = trimmed.match(SAFE_NPM_PREFIX_RUN);
  if (match) {
    const prefix = match[1]!;
    const script = match[2]!;
    if (!isSafeRepoRelativePath(prefix, { singleSegment: true })) {
      return unresolvedGrammar(trimmed, "npm --prefix path is unsafe");
    }
    return {
      kind: "resolved",
      gate: {
        id: `npm:${prefix}:${script}`,
        argv: ["npm", "--prefix", prefix, "run", script],
        commandIdentity: trimmed,
        selectionReason: "trusted npm --prefix run grammar",
      },
    };
  }

  match = trimmed.match(SAFE_BASH_SCRIPT);
  if (match) {
    const script = match[1]!;
    if (!isSafeRepoRelativePath(script, { requireScriptsPrefix: true })) {
      return unresolvedGrammar(trimmed, "bash script path is unsafe");
    }
    return {
      kind: "resolved",
      gate: {
        id: `bash:${script}`,
        argv: ["bash", script],
        commandIdentity: trimmed,
        selectionReason: "trusted bash scripts/* grammar",
      },
    };
  }

  if (trimmed.startsWith("cargo ")) {
    const cargo = parseCargoCommandIdentity(trimmed);
    if (cargo.kind === "resolved") {
      return {
        kind: "resolved",
        gate: {
          id: cargo.gate.id,
          argv: cargo.gate.argv,
          commandIdentity: cargo.gate.commandIdentity,
          selectionReason: cargo.gate.selectionReason,
        },
      };
    }
    return unresolvedGrammar(trimmed, cargo.notes);
  }

  return {
    kind: "unresolved",
    unresolved: {
      commandIdentity: trimmed,
      reason: "unsupported_command_grammar",
      notes:
        "required trusted command is not supported by validation resolver",
    },
  };
}

function tokenizeFlags(flags: string): string[] {
  if (flags.trim().length === 0) {
    return [];
  }
  return flags.trim().split(/\s+/);
}

function unresolvedGrammar(
  commandIdentity: string,
  notes: string,
): { kind: "unresolved"; unresolved: UnresolvedRequiredGate } {
  return {
    kind: "unresolved",
    unresolved: {
      commandIdentity,
      reason: "unsupported_command_grammar",
      notes,
    },
  };
}

/**
 * Prove gate argv repo-relative paths stay under the exact owned worktree.
 * Does not follow a symlink escape of the worktree for executable scripts.
 */
export function assertGatePathsContainedInWorktree(input: {
  gate: ValidationGate;
  worktreeAbs: string;
}): void {
  const worktreeReal = realpathOrFail(
    input.worktreeAbs,
    "owned worktree unavailable for gate path containment",
  );
  const argv = input.gate.argv;
  const relativeCandidates: string[] = [];

  if (argv[0] === "python3" && typeof argv[1] === "string" && argv[1] !== "-m") {
    relativeCandidates.push(argv[1]);
  }
  if (argv[0] === "bash" && typeof argv[1] === "string") {
    relativeCandidates.push(argv[1]);
  }
  if (
    argv[0] === "npm" &&
    argv[1] === "--prefix" &&
    typeof argv[2] === "string"
  ) {
    relativeCandidates.push(argv[2]);
  }
  // TA027: cargo --manifest-path <repo-relative>
  for (let i = 0; i < argv.length; i += 1) {
    const tok = argv[i];
    if (tok === "--manifest-path" && typeof argv[i + 1] === "string") {
      relativeCandidates.push(argv[i + 1]!);
    } else if (typeof tok === "string" && tok.startsWith("--manifest-path=")) {
      relativeCandidates.push(tok.slice("--manifest-path=".length));
    }
  }

  for (const relative of relativeCandidates) {
    if (!isSafeRepoRelativePath(relative)) {
      failBoundary(
        "orchestration_invariant_failed",
        `validation gate ${input.gate.id} path escapes worktree grammar`,
      );
    }
    const joined = path.resolve(worktreeReal, ...relative.split("/"));
    if (!isInsideRoot(joined, worktreeReal)) {
      failBoundary(
        "orchestration_invariant_failed",
        `validation gate ${input.gate.id} path escapes owned worktree`,
      );
    }
    // Walk existing ancestors; reject symlink escape of the worktree.
    let cursor = worktreeReal;
    const segments = relative.replace(/\\/g, "/").split("/");
    for (const segment of segments) {
      const next = path.join(cursor, segment);
      let st: fs.Stats;
      try {
        st = fs.lstatSync(next);
      } catch {
        // Leaf/intermediate may not exist yet for prefixes; stop walking.
        break;
      }
      if (st.isSymbolicLink()) {
        let targetReal: string;
        try {
          targetReal = fs.realpathSync(next);
        } catch {
          failBoundary(
            "orchestration_invariant_failed",
            `validation gate ${input.gate.id} symlink target unavailable`,
          );
        }
        if (!isInsideRoot(targetReal, worktreeReal)) {
          failBoundary(
            "orchestration_invariant_failed",
            `validation gate ${input.gate.id} symlink escapes owned worktree`,
          );
        }
        cursor = targetReal;
      } else {
        cursor = next;
      }
    }
  }
}

function realpathOrFail(absPath: string, message: string): string {
  try {
    return fs.realpathSync(absPath);
  } catch {
    failBoundary("orchestration_invariant_failed", message);
  }
}

/**
 * Select the required deterministic gate set.
 *
 * Union of:
 * 1. task-named / checkpoint / quickstart commands (resolved or unresolved)
 * 2. family gates implied by edited artifact paths (live Git)
 * 3. git diff --check unless documentation-only / no textual change
 *
 * Unsupported required identities are returned in `unresolvedRequired` and
 * MUST prevent a `passed` classification.
 */
export function selectRequiredGates(
  input: GateSelectionInput,
): GateSelectionResult {
  const byId = new Map<string, ValidationGate>();
  const unresolved: UnresolvedRequiredGate[] = [];
  const unresolvedSeen = new Set<string>();

  const addIdentity = (
    commandIdentity: string,
    options?: {
      ignoreUnresolved?: boolean;
      selectionReason?: string;
    },
  ): void => {
    const resolved = resolveCommandIdentity(commandIdentity);
    if (resolved.kind === "unresolved") {
      if (options?.ignoreUnresolved === true) {
        return;
      }
      if (!unresolvedSeen.has(resolved.unresolved.commandIdentity)) {
        unresolvedSeen.add(resolved.unresolved.commandIdentity);
        unresolved.push(resolved.unresolved);
      }
      return;
    }
    if (byId.has(resolved.gate.id)) {
      return;
    }
    byId.set(resolved.gate.id, {
      ...resolved.gate,
      required: true,
      ...(options?.selectionReason !== undefined
        ? { selectionReason: options.selectionReason }
        : {}),
    });
  };

  if (
    input.verificationAuthority !== undefined &&
    !isOrdinaryChecksVerificationAuthority(input.verificationAuthority)
  ) {
    failBoundary(
      "orchestration_invariant_failed",
      "unsupported verification authority",
    );
  }
  const ordinaryChecks = isOrdinaryChecksVerificationAuthority(
    input.verificationAuthority,
  );

  for (const named of input.taskNamedCommands) {
    // Task-named / checkpoint / quickstart commands are authoritative required
    // identities — unsupported ones fail closed.
    addIdentity(named, {
      selectionReason:
        "trusted taskNamedCommands / sparse task validation authority (TA027)",
    });
  }

  const paths = input.changedPaths.map((p) => p.replace(/\\/g, "/"));
  const touchesAgentPolicy = paths.some(
    (p) =>
      p === ".agent" ||
      p.startsWith(".agent/") ||
      p === "scripts/verify-agent-policies.py" ||
      p.startsWith("scripts/tests/test_verify_agent_policies"),
  );
  if (touchesAgentPolicy) {
    addIdentity("python3 scripts/verify-agent-policies.py");
  }

  const touchesAgentOrchestration = paths.some(
    (p) =>
      p === "agent-orchestration" || p.startsWith("agent-orchestration/"),
  );
  if (touchesAgentOrchestration) {
    addIdentity("npm --prefix agent-orchestration run typecheck");
    if (ordinaryChecks) {
      addIdentity("npm --prefix agent-orchestration run test:unit", {
        selectionReason:
          "agent-orchestration unit family gate for orchestrator changes",
      });
    }
  }

  // LEWO web package identities are repository-bound, same as backend Cargo.
  // A foreign repositoryKey must not gain these npm scripts from a web/ path.
  // Legacy campaigns do not gain the path family at all.
  if (ordinaryChecks && input.repositoryKey === "lewo") {
    const firebaseSessionSpec = `web/${FIREBASE_TAB_SESSION_SPEC}`;
    const focusedFirebaseSession = input.taskNamedCommands.includes(WEB_FIREBASE_SESSION_COMMAND) &&
      paths.includes(firebaseSessionSpec) && paths.filter(isWebBrowserPath).every((p) =>
        p === firebaseSessionSpec || p === "web/playwright.config.ts",
      );
    for (const webCommand of relevantWebCommandIdentities(paths)) {
      if (webCommand === WEB_BROWSER_COMMAND && focusedFirebaseSession) continue;
      addIdentity(webCommand, {
        selectionReason: "LEWO web path-family gate (fixed ordinary web check)",
      });
    }
  }

  const touchesContracts = paths.some(
    (p) =>
      p.startsWith("contracts/") ||
      p.includes("typespec") ||
      p.startsWith("scripts/contracts/"),
  );
  if (touchesContracts) {
    addIdentity("bash scripts/contracts/verify-generated.sh");
  }

  // LEWO nested backend family is repository-bound. Never infer "lewo" from
  // directory shape; never select backend/Cargo.toml gates for foreign repos.
  if (
    input.repositoryKey === "lewo" &&
    touchesLewoBackendRustFamily(paths)
  ) {
    for (const rustCommand of LEWO_BACKEND_RUST_FAMILY_COMMANDS) {
      addIdentity(rustCommand, {
        selectionReason:
          "TA027 LEWO backend Rust path-family gate (nested backend/Cargo.toml)",
      });
    }
  }

  const hasTextualChange = paths.length > 0;
  if (input.documentationOnly !== true) {
    if (hasTextualChange || byId.size === 0) {
      addIdentity("git diff --check");
    }
  }

  // Deterministic order: catalog keys first, then remaining by id.
  const ordered: ValidationGate[] = [];
  const seen = new Set<string>();
  for (const commandIdentity of Object.keys(GATE_CATALOG)) {
    const entry = GATE_CATALOG[commandIdentity]!;
    const selected = byId.get(entry.id);
    if (selected !== undefined) {
      ordered.push(selected);
      seen.add(entry.id);
    }
  }
  const rest = [...byId.values()]
    .filter((g) => !seen.has(g.id))
    .sort((a, b) => (a.id < b.id ? -1 : a.id > b.id ? 1 : 0));
  ordered.push(...rest);

  if (ordered.length === 0 && unresolved.length === 0) {
    addIdentity("git diff --check");
    const fallback = byId.get("git-diff-check");
    if (fallback !== undefined) {
      return { gates: [fallback], unresolvedRequired: [] };
    }
  }

  return { gates: ordered, unresolvedRequired: unresolved };
}

function isWebTreePath(repoPath: string): boolean {
  return repoPath === "web" || repoPath.startsWith("web/");
}

function isWebBrowserPath(repoPath: string): boolean {
  return (
    repoPath === "web/playwright.config.ts" ||
    repoPath === "web/vite-playwright-origin.ts" ||
    repoPath === "web/tests/e2e" ||
    repoPath.startsWith("web/tests/e2e/")
  );
}

/**
 * Inputs to `npm --prefix web run build` (`vue-tsc --noEmit && vite build`).
 * Production source under `web/src` is part of the Vite bundle. The other
 * direct inputs are the package pins, Vite config, the build-time worker
 * plugin, the HTML entry, the tsconfig `vue-tsc` reads, and public assets.
 * Documentation, unit tests, and browser tests are not build inputs.
 */
function isWebBuildPath(repoPath: string): boolean {
  return (
    repoPath === "web/src" ||
    repoPath.startsWith("web/src/") ||
    repoPath === "web/package.json" ||
    repoPath === "web/package-lock.json" ||
    repoPath === "web/vite.config.ts" ||
    repoPath === "web/hashed-static-shell-service-worker.ts" ||
    repoPath === "web/index.html" ||
    repoPath === "web/tsconfig.json" ||
    repoPath.startsWith("web/tsconfig.") ||
    repoPath === "web/public" ||
    repoPath.startsWith("web/public/")
  );
}

function isWebUnitPath(repoPath: string): boolean {
  if (!isWebTreePath(repoPath) || isWebBrowserPath(repoPath)) {
    return false;
  }
  if (repoPath === "web/public" || repoPath.startsWith("web/public/")) {
    return false;
  }
  if (
    repoPath === "web" ||
    repoPath === "web/src" ||
    repoPath.startsWith("web/src/") ||
    repoPath === "web/tests" ||
    repoPath.startsWith("web/tests/") ||
    repoPath === "web/package.json" ||
    repoPath === "web/package-lock.json" ||
    repoPath === "web/vite.config.ts" ||
    repoPath === "web/index.html" ||
    repoPath === "web/tsconfig.json" ||
    repoPath.startsWith("web/tsconfig.")
  ) {
    return true;
  }
  return /^web\/.*\.(?:ts|tsx|vue|js|mjs|css)$/.test(repoPath);
}

function isWebTypecheckPath(repoPath: string): boolean {
  if (!isWebTreePath(repoPath)) {
    return false;
  }
  if (isWebUnitPath(repoPath) || isWebBrowserPath(repoPath)) {
    return true;
  }
  return /^web\/.*\.(?:ts|tsx|vue|js|mjs)$/.test(repoPath);
}

/**
 * Fixed web checks implied by changed paths. Documentation and unrelated
 * files under `web/` do not select a web gate. Browser paths do not stand
 * in for the unit gate. Production source and other direct build inputs
 * select the production build gate.
 */
export function relevantWebCommandIdentities(
  paths: readonly string[],
): readonly string[] {
  const selected = new Set<string>();
  for (const raw of paths) {
    const repoPath = raw.replace(/\\/g, "/");
    if (isWebTypecheckPath(repoPath)) {
      selected.add(WEB_TYPECHECK_COMMAND);
    }
    if (isWebUnitPath(repoPath)) {
      selected.add(WEB_UNIT_COMMAND);
    }
    if (isWebBuildPath(repoPath)) {
      selected.add(WEB_BUILD_COMMAND);
    }
    if (isWebBrowserPath(repoPath)) {
      selected.add(WEB_BROWSER_COMMAND);
    }
  }
  return WEB_COMMANDS_IN_ORDER.filter((command) => selected.has(command));
}

/**
 * True when changed paths belong to the explicit LEWO nested `backend/` Rust
 * workspace authority surface. Does not invent exact integration targets.
 *
 * Callers MUST also require `repositoryKey === "lewo"` before selecting
 * {@link LEWO_BACKEND_RUST_FAMILY_COMMANDS}.
 */
export function touchesLewoBackendRustFamily(
  paths: readonly string[],
): boolean {
  return paths.some((raw) => {
    const p = raw.replace(/\\/g, "/");
    if (p.startsWith("backend/") && p.endsWith(".rs")) {
      return true;
    }
    if (p === "backend/Cargo.toml" || p === "backend/Cargo.lock") {
      return true;
    }
    if (
      p.startsWith("backend/") &&
      (p.endsWith("/Cargo.toml") || p.endsWith("/Cargo.lock"))
    ) {
      return true;
    }
    // Root toolchain intentionally governs the nested backend Cargo toolchain.
    if (p === "rust-toolchain.toml") {
      return true;
    }
    if (
      p === "backend/rust-toolchain.toml" ||
      p === "backend/rustfmt.toml" ||
      p === "backend/clippy.toml"
    ) {
      return true;
    }
    return false;
  });
}

/**
 * Parse repo-relative paths from `git status --short` text.
 * Observational only — never used as TreeRevision authority.
 * Prefer {@link parseChangedPathsFromPorcelainZ} for validation family selection.
 */
export function parseChangedPathsFromGitStatusShort(
  gitStatusShort: string,
): string[] {
  const paths: string[] = [];
  for (const line of gitStatusShort.split("\n")) {
    if (line.trim().length === 0) {
      continue;
    }
    const renamed = line.match(/^.. (?:.+ -> )?(.+)$/);
    if (renamed?.[1]) {
      const p = renamed[1].trim().replace(/^"|"$/g, "");
      if (p.length > 0 && !p.includes("\0")) {
        paths.push(p);
      }
    }
  }
  return paths;
}

/**
 * Parse `git status -z --porcelain` stdout (NUL-separated records).
 *
 * Rename/copy records are:
 *   XY SP <destination>\0<source>\0
 * Both affected repo-relative paths are preserved for family-gate selection
 * (rename into a family and rename out of a family must both trigger).
 *
 * Fail-closed on malformed/truncated porcelain records and on overflow.
 */
export function parseChangedPathsFromPorcelainZ(
  stdout: string,
  bounds: { maxPaths: number; maxBytes: number } = {
    maxPaths: 10_000,
    maxBytes: 1_048_576,
  },
): { paths: string[]; overflow: boolean; malformed?: boolean } {
  if (stdout.length > bounds.maxBytes) {
    return { paths: [], overflow: true };
  }
  const paths: string[] = [];
  const seen = new Set<string>();
  const pushPath = (raw: string): void => {
    const cleaned = raw.replace(/^"|"$/g, "").trim();
    if (cleaned.length === 0 || cleaned.includes("\0")) {
      return;
    }
    if (!seen.has(cleaned)) {
      seen.add(cleaned);
      paths.push(cleaned);
    }
  };

  let i = 0;
  while (i < stdout.length) {
    if (stdout.charCodeAt(i) === 0) {
      i += 1;
      continue;
    }
    // status is 2 chars + space
    if (i + 3 > stdout.length) {
      return { paths: [], overflow: false, malformed: true };
    }
    const xy = stdout.slice(i, i + 2);
    i += 2;
    if (stdout[i] !== " ") {
      return { paths: [], overflow: false, malformed: true };
    }
    i += 1;
    const nul = stdout.indexOf("\0", i);
    if (nul < 0) {
      return { paths: [], overflow: false, malformed: true };
    }
    const destination = stdout.slice(i, nul);
    i = nul + 1;
    // Rename/copy: R/C <destination>\0<source>\0 — keep both paths.
    if (xy.includes("R") || xy.includes("C")) {
      const nul2 = stdout.indexOf("\0", i);
      if (nul2 < 0) {
        return { paths: [], overflow: false, malformed: true };
      }
      const source = stdout.slice(i, nul2);
      i = nul2 + 1;
      pushPath(source);
      pushPath(destination);
    } else {
      pushPath(destination);
    }
    if (paths.length > bounds.maxPaths) {
      return { paths: [], overflow: true };
    }
  }
  return { paths, overflow: false };
}

/** Test/helper: list catalog command identities. */
export function listCatalogCommandIdentities(): readonly string[] {
  return Object.keys(GATE_CATALOG);
}

/** Test helper: wrap a fixed gate list with no unresolved identities. */
export function fixedGateSelection(
  gates: readonly ValidationGate[],
): GateSelectionResult {
  return { gates: [...gates], unresolvedRequired: [] };
}

/** Test/helper: resolve a single command identity. */
export function resolveRequiredCommandIdentity(commandIdentity: string):
  | { kind: "resolved"; gate: ValidationGate }
  | { kind: "unresolved"; unresolved: UnresolvedRequiredGate } {
  const result = resolveCommandIdentity(commandIdentity);
  if (result.kind === "resolved") {
    return { kind: "resolved", gate: { ...result.gate, required: true } };
  }
  return result;
}
