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
 *                cargo-package-filter:<package>:<filter>; ao-test-unit; ao-check;
 *                tasks-generated-check; tasks-verify;
 *                docker-compose-build-app; record-image-digest; smoke-local-up)
 *
 * Campaigns that freeze ordinary-checks authority also accept the fixed web
 * identities web-typecheck, web-test-unit, web-build, and web-browser, the
 * fixed orchestrator identity ao-typecheck, and the fixed Cargo family
 * identities cargo-fmt-check, cargo-check, cargo-clippy, and
 * cargo-workspace-test, plus quickstart-run. Those identities have no parameters. Legacy
 * campaigns do not accept any of these ordinary-checks identities.
 *
 * Those campaigns may also freeze a bounded `(scope: path; path)` declaration.
 * Admission runs the existing gate resolver on those paths and rejects the
 * plan when the validation declaration omits a fixed ordinary check that
 * scope requires. Paths are exact repo-relative entries, not prose and not
 * a glob. A directory prefix also requires checks that descendants of that
 * prefix can select. A leading-dot name and a file-like suffix can still be
 * a directory (`backend/crates/.example`, `backend/crates/example.ts`,
 * `web/README.md` when that path is a tree), so those scopes contribute
 * descendant witnesses. A web path whose basename has a recognized file
 * suffix is an exact file only when the frozen commit proves it is a
 * regular blob. A backend `.rs` file or Cargo family manifest stays an
 * exact file. Absence of the scope declaration does not invent obligations.
 *
 * The latter is an explicit declarative validation contract. It is useful for
 * implementation tasks which require several integration suites or task-tool
 * checks but do not themselves create one conventionally named test file.
 * Neither form carries a shell command; all values are restricted before
 * interpolation into a closed command identity.
 */

import {
  readFrozenRepoPathKind,
  type FrozenRepoPathKind,
} from "../plan/git-plan-source.js";
import type { CanonicalTaskDefinitionV1 } from "../plan/types.js";
import { failBoundary, isOrchestrationBoundaryError } from "../storage/errors.js";
import { isOrdinaryChecksVerificationAuthority } from "../plan/verification-authority.js";
import { LEWO_BACKEND_RUST_FAMILY_COMMANDS } from "../validation/cargo-grammar.js";
import {
  isSafeRepoRelativePath,
  QUICKSTART_RUN_COMMAND,
  resolveRequiredCommandIdentity,
  selectRequiredGates,
  WEB_BROWSER_COMMAND,
  WEB_BUILD_COMMAND,
  WEB_FIREBASE_SESSION_COMMAND,
  WEB_TYPECHECK_COMMAND,
  WEB_UNIT_COMMAND,
} from "../validation/gates.js";

/** Nested LEWO Rust workspace manifest (must match cargo-grammar constant). */
const LEWO_BACKEND_MANIFEST_PATH = "backend/Cargo.toml" as const;

export const TASK_NAMED_COMMANDS_AUTHORITY_SCHEMA_VERSION =
  "task-named-commands/lewo-declarative-test-v6" as const;

export const ORDINARY_CHECKS_TASK_NAMED_COMMANDS_AUTHORITY_SCHEMA_VERSION =
  "task-named-commands/lewo-declarative-test-v7" as const;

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

const LEGACY_TASK_TOOL_COMMANDS: Readonly<Record<string, string>> = Object.freeze({
  "ao-test-unit": "npm --prefix agent-orchestration run test:unit",
  "ao-check": "npm --prefix agent-orchestration run check",
  "tasks-generated-check":
    "python3 scripts/tasks/generate-language-profile-onboarding-tasks.py --check",
  "tasks-verify":
    "python3 scripts/tasks/verify-language-profile-onboarding-tasks.py",
  "docker-compose-build-app": "docker compose build app",
  "python3 -m unittest deploy.scripts.test_account_policy_packaging":
    "python3 -m unittest deploy.scripts.test_account_policy_packaging",
  "python3 -m unittest deploy.scripts.test_ci_production_promotion":
    "python3 -m unittest deploy.scripts.test_ci_production_promotion",
  "record-image-digest": "bash deploy/scripts/record-image-digest.sh",
  "smoke-local-up": "bash deploy/scripts/smoke-local.sh --up",
});

const AO_TYPECHECK_COMMAND = "npm --prefix agent-orchestration run typecheck";

function lewoBackendFamilyCommand(prefix: string): string {
  const command = LEWO_BACKEND_RUST_FAMILY_COMMANDS.find((entry) =>
    entry.startsWith(prefix),
  );
  if (command === undefined) {
    failBoundary(
      "orchestration_invariant_failed",
      `missing LEWO backend family command: ${prefix}`,
    );
  }
  return command;
}

const CARGO_FMT_CHECK_COMMAND = lewoBackendFamilyCommand("cargo fmt ");
const CARGO_CHECK_COMMAND = lewoBackendFamilyCommand("cargo check ");
const CARGO_CLIPPY_COMMAND = lewoBackendFamilyCommand("cargo clippy ");
const CARGO_WORKSPACE_TEST_COMMAND = lewoBackendFamilyCommand("cargo test ");

const ORDINARY_CHECKS_TASK_TOOL_COMMANDS: Readonly<Record<string, string>> =
  Object.freeze({
    ...LEGACY_TASK_TOOL_COMMANDS,
    "ao-typecheck": AO_TYPECHECK_COMMAND,
    "web-typecheck": WEB_TYPECHECK_COMMAND,
    "web-test-unit": WEB_UNIT_COMMAND,
    "web-build": WEB_BUILD_COMMAND,
    "web-browser": WEB_BROWSER_COMMAND,
    "web-browser-firebase-session": WEB_FIREBASE_SESSION_COMMAND,
    "cargo-fmt-check": CARGO_FMT_CHECK_COMMAND,
    "cargo-check": CARGO_CHECK_COMMAND,
    "cargo-clippy": CARGO_CLIPPY_COMMAND,
    "cargo-workspace-test": CARGO_WORKSPACE_TEST_COMMAND,
    "quickstart-run": QUICKSTART_RUN_COMMAND,
  });

/**
 * Command identities a bounded scope can require. The key is the resolver's
 * command identity; the value is the closed declaration token. Policy,
 * contracts, and `git diff --check` are not ordinary-check tokens.
 */
const ORDINARY_CHECK_TOKEN_BY_COMMAND: ReadonlyMap<string, string> = new Map(
  Object.entries(ORDINARY_CHECKS_TASK_TOOL_COMMANDS).map(([token, command]) => [
    command,
    token,
  ]),
);
if (
  ORDINARY_CHECK_TOKEN_BY_COMMAND.size !==
  Object.keys(ORDINARY_CHECKS_TASK_TOOL_COMMANDS).length
) {
  failBoundary(
    "orchestration_invariant_failed",
    "ordinary check command identities must be unique",
  );
}

/**
 * Descendant paths the existing web predicates already understand. A
 * directory scope includes a witness only when that witness is under the
 * declared prefix, then the existing resolver decides the check.
 */
const WEB_DIRECTORY_WITNESSES = [
  "web/src/witness.ts",
  "web/public/witness.svg",
  "web/public/witness.ts",
  "web/tests/witness.ts",
  "web/tests/e2e/witness.ts",
  "web/playwright.config.ts",
  "web/vite-playwright-origin.ts",
  "web/package.json",
  "web/package-lock.json",
  "web/vite.config.ts",
  "web/hashed-static-shell-service-worker.ts",
  "web/index.html",
  "web/tsconfig.json",
  "web/tsconfig.app.json",
] as const;

const SCOPE_DECLARATION = /\(scope:\s*([^)]*)\)/g;
const MAX_DECLARED_SCOPE_PATHS = 16;
const MAX_SCOPE_PATH_LENGTH = 240;

function taskToolCommands(
  verificationAuthority: string | undefined,
): Readonly<Record<string, string>> {
  if (verificationAuthority === undefined) {
    return LEGACY_TASK_TOOL_COMMANDS;
  }
  if (isOrdinaryChecksVerificationAuthority(verificationAuthority)) {
    return ORDINARY_CHECKS_TASK_TOOL_COMMANDS;
  }
  failBoundary(
    "orchestration_invariant_failed",
    "unsupported verification authority",
  );
}

/**
 * Derive trusted validation commands from an immutable, digest-proven task.
 * Explicit declarations can contain multiple commands. Family gates remain
 * selected independently from changed paths.
 */
export function deriveTrustedTaskNamedCommands(input: {
  repositoryKey: string;
  definition: CanonicalTaskDefinitionV1;
  verificationAuthority?: string;
}): readonly string[] {
  if (input.repositoryKey !== "lewo") {
    return Object.freeze([]) as readonly string[];
  }
  const commandsForAuthority = taskToolCommands(input.verificationAuthority);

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
      const taskToolCommand = Object.hasOwn(commandsForAuthority, entry)
        ? commandsForAuthority[entry]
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

export const ORDINARY_CHECKS_TASK_NAMED_COMMANDS_AUTHORITY_SOURCE =
  `${ORDINARY_CHECKS_TASK_NAMED_COMMANDS_AUTHORITY_SCHEMA_VERSION}: exact Cargo test targets, fixed web, Cargo family, and orchestrator task-tool gates, and explicitly allowlisted container smoke gates derived from Git-proven declarative validation contracts or closed legacy semantic profiles; web, orchestrator, and backend Rust family gates via path selection in selectRequiredGates; ordinary-checks admission rejects fixed checks omitted from a bounded scope declaration, including descendant checks for a directory scope; a web path with a file suffix is an exact file only when the frozen revision proves a regular blob` as const;

export function taskNamedCommandsAuthoritySource(
  verificationAuthority: string | undefined,
): string {
  if (verificationAuthority === undefined) {
    return TASK_NAMED_COMMANDS_AUTHORITY_SOURCE;
  }
  if (isOrdinaryChecksVerificationAuthority(verificationAuthority)) {
    return ORDINARY_CHECKS_TASK_NAMED_COMMANDS_AUTHORITY_SOURCE;
  }
  failBoundary(
    "orchestration_invariant_failed",
    "unsupported verification authority",
  );
}

export interface PlanDeclaredCheckFailure {
  readonly taskKey: string;
  readonly sourceTaskId: string;
  readonly notes: string;
}

function boundedAdmissionNote(message: string): string {
  const singleLine = message
    .replace(/[\u0000-\u001f\u007f]/g, " ")
    .replace(/\s+/g, " ")
    .trim();
  return singleLine.length <= 400 ? singleLine : singleLine.slice(0, 400);
}

type DeclaredScope =
  | { readonly kind: "absent" }
  | { readonly kind: "invalid"; readonly notes: string }
  | { readonly kind: "paths"; readonly paths: readonly string[] };

/**
 * Web suffixes the existing predicates already classify. A path with one of
 * these suffixes is an exact file only when frozen Git evidence proves a
 * regular blob. A tree, symlink, missing path, or absent evidence is a
 * directory, so descendant witnesses are required. This is not a check catalog.
 */
const WEB_EXACT_FILE_SUFFIXES: ReadonlySet<string> = new Set([
  "css",
  "html",
  "js",
  "json",
  "lock",
  "md",
  "mjs",
  "svg",
  "ts",
  "tsx",
  "vue",
]);

/**
 * Suffixes that stay exact files outside the web and backend trees. Backend
 * leaves are decided by {@link isBackendExactFileSegment} instead, because a
 * file-like suffix such as `example.ts` can be a directory of Rust sources.
 */
const OTHER_EXACT_FILE_SUFFIXES: ReadonlySet<string> = new Set([
  ...WEB_EXACT_FILE_SUFFIXES,
  "rs",
  "toml",
]);

function scopeBasename(scopePath: string): string {
  const slash = scopePath.lastIndexOf("/");
  return slash === -1 ? scopePath : scopePath.slice(slash + 1);
}

/**
 * Backend leaves the existing Rust predicate already matches. Any other
 * backend name, including `example.ts` and `example.toml`, can be a
 * directory and must cover descendant Cargo checks.
 */
function isBackendExactFileSegment(segment: string): boolean {
  if (segment.endsWith(".rs")) {
    return true;
  }
  return (
    segment === "Cargo.toml" ||
    segment === "Cargo.lock" ||
    segment === "rust-toolchain.toml" ||
    segment === "rustfmt.toml" ||
    segment === "clippy.toml"
  );
}

export interface FrozenScopeRepository {
  readonly repositoryRoot: string;
  readonly planSourceRevision: string;
}

type ScopePathKind = FrozenRepoPathKind | "unproven";

/**
 * A directory scope is every declared path that is not one exact file.
 * Extension-less names (`web`, `backend`) are directories. A leading-dot
 * name (`.example`) is a directory. Under `backend/`, only a `.rs` file or
 * a Cargo family manifest stays exact. Under `web/`, a recognized file
 * suffix stays exact only when {@link scopePathKind} is `file`.
 */
function isDirectoryScopePath(scopePath: string, kind: ScopePathKind): boolean {
  const segment = scopeBasename(scopePath);
  if (segment.startsWith(".")) {
    return true;
  }
  const dot = segment.lastIndexOf(".");
  if (dot === -1) {
    return true;
  }
  const suffix = segment.slice(dot + 1);
  if (scopePath === "backend" || scopePath.startsWith("backend/")) {
    return !isBackendExactFileSegment(segment);
  }
  if (scopePath === "web" || scopePath.startsWith("web/")) {
    if (!WEB_EXACT_FILE_SUFFIXES.has(suffix)) {
      return true;
    }
    return kind !== "file";
  }
  return !OTHER_EXACT_FILE_SUFFIXES.has(suffix);
}

function webFileLikeScope(scopePath: string): boolean {
  if (!(scopePath === "web" || scopePath.startsWith("web/"))) {
    return false;
  }
  const segment = scopeBasename(scopePath);
  if (segment.startsWith(".")) {
    return false;
  }
  const dot = segment.lastIndexOf(".");
  if (dot === -1) {
    return false;
  }
  return WEB_EXACT_FILE_SUFFIXES.has(segment.slice(dot + 1));
}

function scopeKindLookup(
  evidence: FrozenScopeRepository | undefined,
): (scopePath: string) => ScopePathKind {
  if (evidence === undefined) {
    return () => "unproven";
  }
  const cache = new Map<string, FrozenRepoPathKind>();
  return (scopePath: string) => {
    if (!webFileLikeScope(scopePath)) {
      return "unproven";
    }
    const cached = cache.get(scopePath);
    if (cached !== undefined) {
      return cached;
    }
    const kind = readFrozenRepoPathKind({
      repositoryRoot: evidence.repositoryRoot,
      planSourceRevision: evidence.planSourceRevision,
      repoPath: scopePath,
    });
    cache.set(scopePath, kind);
    return kind;
  };
}

function pushUnique(target: string[], seen: Set<string>, candidate: string): void {
  if (seen.has(candidate)) {
    return;
  }
  seen.add(candidate);
  target.push(candidate);
}

/**
 * File scopes stay exact. Directory scopes add descendant witnesses that
 * the existing resolver already classifies, so admission requires every
 * ordinary check a later change inside that prefix can select.
 */
function changedPathsForDeclaredScope(
  paths: readonly string[],
  kindOf: (scopePath: string) => ScopePathKind,
): readonly string[] {
  const expanded: string[] = [];
  const seen = new Set<string>();
  for (const scopePath of paths) {
    pushUnique(expanded, seen, scopePath);
    if (!isDirectoryScopePath(scopePath, kindOf(scopePath))) {
      continue;
    }
    if (scopePath === "web" || scopePath.startsWith("web/")) {
      for (const witness of WEB_DIRECTORY_WITNESSES) {
        if (witness.startsWith(`${scopePath}/`)) {
          pushUnique(expanded, seen, witness);
        }
      }
      pushUnique(expanded, seen, `${scopePath}/witness.ts`);
      pushUnique(expanded, seen, `${scopePath}/witness.css`);
    }
    if (scopePath === "backend" || scopePath.startsWith("backend/")) {
      pushUnique(expanded, seen, `${scopePath}/witness.rs`);
      pushUnique(expanded, seen, `${scopePath}/Cargo.toml`);
    }
  }
  return expanded;
}

/**
 * Closed `(scope: path; path)` metadata. Exact repo-relative paths only.
 * Missing the declaration means no path-derived obligation. A present but
 * unbounded or unsafe declaration fails closed.
 */
function parseDeclaredScopePaths(instruction: string): DeclaredScope {
  const matches = [...instruction.matchAll(SCOPE_DECLARATION)];
  if (instruction.includes("(scope:") && matches.length !== 1) {
    return {
      kind: "invalid",
      notes: "task scope declaration must occur exactly once and close with ')'",
    };
  }
  if (matches.length === 0) {
    return { kind: "absent" };
  }
  const entries = matches[0]![1]!.split(";").map((entry) => entry.trim());
  if (
    entries.length === 0 ||
    entries.length > MAX_DECLARED_SCOPE_PATHS ||
    entries.some((entry) => entry.length === 0)
  ) {
    return {
      kind: "invalid",
      notes: "task scope declaration has an invalid path count",
    };
  }
  const paths: string[] = [];
  const seen = new Set<string>();
  for (const entry of entries) {
    if (
      entry.length > MAX_SCOPE_PATH_LENGTH ||
      !isSafeRepoRelativePath(entry)
    ) {
      return {
        kind: "invalid",
        notes: `unsupported task scope path: ${entry.slice(0, 120)}`,
      };
    }
    if (!seen.has(entry)) {
      seen.add(entry);
      paths.push(entry);
    }
  }
  return { kind: "paths", paths };
}

function collectOmittedScopeCheckFailures(input: {
  repositoryKey: string;
  verificationAuthority: string;
  definition: CanonicalTaskDefinitionV1;
  declaredCommands: readonly string[];
  paths: readonly string[];
  kindOf: (scopePath: string) => ScopePathKind;
}): PlanDeclaredCheckFailure[] {
  const selection = selectRequiredGates({
    repositoryKey: input.repositoryKey,
    changedPaths: changedPathsForDeclaredScope(input.paths, input.kindOf),
    taskNamedCommands: [],
    verificationAuthority: input.verificationAuthority,
  });
  const failures: PlanDeclaredCheckFailure[] = [];
  for (const unresolved of selection.unresolvedRequired) {
    failures.push({
      taskKey: input.definition.taskKey,
      sourceTaskId: input.definition.sourceTaskId,
      notes:
        `unresolved scope-required check ${JSON.stringify(unresolved.commandIdentity)}: ` +
        boundedAdmissionNote(unresolved.notes),
    });
  }
  const declared = new Set(input.declaredCommands);
  const scopeList = input.paths.join(", ");
  for (const gate of selection.gates) {
    const label = ORDINARY_CHECK_TOKEN_BY_COMMAND.get(gate.commandIdentity);
    if (label === undefined || declared.has(gate.commandIdentity)) {
      continue;
    }
    failures.push({
      taskKey: input.definition.taskKey,
      sourceTaskId: input.definition.sourceTaskId,
      notes: boundedAdmissionNote(
        `omitted mandatory check ${label} (${gate.commandIdentity}); ` +
          `bounded scope ${scopeList} requires it and the task validation declaration does not list it`,
      ),
    });
  }
  return failures;
}

/**
 * Resolve every frozen task declaration through the existing command
 * authority. The task definition text is the check manifest: unknown or
 * non-executable mandatory checks are admission failures. When ordinary-checks
 * authority is frozen, a bounded scope declaration is compared with the
 * existing gate resolver and an omitted fixed check fails the same way.
 * Directory scopes include descendant checks. Cargo family checks use the
 * closed parameter-free identities.
 * Non-`lewo` repositories keep the existing empty derivation.
 */
export function collectPlanDeclaredCheckFailures(input: {
  repositoryKey: string;
  definitions: readonly CanonicalTaskDefinitionV1[];
  verificationAuthority: string;
  /**
   * Frozen commit used to distinguish a web file from a directory whose
   * name has a file suffix. Absent evidence fails closed: those paths are
   * directories. Working-tree bytes are never read.
   */
  frozenScopeRepository?: FrozenScopeRepository;
}): readonly PlanDeclaredCheckFailure[] {
  if (!isOrdinaryChecksVerificationAuthority(input.verificationAuthority)) {
    failBoundary(
      "orchestration_invariant_failed",
      "plan declared-check admission requires ordinary-checks verification authority",
    );
  }
  if (input.repositoryKey !== "lewo") {
    return Object.freeze([]);
  }
  const kindOf = scopeKindLookup(input.frozenScopeRepository);
  const failures: PlanDeclaredCheckFailure[] = [];
  for (const definition of input.definitions) {
    let commands: readonly string[];
    try {
      commands = deriveTrustedTaskNamedCommands({
        repositoryKey: input.repositoryKey,
        definition,
        verificationAuthority: input.verificationAuthority,
      });
    } catch (error) {
      if (!isOrchestrationBoundaryError(error)) {
        throw error;
      }
      failures.push({
        taskKey: definition.taskKey,
        sourceTaskId: definition.sourceTaskId,
        notes: `unknown or invalid mandatory check: ${boundedAdmissionNote(error.message)}`,
      });
      continue;
    }
    for (const command of commands) {
      const resolved = resolveRequiredCommandIdentity(command);
      if (resolved.kind === "unresolved") {
        failures.push({
          taskKey: definition.taskKey,
          sourceTaskId: definition.sourceTaskId,
          notes:
            `unresolved mandatory check ${JSON.stringify(command)}: ` +
            boundedAdmissionNote(resolved.unresolved.notes),
        });
      }
    }
    const scope = parseDeclaredScopePaths(definition.instruction);
    if (scope.kind === "invalid") {
      failures.push({
        taskKey: definition.taskKey,
        sourceTaskId: definition.sourceTaskId,
        notes: `invalid bounded scope: ${boundedAdmissionNote(scope.notes)}`,
      });
      continue;
    }
    if (scope.kind === "paths") {
      failures.push(
        ...collectOmittedScopeCheckFailures({
          repositoryKey: input.repositoryKey,
          verificationAuthority: input.verificationAuthority,
          definition,
          declaredCommands: commands,
          paths: scope.paths,
          kindOf,
        }),
      );
    }
  }
  return Object.freeze(failures);
}
