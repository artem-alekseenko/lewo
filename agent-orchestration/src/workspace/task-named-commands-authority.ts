/**
 * Trusted taskNamedCommands authority for production TaskContext (TA020).
 *
 * Security meaning (unchanged from TA011):
 *   commands come from repository/config authority,
 *   never from caller / model / task prose parsing.
 *
 * Current LEWO product authority:
 *   There is no per-task named-command registry in repository config.
 *   The accepted TA009 validation policy permits an empty
 *   `taskNamedCommands` list: path-family gates (and `git diff --check`)
 *   are selected independently by `selectRequiredGates`.
 *
 * Do NOT invent command names from Speckit instruction text.
 * Do NOT parse shell from task bodies.
 */

export const TASK_NAMED_COMMANDS_AUTHORITY_SCHEMA_VERSION =
  "task-named-commands/empty-v1" as const;

/**
 * Resolve trusted named-command identities for a proven task.
 * Returns the explicit empty list under empty-v1 authority.
 */
export function resolveTrustedTaskNamedCommands(_input: {
  repositoryKey: string;
  taskKey: string;
  agentPolicyVersion: string;
}): readonly string[] {
  // empty-v1: no per-task mapping configured; empty is the trusted default.
  return Object.freeze([]) as readonly string[];
}

export const TASK_NAMED_COMMANDS_AUTHORITY_SOURCE =
  `${TASK_NAMED_COMMANDS_AUTHORITY_SCHEMA_VERSION}: no per-task registry; empty list permitted by TA009 path-gate selection` as const;
