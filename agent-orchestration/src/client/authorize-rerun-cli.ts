import type { AuthorizeRerunRawRequest } from "./authorize-rerun.js";

/**
 * Exact CLI flag set for `workflow:rerun`.
 * `parseFlags` itself permits arbitrary keys; this command enforces a closed set.
 */
export const AUTHORIZE_RERUN_CLI_ALLOWED_FLAGS = [
  "repository-key",
  "task-key",
  "orchestration-policy-version",
  "policy-version",
] as const;

export type AuthorizeRerunCliFlag =
  (typeof AUTHORIZE_RERUN_CLI_ALLOWED_FLAGS)[number];

function parseFlags(argv: string[]): Record<string, string> {
  const out: Record<string, string> = {};
  for (let i = 0; i < argv.length; i += 1) {
    const token = argv[i];
    if (token === undefined || !token.startsWith("--")) {
      continue;
    }
    const key = token.slice(2);
    const value = argv[i + 1];
    if (value === undefined || value.startsWith("--")) {
      throw new Error(`missing value for --${key}`);
    }
    out[key] = value;
    i += 1;
  }
  return out;
}

/**
 * CLI/parser seam for authorizeRerun: parse argv and require the exact allowed
 * flag set. Unknown flags (including caller authority overrides) are rejected
 * before Temporal start.
 */
export function parseAuthorizeRerunCliArgv(
  argv: string[],
): AuthorizeRerunRawRequest {
  const flags = parseFlags(argv);
  const allowed = new Set<string>(AUTHORIZE_RERUN_CLI_ALLOWED_FLAGS);

  for (const key of Object.keys(flags)) {
    if (!allowed.has(key)) {
      throw new Error(`unknown flag --${key}`);
    }
  }
  for (const key of AUTHORIZE_RERUN_CLI_ALLOWED_FLAGS) {
    if (!(key in flags)) {
      throw new Error(`missing --${key}`);
    }
  }

  return {
    repositoryKey: flags["repository-key"]!,
    taskKey: flags["task-key"]!,
    orchestrationPolicyVersion: flags["orchestration-policy-version"]!,
    policyVersion: flags["policy-version"]!,
  };
}
