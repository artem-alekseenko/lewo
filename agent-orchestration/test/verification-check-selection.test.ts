/**
 * T002 — fixed web check identities, path selection, orchestrator unit gate,
 * and plan-wide admission of declared checks before a model starts.
 */

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { describe, it } from "node:test";
import { SUPPORTED_ORCHESTRATION_POLICY_VERSION } from "../src/contracts/enums.js";
import { startDevelopmentRunWorkflow } from "../src/client/start-development-run.js";
import { loadAuthorizedRerunBaseAuthority } from "../src/client/rerun-base-authority.js";
import { parseSpeckitTasksMarkdown } from "../src/plan/parse-speckit.js";
import type { CanonicalTaskDefinitionV1 } from "../src/plan/types.js";
import { LEWO_BACKEND_RUST_FAMILY_COMMANDS } from "../src/validation/cargo-grammar.js";
import {
  relevantWebCommandIdentities,
  resolveRequiredCommandIdentity,
  selectRequiredGates,
  WEB_BROWSER_COMMAND,
  WEB_BUILD_COMMAND,
  WEB_FIREBASE_SESSION_COMMAND,
  WEB_TYPECHECK_COMMAND,
  WEB_UNIT_COMMAND,
} from "../src/validation/gates.js";
import { bindTrustedPlan } from "../src/plan/bind.js";
import {
  ORDINARY_CHECKS_VERIFICATION_AUTHORITY,
  verificationAuthorityFields,
} from "../src/plan/verification-authority.js";
import { admitBoundPlanDeclaredChecks } from "../src/workspace/plan-declared-check-admission.js";
import {
  collectPlanDeclaredCheckFailures,
  deriveTrustedTaskNamedCommands,
} from "../src/workspace/task-named-commands-authority.js";
import { isOrchestrationBoundaryError } from "../src/storage/errors.js";
import { agentOrchestrationRoot } from "./helpers/package-paths.js";
import { proveTestRuntimeFreshness } from "./helpers/ta026-runtime-freshness.js";

const SHELL_META = /[;&|`$<>]/;
const PLAN_LOCATOR = "specs/demo/tasks.md";
const POLICY = {
  orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
  policyVersion: "1.0.0",
} as const;
const ORDINARY = {
  verificationAuthority: ORDINARY_CHECKS_VERIFICATION_AUTHORITY,
} as const;

function definition(
  taskKey: string,
  sourceTaskId: string,
  instruction: string,
  dependsOn: readonly string[] = [],
): CanonicalTaskDefinitionV1 {
  return {
    schemaVersion: "task-definition/speckit-v1",
    taskKey,
    sourceTaskId,
    parallelizable: false,
    story: null,
    instruction,
    dependsOn,
  };
}

function assertArgvHasNoShell(command: string): void {
  const resolved = resolveRequiredCommandIdentity(command);
  assert.equal(resolved.kind, "resolved", command);
  if (resolved.kind !== "resolved") {
    return;
  }
  assert.equal(SHELL_META.test(command), false, command);
  for (const token of resolved.gate.argv) {
    assert.equal(SHELL_META.test(token), false, token);
  }
  assert.notEqual(resolved.gate.argv[0], "sh");
  assert.notEqual(resolved.gate.argv[0], "bash");
}

it("selects the fixed quickstart integration command from a frozen task", () => {
  const commands = deriveTrustedTaskNamedCommands({
    repositoryKey: "lewo",
    ...ORDINARY,
    definition: definition("t003", "T003", "Verify the filters (validation: quickstart-run)"),
  });
  const selection = selectRequiredGates({
    repositoryKey: "lewo",
    ...ORDINARY,
    changedPaths: [],
    taskNamedCommands: commands,
  });

  assert.deepEqual(selection.unresolvedRequired, []);
  assert.deepEqual(selection.gates.find(({ id }) => id === "quickstart-run")?.argv, [
    "bash", "deploy/scripts/verify-quickstart-filters.sh", "--run",
  ]);
  assert.equal(
    resolveRequiredCommandIdentity("bash deploy/scripts/verify-quickstart-filters.sh --run extra").kind,
    "unresolved",
  );
});

function runGit(cwd: string, args: string[]): string {
  const result = spawnSync("git", args, { cwd, encoding: "utf8" });
  assert.equal(result.status, 0, result.stderr || result.stdout);
  return (result.stdout ?? "").trim();
}

function commitPlan(repoRoot: string, markdown: string): string {
  const abs = path.join(repoRoot, PLAN_LOCATOR);
  fs.mkdirSync(path.dirname(abs), { recursive: true });
  fs.writeFileSync(abs, markdown, "utf8");
  runGit(repoRoot, ["add", "-A"]);
  runGit(repoRoot, ["commit", "-m", "plan"]);
  return runGit(repoRoot, ["rev-parse", "HEAD"]);
}

function makeRepo(): string {
  const repoRoot = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-t002-checks-"));
  runGit(repoRoot, ["init"]);
  runGit(repoRoot, ["config", "user.email", "t002@example.test"]);
  runGit(repoRoot, ["config", "user.name", "T002"]);
  runGit(repoRoot, ["checkout", "-b", "main"]);
  return repoRoot;
}

function writeRepoFile(repoRoot: string, repoPath: string, content: string): void {
  const abs = path.join(repoRoot, repoPath);
  fs.mkdirSync(path.dirname(abs), { recursive: true });
  fs.writeFileSync(abs, content, "utf8");
}

function writeExactWebFiles(repoRoot: string): void {
  writeRepoFile(repoRoot, "web/README.md", "# docs\n");
  writeRepoFile(repoRoot, "web/src/app/main.ts", "export {}\n");
  writeRepoFile(repoRoot, "web/public/icon.svg", "<svg/>\n");
  writeRepoFile(repoRoot, "web/tests/e2e/onboarding.spec.ts", "test\n");
}

const VALID_PLAN = `# Tasks

## Phase 1: Checks

- [ ] T001 Fixed web checks (validation: web-typecheck; web-test-unit; web-build; web-browser) (depends: none)
- [ ] T002 Orchestrator unit (validation: ao-test-unit) (depends: T001)
`;

const UNKNOWN_LATER_TASK_PLAN = `# Tasks

## Phase 1: Checks

- [ ] T001 Fixed web checks (validation: web-typecheck) (depends: none)
- [ ] T002 Unknown mandatory check (validation: web-not-a-check) (depends: T001)
`;

const OMITTED_LATER_TASK_PLAN = `# Tasks

## Phase 1: Checks

- [ ] T001 Docs scope (validation: web-typecheck) (scope: web/README.md) (depends: none)
- [ ] T002 Web source with no checks (scope: web/src/app/main.ts) (depends: T001)
`;

const COVERED_SCOPE_PLAN = `# Tasks

## Phase 1: Checks

- [ ] T001 Docs scope (validation: web-typecheck) (scope: web/README.md) (depends: none)
- [ ] T002 Web source covered (validation: web-typecheck; web-test-unit; web-build) (scope: web/src/app/main.ts) (depends: T001)
`;

const OMITTED_RUST_LATER_TASK_PLAN = `# Tasks

## Phase 1: Checks

- [ ] T001 Fixed web checks (validation: web-typecheck) (depends: none)
- [ ] T002 Rust source with no checks (scope: backend/crates/lewo_tests/src/lib.rs) (depends: T001)
`;

const OMITTED_FILE_LIKE_WEB_DIRECTORY_PLAN = `# Tasks

## Phase 1: Checks

- [ ] T001 Fixed web checks (validation: web-typecheck) (depends: none)
- [ ] T002 File-like web directory (scope: web/README.md) (depends: T001)
`;

const COVERED_FILE_LIKE_WEB_DIRECTORY_PLAN = `# Tasks

## Phase 1: Checks

- [ ] T001 Fixed web checks (validation: web-typecheck) (depends: none)
- [ ] T002 Covered file-like web directory (validation: web-typecheck; web-test-unit) (scope: web/README.md) (depends: T001)
`;

const OMITTED_DOTTED_RUST_DIRECTORY_PLAN = `# Tasks

## Phase 1: Checks

- [ ] T001 Fixed web checks (validation: web-typecheck) (depends: none)
- [ ] T002 Dotted Rust directory with no checks (scope: backend/crates/example.v2) (depends: T001)
`;

const CARGO_FAMILY_TOKENS = [
  "cargo-fmt-check",
  "cargo-check",
  "cargo-clippy",
  "cargo-workspace-test",
] as const;

function omittedCheckIds(
  instruction: string,
  frozenScopeRepository?: { repositoryRoot: string; planSourceRevision: string },
): string[] {
  return collectPlanDeclaredCheckFailures({
    repositoryKey: "lewo",
    ...ORDINARY,
    ...(frozenScopeRepository === undefined ? {} : { frozenScopeRepository }),
    definitions: [definition("t009", "T009", instruction)],
  }).map((failure) => failure.notes.match(/omitted mandatory check (\S+)/)?.[1] ?? "");
}

describe("T002 check selection", () => {
  it("declares fixed web identities as argv without a shell or script parameter", () => {
    const commands = deriveTrustedTaskNamedCommands({
      repositoryKey: "lewo",
      ...ORDINARY,
      definition: definition(
        "t001",
        "T001",
        "web (validation: web-typecheck; web-test-unit; web-build; web-browser) (depends: none)",
      ),
    });
    assert.deepEqual(commands, [
      WEB_TYPECHECK_COMMAND,
      WEB_UNIT_COMMAND,
      WEB_BUILD_COMMAND,
      WEB_BROWSER_COMMAND,
    ]);
    for (const command of commands) {
      assertArgvHasNoShell(command);
    }
    const browser = resolveRequiredCommandIdentity(WEB_BROWSER_COMMAND);
    assert.equal(browser.kind, "resolved");
    if (browser.kind === "resolved") {
      assert.equal(browser.gate.id, "web-browser");
      assert.deepEqual(browser.gate.argv, ["npm", "--prefix", "web", "run", "test:e2e"]);
    }
    for (const invalid of ["web-typecheck:extra", "web-test-a11y", "web-browser && sh"]) {
      assert.throws(
        () =>
          deriveTrustedTaskNamedCommands({
            repositoryKey: "lewo",
            ...ORDINARY,
            definition: definition(
              "t009",
              "T009",
              `web (validation: ${invalid}) (depends: none)`,
            ),
          }),
        (error: unknown) => isOrchestrationBoundaryError(error),
      );
    }
  });

  it("runs the declared Firebase browser check and retains the full gate for other browser changes", () => {
    const focusedPaths = ["web/tests/e2e/firebase-tab-session.spec.ts", "web/playwright.config.ts"];
    const taskNamedCommands = deriveTrustedTaskNamedCommands({
      repositoryKey: "lewo",
      ...ORDINARY,
      definition: definition("t004", "T004", "Firebase (validation: web-browser-firebase-session)"),
    });
    assert.deepEqual(taskNamedCommands, [WEB_FIREBASE_SESSION_COMMAND]);
    const select = (changedPaths: string[]) => selectRequiredGates({
      repositoryKey: "lewo",
      changedPaths,
      taskNamedCommands,
      ...ORDINARY,
    });
    const focused = select(focusedPaths);
    assert.deepEqual(focused.unresolvedRequired, []);
    assert.deepEqual(focused.gates.find((gate) => gate.id === "web-browser-firebase-session")?.argv, [
      "npm", "--prefix", "web", "run", "test:e2e", "--", "tests/e2e/firebase-tab-session.spec.ts",
      "--project=chromium", "--project=firefox",
    ]);
    assert.equal(focused.gates.some((gate) => gate.id === "web-browser"), false);
    assert.ok(select([...focusedPaths, "web/tests/e2e/localization.spec.ts"]).gates.some((gate) => gate.id === "web-browser"));
    assert.ok(select(["web/playwright.config.ts"]).gates.some((gate) => gate.id === "web-browser"));
  });

  it("selects the web unit gate for web source and not for browser-only paths", () => {
    const source = selectRequiredGates({
      repositoryKey: "lewo",
      changedPaths: ["web/src/app/main.ts"],
      taskNamedCommands: [],
      ...ORDINARY,
    });
    assert.deepEqual(source.unresolvedRequired, []);
    assert.ok(source.gates.some((gate) => gate.id === "web-typecheck"));
    assert.ok(source.gates.some((gate) => gate.id === "web-test-unit"));
    assert.ok(source.gates.some((gate) => gate.id === "web-build"));
    assert.equal(source.gates.some((gate) => gate.id === "web-browser"), false);
    const unit = source.gates.find((gate) => gate.id === "web-test-unit");
    assert.deepEqual(unit?.argv, ["npm", "--prefix", "web", "run", "test:unit"]);

    const browser = selectRequiredGates({
      repositoryKey: "lewo",
      changedPaths: ["web/tests/e2e/onboarding.spec.ts"],
      taskNamedCommands: [],
      ...ORDINARY,
    });
    assert.ok(browser.gates.some((gate) => gate.id === "web-browser"));
    assert.ok(browser.gates.some((gate) => gate.id === "web-typecheck"));
    assert.equal(browser.gates.some((gate) => gate.id === "web-test-unit"), false);

    const build = selectRequiredGates({
      repositoryKey: "lewo",
      changedPaths: ["web/package.json"],
      taskNamedCommands: [],
      ...ORDINARY,
    });
    for (const id of ["web-typecheck", "web-test-unit", "web-build"]) {
      assert.ok(build.gates.some((gate) => gate.id === id), id);
    }
    assert.equal(build.gates.some((gate) => gate.id === "web-browser"), false);

    const docs = selectRequiredGates({
      repositoryKey: "lewo",
      changedPaths: ["web/README.md"],
      taskNamedCommands: [],
      ...ORDINARY,
    });
    assert.equal(docs.gates.some((gate) => gate.id.startsWith("web-")), false);
    assert.deepEqual(relevantWebCommandIdentities(["web/public/icon.svg"]), [
      WEB_BUILD_COMMAND,
    ]);

    const foreign = selectRequiredGates({
      repositoryKey: "other",
      changedPaths: ["web/src/app/main.ts"],
      taskNamedCommands: [],
      ...ORDINARY,
    });
    assert.equal(foreign.gates.some((gate) => gate.id.startsWith("web-")), false);
  });

  it("selects the production build gate for web source and other direct build inputs", () => {
    const buildInputs = [
      "web/src/app/main.ts",
      "web/src/components/App.vue",
      "web/src/styles/app.css",
      "web/package.json",
      "web/package-lock.json",
      "web/vite.config.ts",
      "web/hashed-static-shell-service-worker.ts",
      "web/index.html",
      "web/tsconfig.json",
      "web/public/icon.svg",
    ];
    for (const changedPath of buildInputs) {
      const selection = selectRequiredGates({
        repositoryKey: "lewo",
        changedPaths: [changedPath],
        taskNamedCommands: [],
        ...ORDINARY,
      });
      assert.deepEqual(selection.unresolvedRequired, [], changedPath);
      assert.ok(
        selection.gates.some((gate) => gate.id === "web-build"),
        changedPath,
      );
      const build = selection.gates.find((gate) => gate.id === "web-build");
      assert.deepEqual(build?.argv, ["npm", "--prefix", "web", "run", "build"], changedPath);
    }
    assert.deepEqual(
      relevantWebCommandIdentities(["web/src/app/main.ts"]),
      [WEB_TYPECHECK_COMMAND, WEB_UNIT_COMMAND, WEB_BUILD_COMMAND],
    );

    for (const changedPath of ["web/README.md", "web/tests/e2e/onboarding.spec.ts"]) {
      const selection = selectRequiredGates({
        repositoryKey: "lewo",
        changedPaths: [changedPath],
        taskNamedCommands: [],
        ...ORDINARY,
      });
      assert.equal(
        selection.gates.some((gate) => gate.id === "web-build"),
        false,
        changedPath,
      );
    }
  });

  it("selects orchestrator unit tests for orchestrator changes", () => {
    const selection = selectRequiredGates({
      repositoryKey: "lewo",
      changedPaths: ["agent-orchestration/src/validation/gates.ts"],
      taskNamedCommands: [],
      ...ORDINARY,
    });
    assert.deepEqual(selection.unresolvedRequired, []);
    assert.ok(selection.gates.some((gate) => gate.id === "ao-typecheck"));
    assert.ok(selection.gates.some((gate) => gate.id === "ao-test-unit"));
    const unit = selection.gates.find((gate) => gate.id === "ao-test-unit");
    assert.deepEqual(unit?.argv, [
      "npm",
      "--prefix",
      "agent-orchestration",
      "run",
      "test:unit",
    ]);
    assertArgvHasNoShell("npm --prefix agent-orchestration run test:unit");
  });

  it("rejects a later task that omits checks required by its bounded scope", () => {
    const repoRoot = makeRepo();
    try {
    writeExactWebFiles(repoRoot);
    const frozenScopeRepository = {
      repositoryRoot: repoRoot,
      planSourceRevision: commitPlan(repoRoot, VALID_PLAN),
    };
    const omitted = collectPlanDeclaredCheckFailures({
      repositoryKey: "lewo",
      ...ORDINARY,
      frozenScopeRepository,
      definitions: [
        definition(
          "t001",
          "T001",
          "docs (validation: web-typecheck) (scope: web/README.md) (depends: none)",
        ),
        definition(
          "t002",
          "T002",
          "web source with no checks (scope: web/src/app/main.ts) (depends: T001)",
          ["t001"],
        ),
      ],
    });
    assert.equal(omitted.some((failure) => failure.taskKey === "t001"), false);
    const later = omitted.filter((failure) => failure.taskKey === "t002");
    assert.deepEqual(
      later.map((failure) => failure.notes.match(/omitted mandatory check (\S+)/)?.[1]),
      ["web-typecheck", "web-test-unit", "web-build"],
    );
    for (const failure of later) {
      assert.match(failure.notes, /web\/src\/app\/main\.ts/);
      assert.match(failure.notes, /does not list it/);
    }

    const partial = collectPlanDeclaredCheckFailures({
      repositoryKey: "lewo",
      ...ORDINARY,
      frozenScopeRepository,
      definitions: [
        definition(
          "t002",
          "T002",
          "partial (validation: web-typecheck) (scope: web/src/app/main.ts) (depends: none)",
        ),
      ],
    });
    assert.deepEqual(
      partial.map((failure) => failure.notes.match(/omitted mandatory check (\S+)/)?.[1]),
      ["web-test-unit", "web-build"],
    );

    const orchestrator = collectPlanDeclaredCheckFailures({
      repositoryKey: "lewo",
      ...ORDINARY,
      definitions: [
        definition(
          "t003",
          "T003",
          "orchestrator (scope: agent-orchestration/src/validation/gates.ts) (depends: none)",
        ),
      ],
    });
    assert.deepEqual(
      orchestrator.map((failure) => failure.notes.match(/omitted mandatory check (\S+)/)?.[1]),
      ["ao-typecheck", "ao-test-unit"],
    );

    const covered = collectPlanDeclaredCheckFailures({
      repositoryKey: "lewo",
      ...ORDINARY,
      frozenScopeRepository,
      definitions: [
        definition(
          "t002",
          "T002",
          "covered (validation: ao-typecheck; ao-test-unit) (scope: agent-orchestration/src/validation/gates.ts) (depends: none)",
        ),
        definition(
          "t004",
          "T004",
          "covered web (validation: web-typecheck; web-test-unit; web-build) (scope: web/src/app/main.ts) (depends: none)",
        ),
      ],
    });
    assert.deepEqual(covered, []);

    const invalidScope = collectPlanDeclaredCheckFailures({
      repositoryKey: "lewo",
      ...ORDINARY,
      definitions: [
        definition(
          "t005",
          "T005",
          "bad scope (scope: ../etc/passwd) (depends: none)",
        ),
      ],
    });
    assert.equal(invalidScope.length, 1);
    assert.match(invalidScope[0]?.notes ?? "", /invalid bounded scope/);
    assert.match(invalidScope[0]?.notes ?? "", /\.\.\/etc\/passwd/);
    } finally {
      fs.rmSync(repoRoot, { recursive: true, force: true });
    }
  });

  it("requires descendant web checks for directory scopes", () => {
    const liveDirectory = selectRequiredGates({
      repositoryKey: "lewo",
      changedPaths: ["web"],
      taskNamedCommands: [],
      ...ORDINARY,
    });
    assert.equal(liveDirectory.gates.some((gate) => gate.id === "web-build"), false);
    assert.equal(liveDirectory.gates.some((gate) => gate.id === "web-browser"), false);

    const exactFileRepo = makeRepo();
    writeExactWebFiles(exactFileRepo);
    const exactFiles = {
      repositoryRoot: exactFileRepo,
      planSourceRevision: commitPlan(exactFileRepo, VALID_PLAN),
    };
    try {
    const webPackage = collectPlanDeclaredCheckFailures({
      repositoryKey: "lewo",
      ...ORDINARY,
      frozenScopeRepository: exactFiles,
      definitions: [
        definition(
          "t001",
          "T001",
          "docs (validation: web-typecheck) (scope: web/README.md) (depends: none)",
        ),
        definition(
          "t002",
          "T002",
          "web package (validation: web-typecheck; web-test-unit) (scope: web) (depends: T001)",
          ["t001"],
        ),
      ],
    });
    assert.equal(webPackage.some((failure) => failure.taskKey === "t001"), false);
    assert.deepEqual(
      webPackage.map((failure) => failure.notes.match(/omitted mandatory check (\S+)/)?.[1]),
      ["web-build", "web-browser"],
    );
    for (const failure of webPackage) {
      assert.match(failure.notes, /bounded scope web /);
    }

    assert.deepEqual(
      omittedCheckIds(
        "web tests (validation: web-typecheck; web-test-unit) (scope: web/tests) (depends: none)",
      ),
      ["web-browser"],
    );
    assert.deepEqual(
      omittedCheckIds("web package (scope: web) (depends: none)"),
      ["web-typecheck", "web-test-unit", "web-build", "web-browser"],
    );
    assert.deepEqual(
      omittedCheckIds("web tests (scope: web/tests) (depends: none)"),
      ["web-typecheck", "web-test-unit", "web-browser"],
    );
    assert.deepEqual(
      omittedCheckIds("web source directory (scope: web/src) (depends: none)"),
      ["web-typecheck", "web-test-unit", "web-build"],
    );
    assert.deepEqual(
      omittedCheckIds("web public (scope: web/public) (depends: none)"),
      ["web-typecheck", "web-build"],
    );
    assert.deepEqual(
      omittedCheckIds(
        "covered web (validation: web-typecheck; web-test-unit; web-build; web-browser) (scope: web) (depends: none)",
      ),
      [],
    );
    assert.deepEqual(
      omittedCheckIds(
        "covered tests (validation: web-typecheck; web-test-unit; web-browser) (scope: web/tests) (depends: none)",
      ),
      [],
    );

    const webDirectory = new Set(omittedCheckIds("web package (scope: web) (depends: none)"));
    for (const descendant of [
      "web/src/app/main.ts",
      "web/tests/e2e/onboarding.spec.ts",
      "web/public/icon.svg",
    ]) {
      for (const id of omittedCheckIds(
        `descendant (scope: ${descendant}) (depends: none)`,
        exactFiles,
      )) {
        assert.ok(webDirectory.has(id), `${descendant} selects ${id}`);
      }
    }
    const testsDirectory = new Set(
      omittedCheckIds("web tests (scope: web/tests) (depends: none)"),
    );
    for (const id of omittedCheckIds(
      "browser file (scope: web/tests/e2e/onboarding.spec.ts) (depends: none)",
      exactFiles,
    )) {
      assert.ok(testsDirectory.has(id), id);
    }
    assert.equal(testsDirectory.has("web-build"), false);

    assert.deepEqual(
      omittedCheckIds("docs file (scope: web/README.md) (depends: none)", exactFiles),
      [],
    );
    assert.deepEqual(
      omittedCheckIds(
        "asset file (scope: web/public/icon.svg) (depends: none)",
        exactFiles,
      ),
      ["web-build"],
    );
    assert.deepEqual(
      omittedCheckIds(
        "source file (scope: web/src/app/main.ts) (depends: none)",
        exactFiles,
      ),
      ["web-typecheck", "web-test-unit", "web-build"],
    );
    assert.deepEqual(
      omittedCheckIds(
        "unproven file-like web directory (scope: web/README.md) (depends: none)",
      ),
      ["web-typecheck", "web-test-unit"],
    );
    assert.deepEqual(
      omittedCheckIds(
        "leading-dot web directory (scope: web/.example) (depends: none)",
      ),
      ["web-typecheck", "web-test-unit"],
    );
    } finally {
      fs.rmSync(exactFileRepo, { recursive: true, force: true });
    }
  });

  it("declares fixed Cargo family identities and rejects a later Rust scope that omits them", () => {
    const commands = deriveTrustedTaskNamedCommands({
      repositoryKey: "lewo",
      ...ORDINARY,
      definition: definition(
        "t002",
        "T002",
        "rust (validation: cargo-fmt-check; cargo-check; cargo-clippy; cargo-workspace-test) (depends: none)",
      ),
    });
    assert.deepEqual(commands, [...LEWO_BACKEND_RUST_FAMILY_COMMANDS]);
    for (const command of commands) {
      assertArgvHasNoShell(command);
    }
    for (const invalid of ["cargo-fmt-check:extra", "cargo-check:lewo_tests", "cargo-clippy && sh"]) {
      assert.throws(
        () =>
          deriveTrustedTaskNamedCommands({
            repositoryKey: "lewo",
            ...ORDINARY,
            definition: definition(
              "t009",
              "T009",
              `rust (validation: ${invalid}) (depends: none)`,
            ),
          }),
        (error: unknown) => isOrchestrationBoundaryError(error),
      );
    }

    const omitted = collectPlanDeclaredCheckFailures({
      repositoryKey: "lewo",
      ...ORDINARY,
      definitions: [
        definition("t001", "T001", "docs (validation: web-typecheck) (depends: none)"),
        definition(
          "t002",
          "T002",
          "rust source (scope: backend/crates/lewo_tests/src/lib.rs) (depends: T001)",
          ["t001"],
        ),
      ],
    });
    assert.equal(omitted.some((failure) => failure.taskKey === "t001"), false);
    assert.deepEqual(
      omitted.map((failure) => failure.notes.match(/omitted mandatory check (\S+)/)?.[1]).sort(),
      [...CARGO_FAMILY_TOKENS].sort(),
    );
    for (const failure of omitted) {
      assert.match(failure.notes, /backend\/crates\/lewo_tests\/src\/lib\.rs/);
      assert.match(failure.notes, /does not list it/);
    }
    assert.deepEqual(
      omittedCheckIds("rust directory (scope: backend) (depends: none)").sort(),
      [...CARGO_FAMILY_TOKENS].sort(),
    );
    assert.deepEqual(
      omittedCheckIds(
        "partial rust (validation: cargo-fmt-check; cargo-check; cargo-workspace-test) (scope: backend/crates/lewo_tests/src/lib.rs) (depends: none)",
      ),
      ["cargo-clippy"],
    );
    assert.deepEqual(
      omittedCheckIds(
        `covered rust (validation: ${CARGO_FAMILY_TOKENS.join("; ")}) (scope: backend/crates/lewo_tests/src/lib.rs) (depends: none)`,
      ),
      [],
    );
    assert.deepEqual(
      omittedCheckIds(
        `covered backend (validation: ${CARGO_FAMILY_TOKENS.join("; ")}) (scope: backend) (depends: none)`,
      ),
      [],
    );
    assert.deepEqual(
      omittedCheckIds(
        "dotted rust directory (scope: backend/crates/example.v2) (depends: none)",
      ).sort(),
      [...CARGO_FAMILY_TOKENS].sort(),
    );
    assert.deepEqual(
      omittedCheckIds(
        `covered dotted rust directory (validation: ${CARGO_FAMILY_TOKENS.join("; ")}) (scope: backend/crates/example.v2) (depends: none)`,
      ),
      [],
    );
    const dottedDirectory = new Set(
      omittedCheckIds(
        "dotted rust directory (scope: backend/crates/example.v2) (depends: none)",
      ),
    );
    for (const id of omittedCheckIds(
      "dotted descendant (scope: backend/crates/example.v2/src/lib.rs) (depends: none)",
    )) {
      assert.ok(dottedDirectory.has(id), id);
    }

    for (const scope of ["backend/crates/example.ts", "backend/crates/.example"]) {
      assert.deepEqual(
        omittedCheckIds(
          `file-like rust directory (scope: ${scope}) (depends: none)`,
        ).sort(),
        [...CARGO_FAMILY_TOKENS].sort(),
        scope,
      );
      assert.deepEqual(
        omittedCheckIds(
          `covered file-like rust directory (validation: ${CARGO_FAMILY_TOKENS.join("; ")}) (scope: ${scope}) (depends: none)`,
        ),
        [],
        scope,
      );
      const directory = new Set(
        omittedCheckIds(`file-like rust directory (scope: ${scope}) (depends: none)`),
      );
      for (const id of omittedCheckIds(
        `file-like descendant (scope: ${scope}/src/lib.rs) (depends: none)`,
      )) {
        assert.ok(directory.has(id), `${scope} covers ${id}`);
      }
    }
  });

  it("rejects an unknown mandatory check on a later plan task", () => {
    const failures = collectPlanDeclaredCheckFailures({
      repositoryKey: "lewo",
      ...ORDINARY,
      definitions: [
        definition("t001", "T001", "web (validation: web-typecheck) (depends: none)"),
        definition(
          "t002",
          "T002",
          "bad (validation: web-not-a-check) (depends: T001)",
          ["t001"],
        ),
      ],
    });
    assert.equal(failures.length, 1);
    assert.equal(failures[0]?.taskKey, "t002");
    assert.match(failures[0]?.notes ?? "", /web-not-a-check/);
    assert.equal(
      collectPlanDeclaredCheckFailures({
        repositoryKey: "other",
        ...ORDINARY,
        definitions: [
          definition("t002", "T002", "bad (validation: web-not-a-check) (depends: none)"),
        ],
      }).length,
      0,
    );
  });

  it("uses the frozen Git task definition, not the working tree, as the check manifest", () => {
    const repoRoot = makeRepo();
    try {
      const revision = commitPlan(repoRoot, UNKNOWN_LATER_TASK_PLAN);
      fs.writeFileSync(path.join(repoRoot, PLAN_LOCATOR), VALID_PLAN, "utf8");
      assert.throws(
        () =>
          admitBoundPlanDeclaredChecks({
            repositoryKey: "lewo",
            repositoryRoot: repoRoot,
            planSourceRevision: revision,
            sourcePlanLocator: PLAN_LOCATOR,
            ...ORDINARY,
          }),
        (error: unknown) => {
          assert.match(String(error), /before model start/);
          assert.match(String(error), /T002/);
          assert.match(String(error), /web-not-a-check/);
          return true;
        },
      );

      const validRevision = commitPlan(repoRoot, VALID_PLAN);
      fs.writeFileSync(
        path.join(repoRoot, PLAN_LOCATOR),
        UNKNOWN_LATER_TASK_PLAN,
        "utf8",
      );
      assert.doesNotThrow(() =>
        admitBoundPlanDeclaredChecks({
          repositoryKey: "lewo",
          repositoryRoot: repoRoot,
          planSourceRevision: validRevision,
          sourcePlanLocator: PLAN_LOCATOR,
          ...ORDINARY,
        }),
      );
    } finally {
      fs.rmSync(repoRoot, { recursive: true, force: true });
    }
  });

  it("uses the frozen scope declaration, not the working tree, as the omitted-check manifest", () => {
    const repoRoot = makeRepo();
    try {
      writeExactWebFiles(repoRoot);
      const revision = commitPlan(repoRoot, OMITTED_LATER_TASK_PLAN);
      fs.writeFileSync(path.join(repoRoot, PLAN_LOCATOR), COVERED_SCOPE_PLAN, "utf8");
      assert.throws(
        () =>
          admitBoundPlanDeclaredChecks({
            repositoryKey: "lewo",
            repositoryRoot: repoRoot,
            planSourceRevision: revision,
            sourcePlanLocator: PLAN_LOCATOR,
            ...ORDINARY,
          }),
        (error: unknown) => {
          assert.match(String(error), /before model start/);
          assert.match(String(error), /T002/);
          assert.match(String(error), /omitted mandatory check web-build/);
          assert.doesNotMatch(String(error), /T001/);
          return true;
        },
      );
    } finally {
      fs.rmSync(repoRoot, { recursive: true, force: true });
    }
  });

  it("does not start a workflow when a later task omits a scope-required check", async () => {
    const repoRoot = makeRepo();
    try {
      writeExactWebFiles(repoRoot);
      const revision = commitPlan(repoRoot, OMITTED_LATER_TASK_PLAN);
      let started = false;
      const client = {
        workflow: {
          start: async () => {
            started = true;
            throw new Error("workflow start must not run");
          },
        },
      };
      const authority = loadAuthorizedRerunBaseAuthority({
        LEWO_REPOSITORY_KEY: "lewo",
        LEWO_REPOSITORY_ROOT: repoRoot,
        LEWO_COMMIT_TARGET_REF: "refs/heads/main",
      });
      await assert.rejects(
        () =>
          startDevelopmentRunWorkflow(
            client as never,
            { address: "127.0.0.1:7233", namespace: "lewo-agent-dev" },
            {
              repositoryKey: "lewo",
              planSourceRevision: revision,
              sourcePlanLocator: PLAN_LOCATOR,
              ...POLICY,
            },
            {
              loadBaseAuthority: () => authority,
              proveRuntimeFreshness: proveTestRuntimeFreshness,
            },
          ),
        (error: unknown) => {
          assert.equal(started, false);
          assert.match(String(error), /omitted mandatory check web-build/);
          assert.match(String(error), /omitted mandatory check web-test-unit/);
          assert.match(String(error), /T002/);
          assert.match(String(error), /before model start/);
          return true;
        },
      );

      const legacyPlan = bindTrustedPlan(
        {
          repositoryKey: "lewo",
          planSourceRevision: revision,
          sourcePlanLocator: PLAN_LOCATOR,
        },
        { resolveRepositoryRoot: () => repoRoot },
      );
      assert.equal(legacyPlan.verificationAuthority, undefined);
    } finally {
      fs.rmSync(repoRoot, { recursive: true, force: true });
    }
  });

  it("does not start a workflow when a later Rust scope omits Cargo family checks", async () => {
    const repoRoot = makeRepo();
    try {
      const revision = commitPlan(repoRoot, OMITTED_RUST_LATER_TASK_PLAN);
      let started = false;
      const client = {
        workflow: {
          start: async () => {
            started = true;
            throw new Error("workflow start must not run");
          },
        },
      };
      const authority = loadAuthorizedRerunBaseAuthority({
        LEWO_REPOSITORY_KEY: "lewo",
        LEWO_REPOSITORY_ROOT: repoRoot,
        LEWO_COMMIT_TARGET_REF: "refs/heads/main",
      });
      await assert.rejects(
        () =>
          startDevelopmentRunWorkflow(
            client as never,
            { address: "127.0.0.1:7233", namespace: "lewo-agent-dev" },
            {
              repositoryKey: "lewo",
              planSourceRevision: revision,
              sourcePlanLocator: PLAN_LOCATOR,
              ...POLICY,
            },
            {
              loadBaseAuthority: () => authority,
              proveRuntimeFreshness: proveTestRuntimeFreshness,
            },
          ),
        (error: unknown) => {
          assert.equal(started, false);
          for (const token of CARGO_FAMILY_TOKENS) {
            assert.match(String(error), new RegExp(`omitted mandatory check ${token}`));
          }
          assert.match(String(error), /T002/);
          assert.match(String(error), /before model start/);
          assert.doesNotMatch(String(error), /T001/);
          return true;
        },
      );
    } finally {
      fs.rmSync(repoRoot, { recursive: true, force: true });
    }
  });

  it("requires descendant web checks for a file-like directory and keeps proven files exact", () => {
    const directoryRepo = makeRepo();
    try {
      writeRepoFile(directoryRepo, "web/README.md/example.ts", "export {}\n");
      writeRepoFile(directoryRepo, "web/src/app/main.ts", "export {}\n");
      writeRepoFile(directoryRepo, "web/public/icon.svg", "<svg/>\n");
      const revision = commitPlan(directoryRepo, OMITTED_FILE_LIKE_WEB_DIRECTORY_PLAN);
      const evidence = {
        repositoryRoot: directoryRepo,
        planSourceRevision: revision,
      };
      assert.deepEqual(
        omittedCheckIds(
          "file-like web directory (scope: web/README.md) (depends: none)",
          evidence,
        ),
        ["web-typecheck", "web-test-unit"],
      );
      const directory = new Set(
        omittedCheckIds(
          "file-like web directory (scope: web/README.md) (depends: none)",
          evidence,
        ),
      );
      for (const id of omittedCheckIds(
        "file-like descendant (scope: web/README.md/example.ts) (depends: none)",
        evidence,
      )) {
        assert.ok(directory.has(id), id);
      }
      assert.deepEqual(
        omittedCheckIds(
          "covered file-like web directory (validation: web-typecheck; web-test-unit) (scope: web/README.md) (depends: none)",
          evidence,
        ),
        [],
      );
      assert.deepEqual(
        omittedCheckIds(
          "source file (scope: web/src/app/main.ts) (depends: none)",
          evidence,
        ),
        ["web-typecheck", "web-test-unit", "web-build"],
      );
      assert.deepEqual(
        omittedCheckIds(
          "asset file (scope: web/public/icon.svg) (depends: none)",
          evidence,
        ),
        ["web-build"],
      );

      assert.throws(
        () =>
          admitBoundPlanDeclaredChecks({
            repositoryKey: "lewo",
            repositoryRoot: directoryRepo,
            planSourceRevision: revision,
            sourcePlanLocator: PLAN_LOCATOR,
            ...ORDINARY,
          }),
        (error: unknown) => {
          assert.match(String(error), /before model start/);
          assert.match(String(error), /T002/);
          assert.match(String(error), /omitted mandatory check web-typecheck/);
          assert.match(String(error), /omitted mandatory check web-test-unit/);
          assert.match(String(error), /web\/README\.md/);
          assert.doesNotMatch(String(error), /T001/);
          return true;
        },
      );

      fs.rmSync(path.join(directoryRepo, "web/README.md"), { recursive: true, force: true });
      writeRepoFile(directoryRepo, "web/README.md", "# docs\n");
      assert.throws(
        () =>
          admitBoundPlanDeclaredChecks({
            repositoryKey: "lewo",
            repositoryRoot: directoryRepo,
            planSourceRevision: revision,
            sourcePlanLocator: PLAN_LOCATOR,
            ...ORDINARY,
          }),
        (error: unknown) => {
          assert.match(String(error), /omitted mandatory check web-test-unit/);
          assert.match(String(error), /T002/);
          return true;
        },
      );

      fs.rmSync(path.join(directoryRepo, "web/README.md"));
      writeRepoFile(directoryRepo, "web/README.md/example.ts", "export {}\n");
      const coveredRevision = commitPlan(
        directoryRepo,
        COVERED_FILE_LIKE_WEB_DIRECTORY_PLAN,
      );
      assert.doesNotThrow(() =>
        admitBoundPlanDeclaredChecks({
          repositoryKey: "lewo",
          repositoryRoot: directoryRepo,
          planSourceRevision: coveredRevision,
          sourcePlanLocator: PLAN_LOCATOR,
          ...ORDINARY,
        }),
      );
    } finally {
      fs.rmSync(directoryRepo, { recursive: true, force: true });
    }

    const fileRepo = makeRepo();
    try {
      writeRepoFile(fileRepo, "web/README.md", "# docs\n");
      const revision = commitPlan(
        fileRepo,
        `# Tasks

## Phase 1: Checks

- [ ] T001 Docs file (scope: web/README.md) (depends: none)
`,
      );
      fs.rmSync(path.join(fileRepo, "web/README.md"));
      writeRepoFile(fileRepo, "web/README.md/example.ts", "export {}\n");
      assert.deepEqual(
        omittedCheckIds("docs file (scope: web/README.md) (depends: none)", {
          repositoryRoot: fileRepo,
          planSourceRevision: revision,
        }),
        [],
      );
      assert.doesNotThrow(() =>
        admitBoundPlanDeclaredChecks({
          repositoryKey: "lewo",
          repositoryRoot: fileRepo,
          planSourceRevision: revision,
          sourcePlanLocator: PLAN_LOCATOR,
          ...ORDINARY,
        }),
      );
    } finally {
      fs.rmSync(fileRepo, { recursive: true, force: true });
    }
  });

  it("does not start a workflow when a file-like web directory omits descendant checks", async () => {
    const repoRoot = makeRepo();
    try {
      writeRepoFile(repoRoot, "web/README.md/example.ts", "export {}\n");
      const revision = commitPlan(repoRoot, OMITTED_FILE_LIKE_WEB_DIRECTORY_PLAN);
      fs.rmSync(path.join(repoRoot, "web/README.md"), { recursive: true, force: true });
      writeRepoFile(repoRoot, "web/README.md", "# docs\n");
      let started = false;
      const client = {
        workflow: {
          start: async () => {
            started = true;
            throw new Error("workflow start must not run");
          },
        },
      };
      const authority = loadAuthorizedRerunBaseAuthority({
        LEWO_REPOSITORY_KEY: "lewo",
        LEWO_REPOSITORY_ROOT: repoRoot,
        LEWO_COMMIT_TARGET_REF: "refs/heads/main",
      });
      await assert.rejects(
        () =>
          startDevelopmentRunWorkflow(
            client as never,
            { address: "127.0.0.1:7233", namespace: "lewo-agent-dev" },
            {
              repositoryKey: "lewo",
              planSourceRevision: revision,
              sourcePlanLocator: PLAN_LOCATOR,
              ...POLICY,
            },
            {
              loadBaseAuthority: () => authority,
              proveRuntimeFreshness: proveTestRuntimeFreshness,
            },
          ),
        (error: unknown) => {
          assert.equal(started, false);
          assert.match(String(error), /omitted mandatory check web-typecheck/);
          assert.match(String(error), /omitted mandatory check web-test-unit/);
          assert.match(String(error), /web\/README\.md/);
          assert.match(String(error), /T002/);
          assert.match(String(error), /before model start/);
          assert.doesNotMatch(String(error), /T001/);
          return true;
        },
      );
    } finally {
      fs.rmSync(repoRoot, { recursive: true, force: true });
    }
  });

  it("does not start a workflow when a file-like or leading-dot directory omits descendant Cargo checks", async () => {
    for (const scope of ["backend/crates/example.ts", "backend/crates/.example"]) {
      const repoRoot = makeRepo();
      try {
        const plan = `# Tasks

## Phase 1: Checks

- [ ] T001 Fixed web checks (validation: web-typecheck) (depends: none)
- [ ] T002 Ambiguous directory with no checks (scope: ${scope}) (depends: T001)
`;
        const revision = commitPlan(repoRoot, plan);
        let started = false;
        const client = {
          workflow: {
            start: async () => {
              started = true;
              throw new Error("workflow start must not run");
            },
          },
        };
        const authority = loadAuthorizedRerunBaseAuthority({
          LEWO_REPOSITORY_KEY: "lewo",
          LEWO_REPOSITORY_ROOT: repoRoot,
          LEWO_COMMIT_TARGET_REF: "refs/heads/main",
        });
        await assert.rejects(
          () =>
            startDevelopmentRunWorkflow(
              client as never,
              { address: "127.0.0.1:7233", namespace: "lewo-agent-dev" },
              {
                repositoryKey: "lewo",
                planSourceRevision: revision,
                sourcePlanLocator: PLAN_LOCATOR,
                ...POLICY,
              },
              {
                loadBaseAuthority: () => authority,
                proveRuntimeFreshness: proveTestRuntimeFreshness,
              },
            ),
          (error: unknown) => {
            assert.equal(started, false);
            for (const token of CARGO_FAMILY_TOKENS) {
              assert.match(String(error), new RegExp(`omitted mandatory check ${token}`));
            }
            assert.match(String(error), new RegExp(scope.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")));
            assert.match(String(error), /T002/);
            assert.match(String(error), /before model start/);
            assert.doesNotMatch(String(error), /T001/);
            return true;
          },
        );
      } finally {
        fs.rmSync(repoRoot, { recursive: true, force: true });
      }
    }
  });

  it("does not start a workflow when a later dotted Rust directory omits descendant Cargo checks", async () => {
    const repoRoot = makeRepo();
    try {
      const revision = commitPlan(repoRoot, OMITTED_DOTTED_RUST_DIRECTORY_PLAN);
      let started = false;
      const client = {
        workflow: {
          start: async () => {
            started = true;
            throw new Error("workflow start must not run");
          },
        },
      };
      const authority = loadAuthorizedRerunBaseAuthority({
        LEWO_REPOSITORY_KEY: "lewo",
        LEWO_REPOSITORY_ROOT: repoRoot,
        LEWO_COMMIT_TARGET_REF: "refs/heads/main",
      });
      await assert.rejects(
        () =>
          startDevelopmentRunWorkflow(
            client as never,
            { address: "127.0.0.1:7233", namespace: "lewo-agent-dev" },
            {
              repositoryKey: "lewo",
              planSourceRevision: revision,
              sourcePlanLocator: PLAN_LOCATOR,
              ...POLICY,
            },
            {
              loadBaseAuthority: () => authority,
              proveRuntimeFreshness: proveTestRuntimeFreshness,
            },
          ),
        (error: unknown) => {
          assert.equal(started, false);
          for (const token of CARGO_FAMILY_TOKENS) {
            assert.match(String(error), new RegExp(`omitted mandatory check ${token}`));
          }
          assert.match(String(error), /backend\/crates\/example\.v2/);
          assert.match(String(error), /T002/);
          assert.match(String(error), /before model start/);
          assert.doesNotMatch(String(error), /T001/);
          return true;
        },
      );
    } finally {
      fs.rmSync(repoRoot, { recursive: true, force: true });
    }
  });

  it("does not start a workflow when the plan declares an unknown check", async () => {
    const repoRoot = makeRepo();
    try {
      const revision = commitPlan(repoRoot, UNKNOWN_LATER_TASK_PLAN);
      let started = false;
      const client = {
        workflow: {
          start: async () => {
            started = true;
            throw new Error("workflow start must not run");
          },
        },
      };
      const authority = loadAuthorizedRerunBaseAuthority({
        LEWO_REPOSITORY_KEY: "lewo",
        LEWO_REPOSITORY_ROOT: repoRoot,
        LEWO_COMMIT_TARGET_REF: "refs/heads/main",
      });
      await assert.rejects(
        () =>
          startDevelopmentRunWorkflow(
            client as never,
            { address: "127.0.0.1:7233", namespace: "lewo-agent-dev" },
            {
              repositoryKey: "lewo",
              planSourceRevision: revision,
              sourcePlanLocator: PLAN_LOCATOR,
              ...POLICY,
            },
            {
              loadBaseAuthority: () => authority,
              proveRuntimeFreshness: proveTestRuntimeFreshness,
            },
          ),
        (error: unknown) => {
          assert.equal(started, false);
          assert.match(String(error), /web-not-a-check/);
          assert.match(String(error), /before model start/);
          return true;
        },
      );
    } finally {
      fs.rmSync(repoRoot, { recursive: true, force: true });
    }
  });

  it("admits existing feature plans whose declared checks already resolve", () => {
    const repoRoot = path.resolve(agentOrchestrationRoot(), "..");
    for (const locator of [
      "specs/001-language-profile-onboarding/tasks.generated.md",
      "specs/006-isolated-test-stand/tasks.md",
      "specs/007-verification-contracts/tasks.md",
    ]) {
      const markdown = fs.readFileSync(path.join(repoRoot, locator), "utf8");
      const parsed = parseSpeckitTasksMarkdown(markdown);
      const failures = collectPlanDeclaredCheckFailures({
        repositoryKey: "lewo",
        ...ORDINARY,
        definitions: parsed.tasks.map((task) => task.canonical),
      });
      assert.deepEqual(failures, [], locator);
    }
  });

  it("keeps legacy campaigns on the previous gates and admission", () => {
    const legacy = selectRequiredGates({
      repositoryKey: "lewo",
      changedPaths: [
        "web/src/app/main.ts",
        "agent-orchestration/src/validation/gates.ts",
      ],
      taskNamedCommands: [],
    });
    assert.equal(legacy.gates.some((gate) => gate.id.startsWith("web-")), false);
    assert.equal(legacy.gates.some((gate) => gate.id === "ao-test-unit"), false);
    assert.ok(legacy.gates.some((gate) => gate.id === "ao-typecheck"));
    assert.deepEqual(verificationAuthorityFields(undefined), {});
    assert.throws(
      () =>
        deriveTrustedTaskNamedCommands({
          repositoryKey: "lewo",
          definition: definition(
            "t001",
            "T001",
            "web (validation: web-typecheck) (depends: none)",
          ),
        }),
      (error: unknown) => isOrchestrationBoundaryError(error),
    );
    assert.throws(
      () =>
        deriveTrustedTaskNamedCommands({
          repositoryKey: "lewo",
          definition: definition(
            "t001",
            "T001",
            "rust (validation: cargo-fmt-check) (depends: none)",
          ),
        }),
      (error: unknown) => isOrchestrationBoundaryError(error),
    );

    const repoRoot = makeRepo();
    try {
      const revision = commitPlan(repoRoot, UNKNOWN_LATER_TASK_PLAN);
      const legacyPlan = bindTrustedPlan(
        {
          repositoryKey: "lewo",
          planSourceRevision: revision,
          sourcePlanLocator: PLAN_LOCATOR,
        },
        { resolveRepositoryRoot: () => repoRoot },
      );
      assert.equal(legacyPlan.verificationAuthority, undefined);
      assert.equal("verificationAuthority" in legacyPlan, false);
      assert.throws(
        () =>
          bindTrustedPlan(
            {
              repositoryKey: "lewo",
              planSourceRevision: revision,
              sourcePlanLocator: PLAN_LOCATOR,
              ...ORDINARY,
            },
            { resolveRepositoryRoot: () => repoRoot },
          ),
        (error: unknown) => {
          assert.match(String(error), /web-not-a-check/);
          return true;
        },
      );
    } finally {
      fs.rmSync(repoRoot, { recursive: true, force: true });
    }
  });

  it("freezes ordinary-checks authority on a new campaign start", async () => {
    const repoRoot = makeRepo();
    try {
      const revision = commitPlan(repoRoot, VALID_PLAN);
      let startedArgs: unknown;
      const client = {
        workflow: {
          start: async (_name: string, options: { args: unknown[] }) => {
            startedArgs = options.args[0];
            return { workflowId: "wf", firstExecutionRunId: "run" };
          },
        },
      };
      const authority = loadAuthorizedRerunBaseAuthority({
        LEWO_REPOSITORY_KEY: "lewo",
        LEWO_REPOSITORY_ROOT: repoRoot,
        LEWO_COMMIT_TARGET_REF: "refs/heads/main",
      });
      await startDevelopmentRunWorkflow(
        client as never,
        { address: "127.0.0.1:7233", namespace: "lewo-agent-dev" },
        {
          repositoryKey: "lewo",
          planSourceRevision: revision,
          sourcePlanLocator: PLAN_LOCATOR,
          ...POLICY,
        },
        {
          loadBaseAuthority: () => authority,
          proveRuntimeFreshness: proveTestRuntimeFreshness,
        },
      );
      assert.equal(typeof startedArgs, "object");
      const input = startedArgs as { plan: { verificationAuthority?: string } };
      assert.equal(
        input.plan.verificationAuthority,
        ORDINARY_CHECKS_VERIFICATION_AUTHORITY,
      );
      assert.deepEqual(
        verificationAuthorityFields(input.plan.verificationAuthority),
        { verificationAuthority: ORDINARY_CHECKS_VERIFICATION_AUTHORITY },
      );
    } finally {
      fs.rmSync(repoRoot, { recursive: true, force: true });
    }
  });
});
