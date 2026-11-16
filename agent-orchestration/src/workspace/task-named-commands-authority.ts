/**
 * Trusted validation-command derivation for a Git-proven task definition.
 *
 * A model never supplies a command. Instead, the narrow declarative test
 * contract already present in a frozen Speckit task definition is translated
 * into one closed Cargo command. This avoids the old per-task sparse table:
 * a newly authored LEWO integration-test task receives the same authority as
 * every other task with the same declared test shape.
 *
 * This deliberately does not parse shell from task prose. It recognizes
 * closed declarations embedded in the immutable task definition plus a small
 * allowlisted set of semantic profiles for legacy task definitions:
 *
 *   `backend/crates/lewo_tests/tests/<target>.rs` with `<filter>*` test functions
 *
 *   (validation: cargo-test:<target>[:<filter>];
 *                cargo-package-test:<package>:<target>[:<filter>];
 *                cargo-package-filter:<package>:<filter>; ao-test-unit; tasks-generated-check; tasks-verify;
 *                docker-compose-build-app; record-image-digest; smoke-local-up)
 *
 * The latter is an explicit declarative validation contract. It is useful for
 * implementation tasks which require several integration suites or task-tool
 * checks but do not themselves create one conventionally named test file.
 * Neither form carries a shell command; all values are restricted before
 * interpolation into a closed command identity.
 */

import type { CanonicalTaskDefinitionV1 } from "../plan/types.js";
import { failBoundary } from "../storage/errors.js";

/** Nested LEWO Rust workspace manifest (must match cargo-grammar constant). */
const LEWO_BACKEND_MANIFEST_PATH = "backend/Cargo.toml" as const;

export const TASK_NAMED_COMMANDS_AUTHORITY_SCHEMA_VERSION =
  "task-named-commands/lewo-declarative-test-v6" as const;

const DECLARED_LEWO_INTEGRATION_TEST =
  /`backend\/crates\/lewo_tests\/tests\/([a-z][a-z0-9_]*)\.rs`\s+with\s+`([a-z][a-z0-9_]*)\*`\s+test functions/;

const VALIDATION_DECLARATION = /\(validation:\s*([^)]*)\)/g;
const SAFE_CARGO_TEST_TARGET = /^[a-z][a-z0-9_]*$/;
const SAFE_CARGO_TEST_FILTER = /^[a-z][a-z0-9_]*$/;
const MAX_DECLARED_VALIDATION_COMMANDS = 16;
// Closed package list: task text cannot select arbitrary Cargo packages or argv.
const DECLARABLE_TEST_PACKAGES = new Set(["lewo_tests", "account_policy", "api_runtime"]);

/**
 * Closed semantic profiles for legacy/frozen tasks authored before the
 * declarative validation annotation existed. These are deliberately narrow:
 * they recognize the task's required outcome, never arbitrary shell text.
 */
const TASK_VALIDATION_PROFILES: ReadonlyArray<{
  name: string;
  matches: RegExp;
  commands: readonly string[];
}> = Object.freeze([
  {
    name: "non-root-container-smoke",
    matches: /non-root application image[\s\S]*immutable image digest[\s\S]*smoke-local\.sh/i,
    commands: [
      "docker compose build app",
      "bash deploy/scripts/record-image-digest.sh",
      "bash deploy/scripts/smoke-local.sh --up",
    ],
  },
]);

const TASK_TOOL_COMMANDS: Readonly<Record<string, string>> = Object.freeze({
  "ao-test-unit": "npm --prefix agent-orchestration run test:unit",
  "ao-check": "npm --prefix agent-orchestration run check",
  "tasks-generated-check":
    "python3 scripts/tasks/generate-language-profile-onboarding-tasks.py --check",
  "tasks-verify":
    "python3 scripts/tasks/verify-language-profile-onboarding-tasks.py",
  "docker-compose-build-app": "docker compose build app",
  "record-image-digest": "bash deploy/scripts/record-image-digest.sh",
  "smoke-local-up": "bash deploy/scripts/smoke-local.sh --up",
});

/**
 * Derive trusted validation commands from an immutable, digest-proven task.
 * Explicit declarations can contain multiple commands. Family gates remain
 * selected independently from changed paths.
 */
export function deriveTrustedTaskNamedCommands(input: {
  repositoryKey: string;
  definition: CanonicalTaskDefinitionV1;
}): readonly string[] {
  if (input.repositoryKey !== "lewo") {
    return Object.freeze([]) as readonly string[];
  }

  const commands: string[] = [];
  const match = DECLARED_LEWO_INTEGRATION_TEST.exec(input.definition.instruction);
  if (match !== null) {
    const target = match[1]!;
    const filter = match[2]!;
    commands.push(
      `cargo test --locked --manifest-path ${LEWO_BACKEND_MANIFEST_PATH} -p lewo_tests --test ${target} ${filter} -- --nocapture`,
    );
  }

  const declarationMatches = [...input.definition.instruction.matchAll(VALIDATION_DECLARATION)];
  if (input.definition.instruction.includes("(validation:") && declarationMatches.length !== 1) {
    failBoundary(
      "orchestration_invariant_failed",
      "task validation declaration must occur exactly once and close with ')'",
    );
  }
  if (declarationMatches.length === 1) {
    const entries = declarationMatches[0]![1]!
      .split(";")
      .map((entry) => entry.trim());
    if (
      entries.length === 0 ||
      entries.length > MAX_DECLARED_VALIDATION_COMMANDS ||
      entries.some((entry) => entry.length === 0)
    ) {
      failBoundary(
        "orchestration_invariant_failed",
        "task validation declaration has an invalid command count",
      );
    }
    for (const entry of entries) {
      const taskToolCommand = Object.hasOwn(TASK_TOOL_COMMANDS, entry)
        ? TASK_TOOL_COMMANDS[entry]
        : undefined;
      if (taskToolCommand !== undefined) {
        commands.push(taskToolCommand);
        continue;
      }
      const packageTest = /^cargo-package-test:([a-z][a-z0-9_]*):([a-z][a-z0-9_]*)(?::([a-z][a-z0-9_]*))?$/.exec(entry);
      const packageFilter = /^cargo-package-filter:([a-z][a-z0-9_]*):([a-z][a-z0-9_]*)$/.exec(entry);
      if (packageTest !== null || packageFilter !== null) {
        const match = packageTest ?? packageFilter!;
        const packageName = match[1]!;
        if (!DECLARABLE_TEST_PACKAGES.has(packageName)) {
          failBoundary("orchestration_invariant_failed", "unsupported declared Cargo test package");
        }
        const selector = packageTest !== null
          ? ` --test ${packageTest[2]}${packageTest[3] === undefined ? "" : ` ${packageTest[3]}`}`
          : ` ${packageFilter![2]}`;
        commands.push(`cargo test --locked --manifest-path ${LEWO_BACKEND_MANIFEST_PATH} -p ${packageName}${selector} -- --nocapture`);
        continue;
      }
      const cargoMatch = /^cargo-test:([a-z][a-z0-9_]*)(?::([a-z][a-z0-9_]*))?$/.exec(entry);
      if (
        cargoMatch === null ||
        !SAFE_CARGO_TEST_TARGET.test(cargoMatch[1]!) ||
        (cargoMatch[2] !== undefined && !SAFE_CARGO_TEST_FILTER.test(cargoMatch[2]))
      ) {
        failBoundary(
          "orchestration_invariant_failed",
          `unsupported task validation declaration: ${entry}`,
        );
      }
      const target = cargoMatch[1]!;
      const filter = cargoMatch[2];
      commands.push(
        `cargo test --locked --manifest-path ${LEWO_BACKEND_MANIFEST_PATH} -p lewo_tests --test ${target}${filter === undefined ? "" : ` ${filter}`} -- --nocapture`,
      );
    }
  }

  // Backward compatibility for frozen tasks generated before validation
  // annotations were introduced. Profiles are closed, semantic matches; they
  // cannot interpolate or execute commands supplied by the task text.
  if (declarationMatches.length === 0) {
    for (const profile of TASK_VALIDATION_PROFILES) {
      if (profile.matches.test(input.definition.instruction)) {
        commands.push(...profile.commands);
        break;
      }
    }
  }

  return Object.freeze([...new Set(commands)]);
}

export const TASK_NAMED_COMMANDS_AUTHORITY_SOURCE =
  `${TASK_NAMED_COMMANDS_AUTHORITY_SCHEMA_VERSION}: exact Cargo test targets, task-tool gates, and explicitly allowlisted container smoke gates derived from Git-proven declarative validation contracts or closed legacy semantic profiles; backend Rust family gates via path selection in selectRequiredGates` as const;
