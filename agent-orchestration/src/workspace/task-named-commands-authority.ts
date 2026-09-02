/**
 * Trusted taskNamedCommands authority for production TaskContext (TA020 / TA027).
 *
 * Security meaning (unchanged from TA011):
 *   commands come from repository/config authority,
 *   never from caller / model / task prose parsing.
 *
 * TA027 authority model:
 *   - Sparse per-task additions under `task-named-commands/lewo-sparse-v1`
 *   - Generic backend Rust family gates are selected by changed-path family
 *     in `selectRequiredGates` (not listed here for every task)
 *   - Tasks without a sparse entry still receive `[]` here; that does NOT
 *     mean validation runs only `git diff --check` when Rust paths changed
 *
 * Do NOT invent command names from Speckit instruction text.
 * Do NOT parse shell from task bodies.
 */

/** Nested LEWO Rust workspace manifest (must match cargo-grammar constant). */
const LEWO_BACKEND_MANIFEST_PATH = "backend/Cargo.toml" as const;

export const TASK_NAMED_COMMANDS_AUTHORITY_SCHEMA_VERSION =
  "task-named-commands/lewo-sparse-v1" as const;

/**
 * Sparse trusted per-task command identities (repositoryKey → taskKey → cmds).
 * Only exact integration/filter targets that path-family selection must not invent.
 */
const LEWO_SPARSE_TASK_NAMED_COMMANDS: Readonly<
  Record<string, readonly string[]>
> = Object.freeze({
  t100: Object.freeze([
    `cargo test --locked --manifest-path ${LEWO_BACKEND_MANIFEST_PATH} -p lewo_tests --test profile_audit_outbox_t100 --no-run`,
    `cargo clippy --locked --manifest-path ${LEWO_BACKEND_MANIFEST_PATH} -p lewo_tests --test profile_audit_outbox_t100 -- -D warnings`,
    `cargo test --locked --manifest-path ${LEWO_BACKEND_MANIFEST_PATH} -p lewo_tests --test profile_audit_outbox_t100 -- --nocapture`,
  ]),
  // T111's acceptance is PostgreSQL-backed. The generic Rust family gates
  // prove compilation/linting but cannot prove first-save behavior.
  t111: Object.freeze([
    `cargo test --locked --manifest-path ${LEWO_BACKEND_MANIFEST_PATH} -p lewo_tests --test profile_first_save -- --test-threads=1`,
  ]),
});

/**
 * Resolve trusted named-command identities for a proven task.
 * Returns sparse additions when configured; otherwise the explicit empty list.
 */
export function resolveTrustedTaskNamedCommands(input: {
  repositoryKey: string;
  taskKey: string;
  agentPolicyVersion: string;
}): readonly string[] {
  void input.agentPolicyVersion;
  if (input.repositoryKey !== "lewo") {
    return Object.freeze([]) as readonly string[];
  }
  const sparse = LEWO_SPARSE_TASK_NAMED_COMMANDS[input.taskKey];
  if (sparse === undefined) {
    return Object.freeze([]) as readonly string[];
  }
  return sparse;
}

export const TASK_NAMED_COMMANDS_AUTHORITY_SOURCE =
  `${TASK_NAMED_COMMANDS_AUTHORITY_SCHEMA_VERSION}: sparse per-task additions; backend Rust family gates via path selection in selectRequiredGates` as const;

/** Test/helper: list sparse task keys with explicit trusted additions. */
export function listSparseTaskNamedCommandKeys(
  repositoryKey: string,
): readonly string[] {
  if (repositoryKey !== "lewo") {
    return [];
  }
  return Object.freeze(Object.keys(LEWO_SPARSE_TASK_NAMED_COMMANDS).sort());
}
