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
  "max-provider-invocations",
  "max-total-tokens",
  "budget-stop-threshold-percent",
  "max-tasks-per-run",
  "max-phases-per-run",
] as const;

export const DEVELOPMENT_START_CLI_REQUIRED_FLAGS = [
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
  "consumed",
  "provider-invocation-attempts",
  "total-tokens",
  "token-accounting",
  "exhausted-dimensions",
  "resource-budget",
  "resource-budget-state",
  "stop-threshold-bps",
  "stop-threshold-basis-points",
] as const;

export const DEVELOPMENT_ADOPT_CLI_ALLOWED_FLAGS = [
  "repository-key",
  "plan-source-revision",
  "source-plan-locator",
  "baseline-source-locator",
  "orchestration-policy-version",
  "policy-version",
  "max-provider-invocations",
  "max-total-tokens",
  "budget-stop-threshold-percent",
  "max-tasks-per-run",
  "max-phases-per-run",
] as const;

export const DEVELOPMENT_ADOPT_CLI_REQUIRED_FLAGS = [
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
  "consumed",
  "provider-invocation-attempts",
  "total-tokens",
  "token-accounting",
  "exhausted-dimensions",
  "resource-budget",
  "resource-budget-state",
  "stop-threshold-bps",
  "stop-threshold-basis-points",
] as const;

/**
 * Adopt-preflight plan/baseline identity flags (same trusted bind surface as
 * development:adopt; policy versions are not required for readiness checks).
 */
export const DEVELOPMENT_PREFLIGHT_ADOPT_CLI_REQUIRED_FLAGS = [
  "repository-key",
  "plan-source-revision",
  "source-plan-locator",
] as const;

export const DEVELOPMENT_PREFLIGHT_ADOPT_CLI_ALLOWED_FLAGS = [
  ...DEVELOPMENT_PREFLIGHT_ADOPT_CLI_REQUIRED_FLAGS,
  "baseline-source-locator",
  "max-provider-invocations",
  "max-total-tokens",
  "budget-stop-threshold-percent",
  "max-tasks-per-run",
  "max-phases-per-run",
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

export function parseExactPositiveIntegerFlag(
  raw: string,
  flag: string,
): number {
  if (!/^[1-9][0-9]*$/.test(raw)) {
    throw new Error(`--${flag} must be a positive integer`);
  }
  const value = Number(raw);
  if (!Number.isSafeInteger(value)) {
    throw new Error(`--${flag} must be a safe integer`);
  }
  return value;
}

function optionalBudgetFields(flags: Record<string, string>): {
  maxProviderInvocationAttempts?: number;
  maxTotalTokens?: number;
  budgetStopThresholdPercent?: number;
} {
  const out: {
    maxProviderInvocationAttempts?: number;
    maxTotalTokens?: number;
    budgetStopThresholdPercent?: number;
  } = {};
  if (flags["max-provider-invocations"] !== undefined) {
    out.maxProviderInvocationAttempts = parseExactPositiveIntegerFlag(
      flags["max-provider-invocations"],
      "max-provider-invocations",
    );
  }
  if (flags["max-total-tokens"] !== undefined) {
    out.maxTotalTokens = parseExactPositiveIntegerFlag(
      flags["max-total-tokens"],
      "max-total-tokens",
    );
  }
  if (flags["budget-stop-threshold-percent"] !== undefined) {
    const percent = parseExactPositiveIntegerFlag(
      flags["budget-stop-threshold-percent"],
      "budget-stop-threshold-percent",
    );
    if (percent > 100) {
      throw new Error("--budget-stop-threshold-percent must be an integer in 1..100");
    }
    out.budgetStopThresholdPercent = percent;
  }
  if (
    out.budgetStopThresholdPercent !== undefined &&
    out.maxProviderInvocationAttempts === undefined &&
    out.maxTotalTokens === undefined
  ) {
    throw new Error(
      "--budget-stop-threshold-percent requires --max-provider-invocations and/or --max-total-tokens",
    );
  }
  return out;
}

function optionalTaskBatchFields(flags: Record<string, string>): {
  maxTasksPerRun?: number;
  maxPhasesPerRun?: number;
} {
  return {
    ...(flags["max-tasks-per-run"] === undefined ? {} : { maxTasksPerRun: parseExactPositiveIntegerFlag(flags["max-tasks-per-run"]!, "max-tasks-per-run") }),
    ...(flags["max-phases-per-run"] === undefined ? {} : { maxPhasesPerRun: parseExactPositiveIntegerFlag(flags["max-phases-per-run"]!, "max-phases-per-run") }),
  };
}

export interface DevelopmentStartCliRequest {
  repositoryKey: string;
  planSourceRevision: string;
  sourcePlanLocator: string;
  orchestrationPolicyVersion: string;
  policyVersion: string;
  maxProviderInvocationAttempts?: number;
  maxTotalTokens?: number;
  budgetStopThresholdPercent?: number;
  maxTasksPerRun?: number;
  maxPhasesPerRun?: number;
}

export interface DevelopmentAdoptCliRequest {
  repositoryKey: string;
  planSourceRevision: string;
  sourcePlanLocator: string;
  baselineSourceLocator: string;
  orchestrationPolicyVersion: string;
  policyVersion: string;
  maxProviderInvocationAttempts?: number;
  maxTotalTokens?: number;
  budgetStopThresholdPercent?: number;
  maxTasksPerRun?: number;
  maxPhasesPerRun?: number;
}

/** Plan identity and optional adoption baseline for development:preflight. */
export interface DevelopmentPreflightAdoptCliRequest {
  repositoryKey: string;
  planSourceRevision: string;
  sourcePlanLocator: string;
  baselineSourceLocator?: string;
  maxProviderInvocationAttempts?: number;
  maxTotalTokens?: number;
  budgetStopThresholdPercent?: number;
  maxTasksPerRun?: number;
  maxPhasesPerRun?: number;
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

  for (const key of DEVELOPMENT_START_CLI_REQUIRED_FLAGS) {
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
    ...optionalBudgetFields(flags),
    ...optionalTaskBatchFields(flags),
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

  for (const key of DEVELOPMENT_ADOPT_CLI_REQUIRED_FLAGS) {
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
    ...optionalBudgetFields(flags),
    ...optionalTaskBatchFields(flags),
  };
}

/**
 * Parse argv for development:preflight.
 *
 * Supplying a baseline locator selects the same authority as development:adopt.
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

  for (const key of DEVELOPMENT_PREFLIGHT_ADOPT_CLI_REQUIRED_FLAGS) {
    if (!(key in flags)) {
      throw new Error(`missing --${key}`);
    }
  }

  return {
    repositoryKey: flags["repository-key"]!,
    planSourceRevision: flags["plan-source-revision"]!,
    sourcePlanLocator: flags["source-plan-locator"]!,
    ...(flags["baseline-source-locator"] !== undefined
      ? { baselineSourceLocator: flags["baseline-source-locator"] }
      : {}),
    ...optionalBudgetFields(flags),
    ...optionalTaskBatchFields(flags),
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

export const DEVELOPMENT_BUDGET_SHOW_ALLOWED_FLAGS = ["workflow-id"] as const;

export const DEVELOPMENT_BUDGET_SET_CAP_ALLOWED_FLAGS = [
  "workflow-id",
  "max-provider-invocations",
  "max-total-tokens",
] as const;

export const DEVELOPMENT_BUDGET_SET_POLICY_ALLOWED_FLAGS = [
  "workflow-id",
  "max-provider-invocations",
  "max-total-tokens",
  "stop-threshold-percent",
] as const;

export const DEVELOPMENT_BUDGET_SYNC_DEFAULTS_ALLOWED_FLAGS = [
  "workflow-id",
] as const;

export const DEVELOPMENT_BUDGET_CLI_BANNED_FLAGS = [
  ...DEVELOPMENT_CONTROL_CLI_BANNED_FLAGS,
  "delta",
  "consumed",
  "provider-invocation-attempts",
  "total-tokens",
  "stop-threshold-bps",
  "stop-threshold-basis-points",
] as const;

export interface DevelopmentBudgetShowCliRequest {
  workflowId: string;
}

export interface DevelopmentBudgetSetCapCliRequest {
  workflowId: string;
  maxProviderInvocationAttempts?: number;
  maxTotalTokens?: number;
}

export interface DevelopmentBudgetSetPolicyCliRequest {
  workflowId: string;
  maxProviderInvocationAttempts?: number;
  maxTotalTokens?: number;
  stopThresholdPercent?: number;
}

export interface DevelopmentBudgetSyncDefaultsCliRequest {
  workflowId: string;
}

function parseStopThresholdPercentFlag(raw: string): number {
  const percent = parseExactPositiveIntegerFlag(raw, "stop-threshold-percent");
  if (percent > 100) {
    throw new Error("--stop-threshold-percent must be an integer in 1..100");
  }
  return percent;
}

export function parseDevelopmentBudgetShowCliArgv(
  argv: string[],
): DevelopmentBudgetShowCliRequest {
  const flags = parseExactFlagPairs(
    argv,
    DEVELOPMENT_BUDGET_SHOW_ALLOWED_FLAGS,
    DEVELOPMENT_BUDGET_CLI_BANNED_FLAGS,
  );
  if (!("workflow-id" in flags)) {
    throw new Error("missing --workflow-id");
  }
  return { workflowId: flags["workflow-id"]! };
}

export function parseDevelopmentBudgetSetCapCliArgv(
  argv: string[],
): DevelopmentBudgetSetCapCliRequest {
  const flags = parseExactFlagPairs(
    argv,
    DEVELOPMENT_BUDGET_SET_CAP_ALLOWED_FLAGS,
    DEVELOPMENT_BUDGET_CLI_BANNED_FLAGS,
  );
  if (!("workflow-id" in flags)) {
    throw new Error("missing --workflow-id");
  }
  const caps = optionalBudgetFields(flags);
  if (
    caps.maxProviderInvocationAttempts === undefined &&
    caps.maxTotalTokens === undefined
  ) {
    throw new Error(
      "set-cap requires --max-provider-invocations and/or --max-total-tokens",
    );
  }
  return {
    workflowId: flags["workflow-id"]!,
    ...(caps.maxProviderInvocationAttempts !== undefined
      ? { maxProviderInvocationAttempts: caps.maxProviderInvocationAttempts }
      : {}),
    ...(caps.maxTotalTokens !== undefined
      ? { maxTotalTokens: caps.maxTotalTokens }
      : {}),
  };
}

export function parseDevelopmentBudgetSetPolicyCliArgv(
  argv: string[],
): DevelopmentBudgetSetPolicyCliRequest {
  const flags = parseExactFlagPairs(
    argv,
    DEVELOPMENT_BUDGET_SET_POLICY_ALLOWED_FLAGS,
    DEVELOPMENT_BUDGET_CLI_BANNED_FLAGS,
  );
  if (!("workflow-id" in flags)) {
    throw new Error("missing --workflow-id");
  }
  const request: DevelopmentBudgetSetPolicyCliRequest = {
    workflowId: flags["workflow-id"]!,
  };
  if (flags["max-provider-invocations"] !== undefined) {
    request.maxProviderInvocationAttempts = parseExactPositiveIntegerFlag(
      flags["max-provider-invocations"],
      "max-provider-invocations",
    );
  }
  if (flags["max-total-tokens"] !== undefined) {
    request.maxTotalTokens = parseExactPositiveIntegerFlag(
      flags["max-total-tokens"],
      "max-total-tokens",
    );
  }
  if (flags["stop-threshold-percent"] !== undefined) {
    request.stopThresholdPercent = parseStopThresholdPercentFlag(
      flags["stop-threshold-percent"],
    );
  }
  if (
    request.maxProviderInvocationAttempts === undefined &&
    request.maxTotalTokens === undefined &&
    request.stopThresholdPercent === undefined
  ) {
    throw new Error(
      "set-policy requires --max-provider-invocations, --max-total-tokens, and/or --stop-threshold-percent",
    );
  }
  return request;
}

export function parseDevelopmentBudgetSyncDefaultsCliArgv(
  argv: string[],
): DevelopmentBudgetSyncDefaultsCliRequest {
  const flags = parseExactFlagPairs(
    argv,
    DEVELOPMENT_BUDGET_SYNC_DEFAULTS_ALLOWED_FLAGS,
    DEVELOPMENT_BUDGET_CLI_BANNED_FLAGS,
  );
  if (!("workflow-id" in flags)) {
    throw new Error("missing --workflow-id");
  }
  return { workflowId: flags["workflow-id"]! };
}
