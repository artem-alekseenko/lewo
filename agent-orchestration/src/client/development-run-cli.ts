/**
 * Exact CLI flag set for `development:start` (TA016).
 *
 * True argv boundary: only exact `--flag VALUE` pairs from the allowlist.
 * Rejects unexpected positionals, unknown/forbidden flags, missing values,
 * missing required flags, and duplicate flags (no "last flag wins").
 */

export const DEVELOPMENT_START_CLI_ALLOWED_FLAGS = [
  "repository-key",
  "plan-source-revision",
  "source-plan-locator",
  "orchestration-policy-version",
  "policy-version",
] as const;

export type DevelopmentStartCliFlag =
  (typeof DEVELOPMENT_START_CLI_ALLOWED_FLAGS)[number];

/** Explicitly forbidden caller overrides (reject even if somehow present). */
export const DEVELOPMENT_START_CLI_BANNED_FLAGS = [
  "task-key",
  "base-revision",
  "request-correlation-id",
  "plan-digest",
  "execution-scope-key",
  "completed",
  "target-ref",
  "commit-message",
  "accepted-revision",
  "max-correction-attempts",
  "max-executor-render-attempts",
  "max-review-render-attempts",
] as const;

/**
 * Parse argv as an exact sequence of allowed `--flag VALUE` pairs.
 * Any positional token, unknown/banned flag, missing value, or duplicate fails.
 */
function parseExactFlagPairs(argv: string[]): Record<string, string> {
  const out: Record<string, string> = {};
  const seen = new Set<string>();
  const allowed = new Set<string>(DEVELOPMENT_START_CLI_ALLOWED_FLAGS);
  const banned = new Set<string>(DEVELOPMENT_START_CLI_BANNED_FLAGS);

  for (let i = 0; i < argv.length; i += 1) {
    const token = argv[i];
    if (token === undefined) {
      continue;
    }
    if (!token.startsWith("--")) {
      throw new Error(`unexpected positional argument: ${token}`);
    }
    const key = token.slice(2);
    if (key.length === 0) {
      throw new Error("unknown flag --");
    }
    if (banned.has(key)) {
      throw new Error(`forbidden flag --${key}`);
    }
    if (!allowed.has(key)) {
      throw new Error(`unknown flag --${key}`);
    }
    if (seen.has(key)) {
      throw new Error(`duplicate flag --${key}`);
    }
    const value = argv[i + 1];
    if (value === undefined || value.startsWith("--")) {
      throw new Error(`missing value for --${key}`);
    }
    seen.add(key);
    out[key] = value;
    i += 1;
  }
  return out;
}

export interface DevelopmentStartCliRequest {
  repositoryKey: string;
  planSourceRevision: string;
  sourcePlanLocator: string;
  orchestrationPolicyVersion: string;
  policyVersion: string;
}

/**
 * Parse argv for development:start. Exact allowlist; unknown flags rejected.
 */
export function parseDevelopmentStartCliArgv(
  argv: string[],
): DevelopmentStartCliRequest {
  const flags = parseExactFlagPairs(argv);

  for (const key of DEVELOPMENT_START_CLI_ALLOWED_FLAGS) {
    if (!(key in flags)) {
      throw new Error(`missing --${key}`);
    }
  }

  return {
    repositoryKey: flags["repository-key"]!,
    planSourceRevision: flags["plan-source-revision"]!,
    sourcePlanLocator: flags["source-plan-locator"]!,
    orchestrationPolicyVersion: flags["orchestration-policy-version"]!,
    policyVersion: flags["policy-version"]!,
  };
}
