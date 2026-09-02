/**
 * Closed Cargo command grammar for trusted validation gates (TA027).
 *
 * Security:
 * - No shell, no metacharacters, no environment-prefix injection.
 * - No absolute paths, no `..` traversal, no arbitrary argv.
 * - `--manifest-path` is a dedicated repo-relative path ( '/' only via path parser).
 * - Fail closed on unsupported tokens.
 */

import { isSafeRepoRelativePath } from "./gates-path.js";

export type CargoSubcommand = "fmt" | "check" | "clippy" | "test";

export interface ParsedCargoGate {
  readonly subcommand: CargoSubcommand;
  readonly argv: readonly string[];
  readonly commandIdentity: string;
  readonly id: string;
  readonly selectionReason: string;
  /** Repo-relative manifest path when `--manifest-path` was present. */
  readonly manifestPath: string | null;
}

export type CargoParseResult =
  | { kind: "resolved"; gate: ParsedCargoGate }
  | { kind: "unresolved"; notes: string };

const SAFE_PACKAGE = /^[A-Za-z0-9_-]+$/;
const SAFE_TEST_TARGET = /^[A-Za-z0-9_-]+$/;
const SAFE_FILTER = /^[A-Za-z0-9_:-]+$/;
const SAFE_LINT = /^[A-Za-z0-9_:-]+$/;

const BOOLEAN_FLAGS = new Set([
  "--locked",
  "--workspace",
  "--all",
  "--all-targets",
  "--all-features",
  "--no-run",
]);

/**
 * Parse a trusted cargo command identity into structured argv.
 * Input must already be free of shell metacharacters (caller enforces).
 */
export function parseCargoCommandIdentity(
  commandIdentity: string,
): CargoParseResult {
  const trimmed = commandIdentity.trim();
  if (!trimmed.startsWith("cargo ")) {
    return { kind: "unresolved", notes: "not a cargo command identity" };
  }
  const tokens = trimmed.split(/\s+/);
  if (tokens[0] !== "cargo" || tokens.length < 2) {
    return { kind: "unresolved", notes: "cargo command missing subcommand" };
  }
  const subcommandRaw = tokens[1]!;
  if (
    subcommandRaw !== "fmt" &&
    subcommandRaw !== "check" &&
    subcommandRaw !== "clippy" &&
    subcommandRaw !== "test"
  ) {
    return {
      kind: "unresolved",
      notes: `unsupported cargo subcommand: ${subcommandRaw}`,
    };
  }
  const subcommand: CargoSubcommand = subcommandRaw;

  let locked = false;
  let workspace = false;
  let all = false;
  let allTargets = false;
  let allFeatures = false;
  let noRun = false;
  let packageName: string | null = null;
  let testTarget: string | null = null;
  let manifestPath: string | null = null;
  const filters: string[] = [];
  const afterSep: string[] = [];
  let seenSep = false;

  let i = 2;
  while (i < tokens.length) {
    const tok = tokens[i]!;
    if (!seenSep && tok === "--") {
      seenSep = true;
      i += 1;
      continue;
    }
    if (seenSep) {
      const passthrough = parsePassthrough(subcommand, tokens, i);
      if (passthrough.kind === "unresolved") {
        return passthrough;
      }
      if (
        passthrough.consumed[0]?.startsWith("--test-threads=") &&
        afterSep.some((value) => value.startsWith("--test-threads="))
      ) {
        return {
          kind: "unresolved",
          notes: "duplicate cargo test --test-threads",
        };
      }
      afterSep.push(...passthrough.consumed);
      i += passthrough.advance;
      continue;
    }

    if (BOOLEAN_FLAGS.has(tok)) {
      if (tok === "--locked") locked = true;
      else if (tok === "--workspace") workspace = true;
      else if (tok === "--all") all = true;
      else if (tok === "--all-targets") allTargets = true;
      else if (tok === "--all-features") allFeatures = true;
      else if (tok === "--no-run") noRun = true;
      i += 1;
      continue;
    }

    if (tok === "-p" || tok === "--package") {
      const value = tokens[i + 1];
      if (value === undefined || !SAFE_PACKAGE.test(value)) {
        return {
          kind: "unresolved",
          notes: "cargo --package value is missing or unsafe",
        };
      }
      if (packageName !== null) {
        return { kind: "unresolved", notes: "duplicate cargo --package" };
      }
      packageName = value;
      i += 2;
      continue;
    }
    if (tok.startsWith("--package=")) {
      const value = tok.slice("--package=".length);
      if (!SAFE_PACKAGE.test(value)) {
        return {
          kind: "unresolved",
          notes: "cargo --package= value is unsafe",
        };
      }
      if (packageName !== null) {
        return { kind: "unresolved", notes: "duplicate cargo --package" };
      }
      packageName = value;
      i += 1;
      continue;
    }

    if (tok === "--test") {
      const value = tokens[i + 1];
      if (value === undefined || !SAFE_TEST_TARGET.test(value)) {
        return {
          kind: "unresolved",
          notes: "cargo --test value is missing or unsafe",
        };
      }
      if (testTarget !== null) {
        return { kind: "unresolved", notes: "duplicate cargo --test" };
      }
      testTarget = value;
      i += 2;
      continue;
    }
    if (tok.startsWith("--test=")) {
      const value = tok.slice("--test=".length);
      if (!SAFE_TEST_TARGET.test(value)) {
        return { kind: "unresolved", notes: "cargo --test= value is unsafe" };
      }
      if (testTarget !== null) {
        return { kind: "unresolved", notes: "duplicate cargo --test" };
      }
      testTarget = value;
      i += 1;
      continue;
    }

    if (tok === "--manifest-path") {
      const value = tokens[i + 1];
      if (value === undefined) {
        return {
          kind: "unresolved",
          notes: "cargo --manifest-path value is missing",
        };
      }
      const checked = checkManifestPath(value);
      if (checked.kind === "unresolved") {
        return checked;
      }
      if (manifestPath !== null) {
        return { kind: "unresolved", notes: "duplicate cargo --manifest-path" };
      }
      manifestPath = checked.path;
      i += 2;
      continue;
    }
    if (tok.startsWith("--manifest-path=")) {
      const value = tok.slice("--manifest-path=".length);
      const checked = checkManifestPath(value);
      if (checked.kind === "unresolved") {
        return checked;
      }
      if (manifestPath !== null) {
        return { kind: "unresolved", notes: "duplicate cargo --manifest-path" };
      }
      manifestPath = checked.path;
      i += 1;
      continue;
    }

    // Test-name filter (positional) — only for `cargo test`.
    if (subcommand === "test" && SAFE_FILTER.test(tok) && !tok.startsWith("-")) {
      filters.push(tok);
      i += 1;
      continue;
    }

    return {
      kind: "unresolved",
      notes: `unsupported cargo token: ${tok}`,
    };
  }

  // Subcommand-specific constraints.
  if (subcommand === "fmt") {
    if (locked || workspace || allTargets || allFeatures || noRun) {
      return {
        kind: "unresolved",
        notes: "cargo fmt does not accept locked/workspace/all-targets/no-run",
      };
    }
    if (packageName !== null || testTarget !== null || filters.length > 0) {
      return {
        kind: "unresolved",
        notes: "cargo fmt does not accept package/test/filter",
      };
    }
    if (afterSep.length === 0 || afterSep.join(" ") !== "--check") {
      return {
        kind: "unresolved",
        notes: "cargo fmt requires exactly `-- --check`",
      };
    }
    if (!all) {
      return {
        kind: "unresolved",
        notes: "cargo fmt requires --all",
      };
    }
  }

  if (subcommand === "check") {
    if (noRun || testTarget !== null || filters.length > 0) {
      return {
        kind: "unresolved",
        notes: "cargo check does not accept --no-run/--test/filters",
      };
    }
    if (afterSep.length > 0) {
      return {
        kind: "unresolved",
        notes: "cargo check does not accept passthrough args",
      };
    }
  }

  if (subcommand === "clippy") {
    if (noRun || filters.length > 0) {
      return {
        kind: "unresolved",
        notes: "cargo clippy does not accept --no-run/filters",
      };
    }
  }

  if (subcommand === "test") {
    if (all) {
      return {
        kind: "unresolved",
        notes: "cargo test does not use --all (use --workspace)",
      };
    }
  }

  const argv = buildArgv({
    subcommand,
    locked,
    workspace,
    all,
    allTargets,
    allFeatures,
    noRun,
    packageName,
    testTarget,
    manifestPath,
    filters,
    afterSep,
  });
  const id = buildGateId({
    subcommand,
    locked,
    workspace,
    all,
    allTargets,
    allFeatures,
    noRun,
    packageName,
    testTarget,
    manifestPath,
    filters,
    afterSep,
  });

  return {
    kind: "resolved",
    gate: {
      subcommand,
      argv,
      commandIdentity: trimmed,
      id,
      selectionReason: `trusted cargo ${subcommand} grammar (TA027)`,
      manifestPath,
    },
  };
}

function checkManifestPath(
  value: string,
): { kind: "ok"; path: string } | { kind: "unresolved"; notes: string } {
  if (
    value.length === 0 ||
    value.includes("\0") ||
    value.includes("\n") ||
    value.includes("\r") ||
    value.startsWith("/") ||
    value.startsWith("\\") ||
    value.includes("..")
  ) {
    return {
      kind: "unresolved",
      notes: "cargo --manifest-path must be a safe repo-relative path",
    };
  }
  if (!isSafeRepoRelativePath(value)) {
    return {
      kind: "unresolved",
      notes: "cargo --manifest-path failed repo-relative path grammar",
    };
  }
  if (!value.endsWith("Cargo.toml")) {
    return {
      kind: "unresolved",
      notes: "cargo --manifest-path must end with Cargo.toml",
    };
  }
  return { kind: "ok", path: value };
}

function parsePassthrough(
  subcommand: CargoSubcommand,
  tokens: readonly string[],
  start: number,
):
  | { kind: "ok"; consumed: string[]; advance: number }
  | { kind: "unresolved"; notes: string } {
  const tok = tokens[start]!;
  if (subcommand === "fmt") {
    if (tok !== "--check") {
      return {
        kind: "unresolved",
        notes: "cargo fmt passthrough only allows --check",
      };
    }
    return { kind: "ok", consumed: ["--check"], advance: 1 };
  }
  if (subcommand === "test") {
    if (tok === "--nocapture") {
      return { kind: "ok", consumed: ["--nocapture"], advance: 1 };
    }
    if (tok === "--test-threads") {
      const parsed = parseTestThreads(tokens[start + 1]);
      if (parsed.kind === "unresolved") return parsed;
      return {
        kind: "ok",
        consumed: [`--test-threads=${parsed.value}`],
        advance: 2,
      };
    }
    if (tok.startsWith("--test-threads=")) {
      const parsed = parseTestThreads(tok.slice("--test-threads=".length));
      if (parsed.kind === "unresolved") return parsed;
      return {
        kind: "ok",
        consumed: [`--test-threads=${parsed.value}`],
        advance: 1,
      };
    }
    return {
      kind: "unresolved",
      notes: `unsupported cargo test passthrough: ${tok}`,
    };
  }
  if (subcommand === "clippy") {
    if (
      (tok === "-D" || tok === "-W" || tok === "-A" || tok === "-F") &&
      tokens[start + 1] !== undefined &&
      SAFE_LINT.test(tokens[start + 1]!)
    ) {
      return {
        kind: "ok",
        consumed: [tok, tokens[start + 1]!],
        advance: 2,
      };
    }
    return {
      kind: "unresolved",
      notes: `unsupported cargo clippy passthrough: ${tok}`,
    };
  }
  return {
    kind: "unresolved",
    notes: `cargo ${subcommand} does not allow passthrough`,
  };
}

/**
 * The Rust test harness accepts a thread count after Cargo's `--` separator.
 * Keep the trusted grammar deliberately narrow: a bounded decimal integer,
 * canonicalized to the equals form before it reaches spawn().
 */
function parseTestThreads(
  raw: string | undefined,
): { kind: "ok"; value: number } | { kind: "unresolved"; notes: string } {
  if (raw === undefined || !/^[1-9][0-9]*$/.test(raw)) {
    return {
      kind: "unresolved",
      notes: "cargo test --test-threads must be a positive decimal integer",
    };
  }
  const value = Number(raw);
  if (!Number.isSafeInteger(value) || value > 64) {
    return {
      kind: "unresolved",
      notes: "cargo test --test-threads must be between 1 and 64",
    };
  }
  return { kind: "ok", value };
}

function buildArgv(input: {
  subcommand: CargoSubcommand;
  locked: boolean;
  workspace: boolean;
  all: boolean;
  allTargets: boolean;
  allFeatures: boolean;
  noRun: boolean;
  packageName: string | null;
  testTarget: string | null;
  manifestPath: string | null;
  filters: readonly string[];
  afterSep: readonly string[];
}): string[] {
  const argv: string[] = ["cargo", input.subcommand];
  // Deterministic flag order for argv evidence.
  if (input.manifestPath !== null) {
    argv.push("--manifest-path", input.manifestPath);
  }
  if (input.locked) argv.push("--locked");
  if (input.workspace) argv.push("--workspace");
  if (input.all) argv.push("--all");
  if (input.allTargets) argv.push("--all-targets");
  if (input.allFeatures) argv.push("--all-features");
  if (input.packageName !== null) {
    argv.push("-p", input.packageName);
  }
  if (input.testTarget !== null) {
    argv.push("--test", input.testTarget);
  }
  if (input.noRun) argv.push("--no-run");
  for (const filter of input.filters) {
    argv.push(filter);
  }
  if (input.afterSep.length > 0) {
    argv.push("--", ...input.afterSep);
  }
  return argv;
}

function buildGateId(input: {
  subcommand: CargoSubcommand;
  locked: boolean;
  workspace: boolean;
  all: boolean;
  allTargets: boolean;
  allFeatures: boolean;
  noRun: boolean;
  packageName: string | null;
  testTarget: string | null;
  manifestPath: string | null;
  filters: readonly string[];
  afterSep: readonly string[];
}): string {
  const parts: string[] = [`cargo-${input.subcommand}`];
  if (input.manifestPath !== null) {
    parts.push(`manifest=${input.manifestPath}`);
  }
  if (input.locked) parts.push("locked");
  if (input.workspace) parts.push("workspace");
  if (input.all) parts.push("all");
  if (input.allTargets) parts.push("all-targets");
  if (input.allFeatures) parts.push("all-features");
  if (input.packageName !== null) parts.push(`package=${input.packageName}`);
  if (input.testTarget !== null) parts.push(`test=${input.testTarget}`);
  if (input.noRun) parts.push("no-run");
  for (const filter of input.filters) {
    parts.push(`filter=${filter}`);
  }
  if (input.afterSep.length > 0) {
    parts.push(`pass=${input.afterSep.join(" ")}`);
  }
  return parts.join(":");
}

/** Canonical LEWO nested backend manifest (repo-relative). */
export const LEWO_BACKEND_MANIFEST_PATH = "backend/Cargo.toml" as const;

/**
 * Baseline trusted Rust family gates for LEWO backend path changes.
 * Exact integration targets are NOT invented here — those are sparse task authority.
 */
export const LEWO_BACKEND_RUST_FAMILY_COMMANDS: readonly string[] = Object.freeze([
  `cargo fmt --manifest-path ${LEWO_BACKEND_MANIFEST_PATH} --all -- --check`,
  `cargo check --locked --workspace --all-targets --manifest-path ${LEWO_BACKEND_MANIFEST_PATH}`,
  `cargo clippy --locked --workspace --all-targets --manifest-path ${LEWO_BACKEND_MANIFEST_PATH} -- -D warnings`,
  `cargo test --locked --workspace --manifest-path ${LEWO_BACKEND_MANIFEST_PATH} architecture_ -- --nocapture`,
]);
