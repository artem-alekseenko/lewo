/**
 * Trusted validation-command derivation for a Git-proven task definition.
 *
 * A model never supplies a command. Instead, the narrow declarative test
 * contract already present in a frozen Speckit task definition is translated
 * into one closed Cargo command. This avoids the old per-task sparse table:
 * a newly authored LEWO integration-test task receives the same authority as
 * every other task with the same declared test shape.
 *
 * This deliberately does not parse shell from task prose. Only this exact
 * structured declaration is recognized:
 *
 *   `backend/crates/lewo_tests/tests/<target>.rs` with `<filter>*` test functions
 *
 * Both values are restricted to Cargo target/filter identifier grammar before
 * interpolation into the closed command identity.
 */

import type { CanonicalTaskDefinitionV1 } from "../plan/types.js";

/** Nested LEWO Rust workspace manifest (must match cargo-grammar constant). */
const LEWO_BACKEND_MANIFEST_PATH = "backend/Cargo.toml" as const;

export const TASK_NAMED_COMMANDS_AUTHORITY_SCHEMA_VERSION =
  "task-named-commands/lewo-declarative-test-v1" as const;

const DECLARED_LEWO_INTEGRATION_TEST =
  /`backend\/crates\/lewo_tests\/tests\/([a-z][a-z0-9_]*)\.rs`\s+with\s+`([a-z][a-z0-9_]*)\*`\s+test functions/;

/**
 * Derive trusted validation commands from an immutable, digest-proven task.
 * The result is intentionally at most one exact test invocation: family
 * gates remain selected independently from changed paths.
 */
export function deriveTrustedTaskNamedCommands(input: {
  repositoryKey: string;
  definition: CanonicalTaskDefinitionV1;
}): readonly string[] {
  if (input.repositoryKey !== "lewo") {
    return Object.freeze([]) as readonly string[];
  }

  const match = DECLARED_LEWO_INTEGRATION_TEST.exec(input.definition.instruction);
  if (match === null) {
    return Object.freeze([]) as readonly string[];
  }

  const target = match[1]!;
  const filter = match[2]!;
  return Object.freeze([
    `cargo test --locked --manifest-path ${LEWO_BACKEND_MANIFEST_PATH} -p lewo_tests --test ${target} ${filter} -- --nocapture`,
  ]);
}

export const TASK_NAMED_COMMANDS_AUTHORITY_SOURCE =
  `${TASK_NAMED_COMMANDS_AUTHORITY_SCHEMA_VERSION}: exact Cargo test targets derived from Git-proven declarative integration-test contracts; backend Rust family gates via path selection in selectRequiredGates` as const;
