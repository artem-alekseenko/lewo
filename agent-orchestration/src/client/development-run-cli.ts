/**
 * Exact CLI flag sets for DevelopmentRun campaign commands (TA016 / TA019).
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
  "completed-task",
  "completed-through",
  "definition-digest",
  "execution-base-revision",
  "baseline-source-locator",
  "phase-key",
  "next-phase-key",
  "next-task-key",
  "completed-phase-key",
  "current-phase-key",
] as const;

export const DEVELOPMENT_ADOPT_CLI_ALLOWED_FLAGS = [
  "repository-key",
  "plan-source-revision",
  "source-plan-locator",
  "baseline-source-locator",
  "orchestration-policy-version",
  "policy-version",
] as const;

export const DEVELOPMENT_ADOPT_CLI_BANNED_FLAGS = [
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
  "completed-task",
  "completed-through",
  "definition-digest",
  "execution-base-revision",
  "phase-key",
  "next-phase-key",
  "next-task-key",
  "completed-phase-key",
  "current-phase-key",
] as const;

/**
 * Adopt-preflight plan/baseline identity flags (same trusted bind surface as
 * development:adopt; policy versions are not required for readiness checks).
 */
export const DEVELOPMENT_PREFLIGHT_ADOPT_CLI_ALLOWED_FLAGS = [
  "repository-key",
  "plan-source-revision",
  "source-plan-locator",
  "baseline-source-locator",
] as const;

export const DEVELOPMENT_PREFLIGHT_ADOPT_CLI_BANNED_FLAGS = [
  ...DEVELOPMENT_ADOPT_CLI_BANNED_FLAGS,
  "orchestration-policy-version",
  "policy-version",
  "definition-digest",
  "execution-base-revision",
  "request-correlation-id",
  "task-key",
  "completed",
  "with-publisher",
] as const;

export const DEVELOPMENT_CONTROL_CLI_ALLOWED_FLAGS = ["workflow-id"] as const;

export const DEVELOPMENT_CONTROL_CLI_BANNED_FLAGS = [
  ...DEVELOPMENT_ADOPT_CLI_BANNED_FLAGS,
  "repository-key",
  "plan-source-revision",
  "source-plan-locator",
  "baseline-source-locator",
  "orchestration-policy-version",
  "policy-version",
  "plan-digest",
  "task-key",
  "execution-base-revision",
  "phase-key",
  "next-phase-key",
  "next-task-key",
  "completed-phase-key",
  "current-phase-key",
] as const;

function parseExactFlagPairs(
  argv: string[],
  allowedFlags: readonly string[],
  bannedFlags: readonly string[],
): Record<string, string> {
  const out: Record<string, string> = {};
  const seen = new Set<string>();
  const allowed = new Set<string>(allowedFlags);
  const banned = new Set<string>(bannedFlags);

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

export interface DevelopmentAdoptCliRequest {
  repositoryKey: string;
  planSourceRevision: string;
  sourcePlanLocator: string;
  baselineSourceLocator: string;
  orchestrationPolicyVersion: string;
  policyVersion: string;
}

/** Plan + baseline identity for adopt-mode development:preflight. */
export interface DevelopmentPreflightAdoptCliRequest {
  repositoryKey: string;
  planSourceRevision: string;
  sourcePlanLocator: string;
  baselineSourceLocator: string;
}

export interface DevelopmentControlCliRequest {
  workflowId: string;
}

/**
 * Parse argv for development:start. Exact allowlist; unknown flags rejected.
 */
export function parseDevelopmentStartCliArgv(
  argv: string[],
): DevelopmentStartCliRequest {
  const flags = parseExactFlagPairs(
    argv,
    DEVELOPMENT_START_CLI_ALLOWED_FLAGS,
    DEVELOPMENT_START_CLI_BANNED_FLAGS,
  );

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

/**
 * Parse argv for development:adopt (TA019 existing-plan adoption).
 */
export function parseDevelopmentAdoptCliArgv(
  argv: string[],
): DevelopmentAdoptCliRequest {
  const flags = parseExactFlagPairs(
    argv,
    DEVELOPMENT_ADOPT_CLI_ALLOWED_FLAGS,
    DEVELOPMENT_ADOPT_CLI_BANNED_FLAGS,
  );

  for (const key of DEVELOPMENT_ADOPT_CLI_ALLOWED_FLAGS) {
    if (!(key in flags)) {
      throw new Error(`missing --${key}`);
    }
  }

  return {
    repositoryKey: flags["repository-key"]!,
    planSourceRevision: flags["plan-source-revision"]!,
    sourcePlanLocator: flags["source-plan-locator"]!,
    baselineSourceLocator: flags["baseline-source-locator"]!,
    orchestrationPolicyVersion: flags["orchestration-policy-version"]!,
    policyVersion: flags["policy-version"]!,
  };
}

/**
 * Parse argv for development:preflight adopt mode (baseline-aware readiness).
 *
 * Requires the same plan/baseline identity flags as development:adopt.
 * Rejects raw task-key / completed / digests / correlation / base revision.
 */
export function parseDevelopmentPreflightAdoptCliArgv(
  argv: string[],
): DevelopmentPreflightAdoptCliRequest {
  const flags = parseExactFlagPairs(
    argv,
    DEVELOPMENT_PREFLIGHT_ADOPT_CLI_ALLOWED_FLAGS,
    DEVELOPMENT_PREFLIGHT_ADOPT_CLI_BANNED_FLAGS,
  );

  for (const key of DEVELOPMENT_PREFLIGHT_ADOPT_CLI_ALLOWED_FLAGS) {
    if (!(key in flags)) {
      throw new Error(`missing --${key}`);
    }
  }

  return {
    repositoryKey: flags["repository-key"]!,
    planSourceRevision: flags["plan-source-revision"]!,
    sourcePlanLocator: flags["source-plan-locator"]!,
    baselineSourceLocator: flags["baseline-source-locator"]!,
  };
}

function parseControlCliArgv(
  argv: string[],
  command: "pause" | "resume",
): DevelopmentControlCliRequest {
  const flags = parseExactFlagPairs(
    argv,
    DEVELOPMENT_CONTROL_CLI_ALLOWED_FLAGS,
    DEVELOPMENT_CONTROL_CLI_BANNED_FLAGS,
  );
  if (!("workflow-id" in flags)) {
    throw new Error(`missing --workflow-id`);
  }
  if (Object.keys(flags).length !== 1) {
    throw new Error(`development:${command} accepts only --workflow-id`);
  }
  return { workflowId: flags["workflow-id"]! };
}

export function parseDevelopmentPauseCliArgv(
  argv: string[],
): DevelopmentControlCliRequest {
  return parseControlCliArgv(argv, "pause");
}

export function parseDevelopmentResumeCliArgv(
  argv: string[],
): DevelopmentControlCliRequest {
  return parseControlCliArgv(argv, "resume");
}
