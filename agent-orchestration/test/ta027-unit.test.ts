/**
 * TA027 — Trusted Validation Gate Authority (correction pass #2)
 *
 * Models the real T100 correction-limit incident with repository-bound LEWO
 * family gates, sparse t100 authority, and validator-owned evidence.
 */

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { describe, it } from "node:test";
import { runDevelopmentAdoptPreflight } from "../src/client/development-preflight.js";
import {
  SUPPORTED_AGENT_POLICY_VERSION,
} from "../src/contracts/enums.js";
import {
  LEWO_BACKEND_MANIFEST_PATH,
  LEWO_BACKEND_RUST_FAMILY_COMMANDS,
  parseCargoCommandIdentity,
} from "../src/validation/cargo-grammar.js";
import {
  buildValidationChildEnvironment,
} from "../src/validation/child-env.js";
import {
  assertGatePathsContainedInWorktree,
  resolveRequiredCommandIdentity,
  selectRequiredGates,
  touchesLewoBackendRustFamily,
} from "../src/validation/gates.js";
import { ValidationService } from "../src/validation/service.js";
import { decodeValidationResultArtifactV1 } from "../src/decode/validation-result.js";
import { isOrchestrationBoundaryError } from "../src/storage/errors.js";
import {
  deriveTrustedTaskNamedCommands,
  ORDINARY_CHECKS_TASK_NAMED_COMMANDS_AUTHORITY_SOURCE,
  TASK_NAMED_COMMANDS_AUTHORITY_SCHEMA_VERSION,
  TASK_NAMED_COMMANDS_AUTHORITY_SOURCE,
} from "../src/workspace/task-named-commands-authority.js";
import { GitBoundTaskContextProvider } from "../src/workspace/git-bound-task-context-provider.js";
import { ConfigRepositoryRegistry } from "../src/workspace/repository-registry.js";
import { applyDevelopmentLocalDefaults } from "../src/runtime/development-local-defaults.js";
import { bindTrustedPlan } from "../src/plan/bind.js";
import { buildTrustedTaskExecutionAuthority } from "../src/plan/execution-authority.js";
import { resolveTrustedTaskDefinition } from "../src/plan/resolve.js";
import { listIdentitySourceFiles } from "../src/runtime/development-runtime-identity.js";
import { agentOrchestrationRoot } from "./helpers/package-paths.js";
import {
  fakeDevelopmentRuntimeFreshnessProof,
} from "./helpers/ta026-runtime-freshness.js";
import { makeDevCapabilityLayout } from "./helpers/ta013-capabilities.js";
import {
  baseRunValidationInput,
  GIT_DIFF_CHECK_GATE,
  makeFakeProcessRunner,
  prepareValidationWorkspace,
  richDraftReportContent,
  selectFixedGates,
  TA009_REPORT_TASK_ID,
  TA009_TASK_KEY,
} from "./helpers/ta009-fixtures.js";

const text = new TextDecoder();
const bytes = new TextEncoder();
const boundary = (code = "orchestration_invariant_failed") => (e: unknown) =>
  isOrchestrationBoundaryError(e) && e.code === code;

/** Real T100 corrected-tree paths (strings only — product files not required). */
const T100_OUTBOX_PATH =
  "backend/crates/language_profile/src/infrastructure/repositories/outbox_repository.rs";
const T100_TEST_PATH =
  "backend/crates/lewo_tests/tests/profile_audit_outbox_t100.rs";
const T100_CHANGED_PATHS = [T100_OUTBOX_PATH, T100_TEST_PATH] as const;

const PLAN_LOCATOR = "specs/001-language-profile-onboarding/tasks.generated.md";
const BASELINE_LOCATOR =
  "specs/001-language-profile-onboarding/development-baseline.json";

const T100_SPARSE = deriveTrustedTaskNamedCommands({
  repositoryKey: "lewo",
  definition: {
    schemaVersion: "task-definition/speckit-v1",
    taskKey: "t100",
    sourceTaskId: "T100",
    parallelizable: true,
    story: "US1",
    instruction:
      "Implement `backend/crates/lewo_tests/tests/profile_audit_outbox_t100.rs` with `profile_audit_*` test functions (depends: none)",
    dependsOn: [],
  },
});

const T118_NAMED = deriveTrustedTaskNamedCommands({
  repositoryKey: "lewo",
  definition: {
    schemaVersion: "task-definition/speckit-v1",
    taskKey: "t118",
    sourceTaskId: "T118",
    parallelizable: true,
    story: "US1",
    instruction:
      "Implement `backend/crates/lewo_tests/tests/operation_digest_crypto.rs` with `operation_replay_*` test functions (depends: none)",
    dependsOn: [],
  },
});

const T119_DECLARED = deriveTrustedTaskNamedCommands({
  repositoryKey: "lewo",
  definition: {
    schemaVersion: "task-definition/speckit-v1",
    taskKey: "t119",
    sourceTaskId: "T119",
    parallelizable: false,
    story: "US3",
    instruction:
      "migration work (validation: cargo-test:profile_migration_smoke; cargo-test:session_document_repository_t119; tasks-generated-check; tasks-verify) (depends: none)",
    dependsOn: [],
  },
});

const T297_DECLARED = deriveTrustedTaskNamedCommands({
  repositoryKey: "lewo",
  definition: {
    schemaVersion: "task-definition/speckit-v1",
    taskKey: "t297",
    sourceTaskId: "T297",
    parallelizable: false,
    story: null,
    instruction:
      "Build image (validation: docker-compose-build-app; record-image-digest; smoke-local-up) (depends: T284, T287)",
    dependsOn: ["t284", "t287"],
  },
});

function commandsForTaskFixture(taskKey: string): readonly string[] {
  if (taskKey === "t100") return T100_SPARSE;
  if (taskKey === "t118") return T118_NAMED;
  if (taskKey === "t297") return T297_DECLARED;
  return [];
}

function runGit(cwd: string, args: string[]): string {
  const result = spawnSync("git", args, { cwd, encoding: "utf8" });
  assert.equal(result.status, 0, result.stderr);
  return (result.stdout ?? "").trim();
}

function selectLewo(input: {
  changedPaths: readonly string[];
  taskNamedCommands?: readonly string[];
  repositoryKey?: string;
}) {
  return selectRequiredGates({
    repositoryKey: input.repositoryKey ?? "lewo",
    changedPaths: input.changedPaths,
    taskNamedCommands: input.taskNamedCommands ?? [],
  });
}

function hasCargoGate(selection: ReturnType<typeof selectRequiredGates>): boolean {
  return selection.gates.some((g) => g.id.startsWith("cargo-"));
}

describe("TA027 trusted validation authority", () => {
  it("admits the two fixed LEWO-015 Python checks as required gates", () => {
    for (const module of ["test_account_policy_packaging", "test_ci_production_promotion"]) {
      const command = `python3 -m unittest deploy.scripts.${module}`;
      const commands = deriveTrustedTaskNamedCommands({ repositoryKey: "lewo", definition: {
        schemaVersion: "task-definition/speckit-v1", taskKey: "t001", sourceTaskId: "T001",
        parallelizable: false, story: null, instruction: `work (validation: ${command})`, dependsOn: [],
      } });
      assert.deepEqual(commands, [command]);
      const result = selectLewo({ changedPaths: [], taskNamedCommands: commands });
      assert.deepEqual(result.unresolvedRequired, []);
      assert.deepEqual(result.gates[0]?.argv, ["python3", "-m", "unittest", `deploy.scripts.${module}`]);
    }
  });
  it("schema derives gates from frozen declarative test contracts", () => {
    assert.equal(
      TASK_NAMED_COMMANDS_AUTHORITY_SCHEMA_VERSION,
      "task-named-commands/lewo-declarative-test-v6",
    );
    assert.match(TASK_NAMED_COMMANDS_AUTHORITY_SOURCE, /declarative-test-v6/);
    assert.doesNotMatch(TASK_NAMED_COMMANDS_AUTHORITY_SOURCE, /empty-v1/);
  });

  it("every derived command compiles through the closed gate grammar", () => {
    for (const command of [...T100_SPARSE, ...T119_DECLARED, ...T297_DECLARED]) {
      const resolved = resolveRequiredCommandIdentity(command);
      assert.equal(resolved.kind, "resolved", command);
    }
  });

  it("resolves only the explicit T297 container validation contract", () => {
    assert.deepEqual(T297_DECLARED, [
      "docker compose build app",
      "bash deploy/scripts/record-image-digest.sh",
      "bash deploy/scripts/smoke-local.sh --up",
    ]);
    const selection = selectLewo({ taskNamedCommands: T297_DECLARED, changedPaths: [] });
    assert.deepEqual(selection.unresolvedRequired, []);
    assert.deepEqual(selection.gates.map((gate) => gate.id).sort(), [
      "docker-compose-build-app",
      "record-image-digest",
      "smoke-local-up",
    ]);
    assert.equal(
      selectLewo({ taskNamedCommands: ["docker compose up"], changedPaths: [] })
        .unresolvedRequired.length,
      1,
    );
    const digestGate = selection.gates.find(
      (gate) => gate.id === "record-image-digest",
    );
    assert.deepEqual(digestGate?.allowedMutationPaths, ["artifacts/security/image-digest.txt"]);
  });

  it("derives the closed container profile for legacy tasks without annotations", () => {
    const commands = deriveTrustedTaskNamedCommands({
      repositoryKey: "lewo",
      definition: {
        schemaVersion: "task-definition/speckit-v1",
        taskKey: "t297-legacy",
        sourceTaskId: "T297",
        parallelizable: false,
        story: null,
        instruction:
          "Build the non-root application image, record the immutable image digest in artifacts/security/image-digest.txt, and run local/staging smoke validation via deploy/scripts/smoke-local.sh",
        dependsOn: [],
      },
    });
    assert.deepEqual(commands, T297_DECLARED);
  });

  it("rejects malformed explicit validation declarations at the authority boundary", () => {
    assert.throws(
      () =>
        deriveTrustedTaskNamedCommands({
          repositoryKey: "lewo",
          definition: {
            schemaVersion: "task-definition/speckit-v1",
            taskKey: "t999",
            sourceTaskId: "T999",
            parallelizable: false,
            story: null,
            instruction:
              "unsafe declaration (validation: cargo-test:profile_migration_smoke; rm-rf) (depends: none)",
            dependsOn: [],
          },
        }),
      boundary(),
    );
  });

  it("authorizes only the fixed orchestrator unit gate", () => {
    const definition = {
      schemaVersion: "task-definition/speckit-v1" as const,
      taskKey: "t999", sourceTaskId: "T999", parallelizable: false,
      story: null, instruction: "tests (validation: ao-test-unit) (depends: none)", dependsOn: [],
    };
    const commands = deriveTrustedTaskNamedCommands({ repositoryKey: "lewo", definition });
    assert.deepEqual(commands, ["npm --prefix agent-orchestration run test:unit"]);
    assert.deepEqual(selectLewo({ taskNamedCommands: commands, changedPaths: [] }).unresolvedRequired, []);
    const fullCheck = deriveTrustedTaskNamedCommands({ repositoryKey: "lewo", definition: {
      ...definition, instruction: "tests (validation: ao-check) (depends: none)",
    } });
    assert.deepEqual(fullCheck, ["npm --prefix agent-orchestration run check"]);
    assert.deepEqual(selectLewo({ taskNamedCommands: fullCheck, changedPaths: [] }).unresolvedRequired, []);
    for (const invalid of ["constructor", "toString", "ao-test-unit; rm-rf", "ao-test-unit:evil"]) {
      assert.throws(() => deriveTrustedTaskNamedCommands({
        repositoryKey: "lewo",
        definition: { ...definition, instruction: `tests (validation: ${invalid}) (depends: none)` },
      }), boundary());
    }
  });

  it("derives bounded package tests from frozen task declarations", () => {
    const definition = {
      schemaVersion: "task-definition/speckit-v1" as const,
      taskKey: "t999",
      sourceTaskId: "T999",
      parallelizable: false,
      story: null,
      instruction: "test (validation: cargo-package-test:account_policy:isolated_document_origin; cargo-package-filter:api_runtime:isolated_document_origin; cargo-package-test:lewo_tests:auth_jwt_trust_matrix:issuer_mismatch_stays_invalid) (depends: none)",
      dependsOn: [],
    };
    const commands = deriveTrustedTaskNamedCommands({ repositoryKey: "lewo", definition });
    assert.deepEqual(commands, [
      "cargo test --locked --manifest-path backend/Cargo.toml -p account_policy --test isolated_document_origin -- --nocapture",
      "cargo test --locked --manifest-path backend/Cargo.toml -p api_runtime isolated_document_origin -- --nocapture",
      "cargo test --locked --manifest-path backend/Cargo.toml -p lewo_tests --test auth_jwt_trust_matrix issuer_mismatch_stays_invalid -- --nocapture",
    ]);
    for (const command of commands) assert.equal(parseCargoCommandIdentity(command).kind, "resolved");
    for (const entry of ["cargo-package-test:other:target", "cargo-package-test:account_policy:target;echo", "cargo-package-filter:api_runtime:../bad"]) {
      assert.throws(() => deriveTrustedTaskNamedCommands({
        repositoryKey: "lewo",
        definition: { ...definition, instruction: `test (validation: ${entry}) (depends: none)` },
      }), boundary());
    }
  });

  it("accepts only bounded cargo test thread-count passthrough", () => {
    for (const command of [
      "cargo test --workspace profile_concurrency_ -- --test-threads=1",
      "cargo test --workspace profile_concurrency_ -- --test-threads 2",
      "cargo test --workspace profile_concurrency_ -- --nocapture --test-threads=64",
    ]) {
      assert.equal(parseCargoCommandIdentity(command).kind, "resolved", command);
    }
    for (const command of [
      "cargo test --workspace --test-threads=1",
      "cargo test --workspace profile_concurrency_ -- --test-threads=0",
      "cargo test --workspace profile_concurrency_ -- --test-threads=65",
      "cargo test --workspace profile_concurrency_ -- --test-threads=1 --test-threads=2",
      "cargo test --workspace profile_concurrency_ -- --test-threads=1;evil",
    ]) {
      assert.equal(parseCargoCommandIdentity(command).kind, "unresolved", command);
    }
  });

  it("1. repositoryKey=lewo + real backend Rust path => LEWO family gates", () => {
    const selection = selectLewo({ changedPaths: [T100_OUTBOX_PATH] });
    assert.equal(touchesLewoBackendRustFamily([T100_OUTBOX_PATH]), true);
    for (const cmd of LEWO_BACKEND_RUST_FAMILY_COMMANDS) {
      const resolved = resolveRequiredCommandIdentity(cmd);
      assert.equal(resolved.kind, "resolved", cmd);
      if (resolved.kind !== "resolved") return;
      assert.ok(selection.gates.some((g) => g.id === resolved.gate.id));
    }
    assert.ok(hasCargoGate(selection));
    assert.ok(!selection.gates.every((g) => g.id === "git-diff-check"));
  });

  it("2. repositoryKey=other + same-looking backend path => NO LEWO family gates", () => {
    const selection = selectLewo({
      repositoryKey: "other",
      changedPaths: [T100_OUTBOX_PATH, "backend/Cargo.toml"],
    });
    assert.equal(touchesLewoBackendRustFamily([T100_OUTBOX_PATH]), true);
    assert.equal(hasCargoGate(selection), false);
    assert.ok(selection.gates.every((g) => !g.commandIdentity.includes("backend/Cargo.toml")));
  });

  it("3. repositoryKey=lewo + outside-backend *.rs => NO backend family gates", () => {
    for (const p of [
      "src/main.rs",
      "crates/foo/src/lib.rs",
      "tools/example/src/lib.rs",
      "agent-orchestration/src/x.rs",
    ]) {
      assert.equal(touchesLewoBackendRustFamily([p]), false, p);
      const selection = selectLewo({ changedPaths: [p] });
      assert.equal(hasCargoGate(selection), false, p);
    }
  });

  it("4. repositoryKey=lewo + arbitrary other Cargo.toml => NO backend family gates", () => {
    for (const p of [
      "Cargo.toml",
      "tools/example/Cargo.toml",
      "some-other-workspace/Cargo.toml",
      "crates/foo/Cargo.toml",
    ]) {
      assert.equal(touchesLewoBackendRustFamily([p]), false, p);
      const selection = selectLewo({ changedPaths: [p] });
      assert.equal(hasCargoGate(selection), false, p);
    }
  });

  it("5. real T100 path set => family + sparse exact gates", () => {
    const selection = selectLewo({
      changedPaths: T100_CHANGED_PATHS,
      taskNamedCommands: [...T100_SPARSE],
    });
    assert.equal(selection.unresolvedRequired.length, 0);
    assert.equal(T100_SPARSE.length, 1);
    for (const cmd of [...LEWO_BACKEND_RUST_FAMILY_COMMANDS, ...T100_SPARSE]) {
      const resolved = resolveRequiredCommandIdentity(cmd);
      assert.equal(resolved.kind, "resolved", cmd);
      if (resolved.kind !== "resolved") return;
      assert.ok(
        selection.gates.some((g) => g.id === resolved.gate.id),
        `missing ${resolved.gate.id}`,
      );
    }
    assert.equal(selection.gates.length, 6);
  });

  it("6. ordinary LEWO backend Rust task => family gates but no T100 exact gates", () => {
    const selection = selectLewo({
      changedPaths: ["backend/crates/foo/src/lib.rs"],
      taskNamedCommands: [],
    });
    assert.ok(hasCargoGate(selection));
    assert.ok(
      !selection.gates.some((g) =>
        g.commandIdentity.includes("profile_audit_outbox_t100"),
      ),
    );
    for (const cmd of LEWO_BACKEND_RUST_FAMILY_COMMANDS) {
      const resolved = resolveRequiredCommandIdentity(cmd);
      assert.equal(resolved.kind, "resolved");
      if (resolved.kind !== "resolved") return;
      assert.ok(selection.gates.some((g) => g.id === resolved.gate.id));
    }
  });

  it("7. non-Rust task => no accidental Cargo gates", () => {
    const selection = selectLewo({
      changedPaths: ["docs/readme.md", "specs/001/note.md"],
    });
    assert.equal(hasCargoGate(selection), false);
    assert.ok(selection.gates.some((g) => g.id === "git-diff-check"));
  });

  it("8. unsupported required command => fail closed", () => {
    const selection = selectLewo({
      changedPaths: ["note.txt"],
      taskNamedCommands: ["cargo run --bin evil", "rm -rf /"],
    });
    assert.ok(selection.unresolvedRequired.length >= 2);
  });

  it("4b-5b. duplicate generic/task gates de-dupe with deterministic ordering", () => {
    const family = LEWO_BACKEND_RUST_FAMILY_COMMANDS[0]!;
    const a = selectLewo({
      changedPaths: T100_CHANGED_PATHS,
      taskNamedCommands: [family, family, ...T100_SPARSE],
    });
    const b = selectLewo({
      changedPaths: T100_CHANGED_PATHS,
      taskNamedCommands: [...T100_SPARSE, family],
    });
    assert.deepEqual(
      a.gates.map((g) => [g.id, g.commandIdentity]),
      b.gates.map((g) => [g.id, g.commandIdentity]),
    );
    assert.deepEqual(
      a.gates.map((g) => g.id),
      [...new Set(a.gates.map((g) => g.id))],
    );
  });

  it("7b. safe nested backend manifest accepted", () => {
    const identity = `cargo check --locked --workspace --manifest-path ${LEWO_BACKEND_MANIFEST_PATH}`;
    const resolved = resolveRequiredCommandIdentity(identity);
    assert.equal(resolved.kind, "resolved");
    if (resolved.kind !== "resolved") return;
    assert.ok(resolved.gate.argv.includes(LEWO_BACKEND_MANIFEST_PATH));
    const cargo = parseCargoCommandIdentity(identity);
    assert.equal(cargo.kind, "resolved");
    if (cargo.kind !== "resolved") return;
    assert.equal(cargo.gate.manifestPath, LEWO_BACKEND_MANIFEST_PATH);
  });

  it("9-12. absolute, traversal, symlink escape, shell/env-prefix rejected", () => {
    for (const identity of [
      "cargo test --manifest-path /etc/Cargo.toml",
      "cargo test --manifest-path ../Cargo.toml",
      "cargo test --manifest-path backend/../Cargo.toml",
      "cargo test --locked; rm -rf /",
      "cargo test --locked && evil",
      "FOO=bar cargo test --locked",
      "cargo test --manifest-path backend/Cargo.toml | tee out",
      "cd backend && cargo test",
      "sh -c cargo test",
    ]) {
      assert.equal(
        resolveRequiredCommandIdentity(identity).kind,
        "unresolved",
        identity,
      );
    }

    const base = fs.mkdtempSync(
      path.join(fs.realpathSync(os.tmpdir()), "ta027-symlink-"),
    );
    const worktree = path.join(base, "worktree");
    const outside = path.join(base, "outside");
    try {
      fs.mkdirSync(path.join(worktree, "backend"), { recursive: true });
      fs.mkdirSync(outside, { recursive: true });
      fs.writeFileSync(path.join(outside, "Cargo.toml"), "[workspace]\n");
      fs.symlinkSync(
        path.join(outside, "Cargo.toml"),
        path.join(worktree, "backend", "Cargo.toml"),
      );
      assert.throws(
        () =>
          assertGatePathsContainedInWorktree({
            gate: {
              id: "evil-manifest",
              argv: ["cargo", "test", "--manifest-path", "backend/Cargo.toml"],
              commandIdentity: "cargo test --manifest-path backend/Cargo.toml",
              required: true,
              selectionReason: "test",
            },
            worktreeAbs: worktree,
          }),
        boundary(),
      );
    } finally {
      fs.rmSync(base, { recursive: true, force: true });
    }
  });

  it("13. executor command history cannot promote itself", () => {
    assert.deepEqual(
      commandsForTaskFixture("t097"),
      [],
    );
    assert.ok(!T100_SPARSE.includes("cargo fmt --all -- --check"));
  });

  it("L/14-16. T100 incident regression — validator owns gates + digests + report", async () => {
    const f = await prepareValidationWorkspace();
    const selection = selectLewo({
      changedPaths: T100_CHANGED_PATHS,
      taskNamedCommands: [...T100_SPARSE],
    });
    assert.equal(selection.gates.length, 6);
    assert.equal(selection.unresolvedRequired.length, 0);
    assert.ok(!selection.gates.every((g) => g.id === "git-diff-check"));

    const calls: { argv: string[]; cwd: string }[] = [];
    const validation = new ValidationService({
      config: f.ctx.config,
      parentEnv: { PATH: process.env.PATH, HOME: process.env.HOME },
      runProcess: makeFakeProcessRunner({ calls }),
      selectGates: () => selection,
    });
    const out = await validation.runValidation({
      ...baseRunValidationInput(f),
      taskNamedCommands: [...T100_SPARSE],
      logicalImplementationAttempt: 1,
    });
    assert.equal(out.kind, "passed");
    if (out.kind !== "passed") return;

    const artifact = decodeValidationResultArtifactV1(
      JSON.parse(
        text.decode(
          f.ctx.validation.artifactStore.verify({
            executionScopeKey: f.prepared.scope,
            binding: out.validationResult,
          }),
        ),
      ),
    );
    assert.equal(artifact.gates.length, 6);
    for (const gate of artifact.gates) {
      assert.equal(gate.required, true);
      assert.ok(gate.selectionReason.length > 0);
      assert.ok(gate.argv.length > 0);
      assert.equal(gate.status, "passed");
      assert.equal(gate.exitCode, 0);
      assert.ok(gate.log !== null);
      assert.match(gate.log!.digest, /^sha256:[0-9a-f]{64}$/);
    }

    const envelope = await validation.assembleImplementationReport({
      executionScopeKey: f.prepared.scope,
      taskKey: TA009_TASK_KEY,
      reportTaskId: TA009_REPORT_TASK_ID,
      requestCorrelationId: f.prepared.correlation,
      logicalImplementationAttempt: 1,
      source: {
        kind: "validation",
        validationKind: "passed",
        validationResult: out.validationResult,
        treeRevision: out.validatedTreeRevision,
      },
      executionDraft: f.draftBinding,
      workspaceChange: f.changeBinding,
      observedPolicyVersion: SUPPORTED_AGENT_POLICY_VERSION,
    });
    assert.equal(envelope.status, "completed");
    const report = JSON.parse(
      text.decode(
        f.ctx.validation.artifactStore.verify({
          executionScopeKey: f.prepared.scope,
          binding: envelope.report,
        }),
      ),
    ) as {
      commands: {
        command: string;
        required: boolean;
        status: string;
        output_ref: string | null;
      }[];
    };
    for (const gate of artifact.gates) {
      const cmd = report.commands.find((c) => c.command === gate.commandIdentity);
      assert.ok(cmd, gate.commandIdentity);
      assert.equal(cmd!.required, true);
      assert.equal(cmd!.status, "passed");
      assert.ok(typeof cmd!.output_ref === "string" && cmd!.output_ref.length > 0);
    }
    assert.ok(
      !report.commands.some((c) =>
        c.command ===
          "cargo test --locked -p lewo_tests --test profile_audit_outbox_t100 -- --nocapture",
      ),
    );
    assert.equal(calls.length, 6);
  });

  it("13b. executor-only history remains RV-TEST-009 deviation", async () => {
    const f = await prepareValidationWorkspace();
    const validation = new ValidationService({
      config: f.ctx.config,
      parentEnv: { PATH: process.env.PATH, HOME: process.env.HOME },
      runProcess: makeFakeProcessRunner({}),
      selectGates: selectFixedGates([GIT_DIFF_CHECK_GATE]),
    });
    const reportContent = richDraftReportContent();
    const draftBinding = validation.artifactStore.publish({
      executionScopeKey: f.prepared.scope,
      logicalIdentity: "ta027:executor-history-draft",
      bytes: bytes.encode(
        JSON.stringify({
          schemaVersion: "executor-execution-draft/2",
          summary: "executor history only",
          draftMarkdown: "# draft\n",
          reportContent: {
            ...reportContent,
            commandsAttempted: [
              {
                command:
                  "cargo test --locked -p lewo_tests --test profile_audit_outbox_t100 -- --nocapture",
                status: "passed",
                exit_code: 0,
                notes: "executor ran this",
              },
              {
                command: "git diff --check",
                status: "passed",
                exit_code: 0,
                notes: "hygiene",
              },
            ],
          },
        }),
      ),
    });
    const passed = await validation.runValidation({
      ...baseRunValidationInput(f),
      executionDraft: draftBinding,
      logicalImplementationAttempt: 2,
    });
    assert.equal(passed.kind, "passed");
    if (passed.kind !== "passed") return;
    const envelope = await validation.assembleImplementationReport({
      executionScopeKey: f.prepared.scope,
      taskKey: TA009_TASK_KEY,
      reportTaskId: TA009_REPORT_TASK_ID,
      requestCorrelationId: f.prepared.correlation,
      logicalImplementationAttempt: 2,
      source: {
        kind: "validation",
        validationKind: "passed",
        validationResult: passed.validationResult,
        treeRevision: passed.validatedTreeRevision,
      },
      executionDraft: draftBinding,
      workspaceChange: f.changeBinding,
      observedPolicyVersion: SUPPORTED_AGENT_POLICY_VERSION,
    });
    const report = JSON.parse(
      text.decode(
        f.ctx.validation.artifactStore.verify({
          executionScopeKey: f.prepared.scope,
          binding: envelope.report,
        }),
      ),
    ) as {
      commands: { command: string }[];
      deviations: { rule_id?: string; description: string }[];
    };
    assert.deepEqual(
      report.commands.map((c) => c.command),
      ["git diff --check"],
    );
    assert.ok(
      report.deviations.some(
        (d) =>
          d.rule_id === "RV-TEST-009" &&
          d.description.includes("Unmatched executor command history") &&
          d.description.includes("profile_audit_outbox_t100"),
      ),
    );
  });

  it("17a. lower-level TaskContext: declared test contract + ordinary task empty", () => {
    const repoRoot = path.resolve(agentOrchestrationRoot(), "..");
    const head = runGit(repoRoot, ["rev-parse", "HEAD"]);
    const registry = new ConfigRepositoryRegistry({
      repositoryKey: "lewo",
      repositoryRoot: repoRoot,
    });
    const plan = bindTrustedPlan(
      {
        repositoryKey: "lewo",
        planSourceRevision: head,
        sourcePlanLocator: PLAN_LOCATOR,
      },
      { resolveRepositoryRoot: (k) => registry.resolve(k) },
    );
    const provider = new GitBoundTaskContextProvider({
      repositoryRegistry: registry,
    });

    const resolvedT118 = resolveTrustedTaskDefinition(plan, "t118", {
      resolveRepositoryRoot: (k) => registry.resolve(k),
    });
    const ctxT118 = provider.resolve({
      repositoryKey: "lewo",
      taskKey: "t118",
      agentPolicyVersion: SUPPORTED_AGENT_POLICY_VERSION,
      taskDefinitionAuthority: buildTrustedTaskExecutionAuthority({
        plan,
        resolved: resolvedT118,
      }),
    });
    assert.equal(ctxT118.taskNamedCommands.length, 1);
    assert.ok(
      ctxT118.taskNamedCommands.every((c) =>
        c.includes("--manifest-path backend/Cargo.toml"),
      ),
    );

    const resolvedT097 = resolveTrustedTaskDefinition(plan, "t097", {
      resolveRepositoryRoot: (k) => registry.resolve(k),
    });
    const ctxT097 = provider.resolve({
      repositoryKey: "lewo",
      taskKey: "t097",
      agentPolicyVersion: SUPPORTED_AGENT_POLICY_VERSION,
      taskDefinitionAuthority: buildTrustedTaskExecutionAuthority({
        plan,
        resolved: resolvedT097,
      }),
    });
    assert.deepEqual(ctxT097.taskNamedCommands, []);
    assert.deepEqual(
      commandsForTaskFixture("t097"),
      [],
    );
  });

  it("17b. production runDevelopmentAdoptPreflight wires a fixture frontier without reopening completed product tasks", async () => {
    const repoRoot = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-ta027-preflight-repo-"));
    // Historical product 001 is complete. Use an isolated Git-bound plan, not
    // an invented incomplete baseline in the real product repository.
    fs.cpSync(path.resolve(agentOrchestrationRoot(), "../.agent"), path.join(repoRoot, ".agent"), { recursive: true });
    fs.mkdirSync(path.dirname(path.join(repoRoot, PLAN_LOCATOR)), { recursive: true });
    fs.writeFileSync(path.join(repoRoot, PLAN_LOCATOR), [
      "## Phase 1: Fixture",
      "- [x] T099 Accepted fixture (depends: none)",
      "- [ ] T100 Implement `backend/crates/lewo_tests/tests/profile_audit_outbox_t100.rs` with `profile_audit_*` test functions (depends: T099)",
      "",
    ].join("\n"));
    fs.writeFileSync(path.join(repoRoot, BASELINE_LOCATOR), JSON.stringify({ schemaVersion: "development-completion-baseline/1", completedSourceTaskIds: ["T099"] }));
    runGit(repoRoot, ["init", "-b", "main"]);
    runGit(repoRoot, ["add", "."]);
    runGit(repoRoot, ["-c", "user.name=Test", "-c", "user.email=test@example.invalid", "-c", "core.hooksPath=/dev/null", "commit", "-m", "fixture"]);
    const head = runGit(repoRoot, ["rev-parse", "HEAD"]);
    const layout = makeDevCapabilityLayout("lewo-ta027-preflight-");
    const proof = fakeDevelopmentRuntimeFreshnessProof({
      repositoryKey: "lewo",
      repositoryRoot: repoRoot,
      packageRoot: agentOrchestrationRoot(),
    });
    try {
      const env = applyDevelopmentLocalDefaults({
        PATH: process.env.PATH,
        HOME: process.env.HOME,
        LEWO_RUNTIME_MODE: "development",
        LEWO_REPOSITORY_KEY: "lewo",
        LEWO_REPOSITORY_ROOT: repoRoot,
        LEWO_STORAGE_ROOT: layout.baseRoot,
      });
      const result = await runDevelopmentAdoptPreflight(
        {
          repositoryKey: "lewo",
          planSourceRevision: head,
          sourcePlanLocator: PLAN_LOCATOR,
          baselineSourceLocator: BASELINE_LOCATOR,
        },
        env,
        {
          proveRuntimeFreshness: () => proof,
          assertTemporalReachable: async () => {
            // Harness: no live Temporal; production path still builds result.
          },
          assertReviewerCapabilities: () => {
            // Harness: no live Codex probe.
          },
          resolveModelRuntime: () => ({
            profileSchemaVersion: "model-runtime-profile/1",
            profileDigest:
              "model-runtime-profile/1:sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            executor: {
              backend: "codex",
              model: "gpt-5.6-terra",
              reasoningEffort: "high",
            },
            reviewer: {
              backend: "cursor",
              model: "grok-4.6",
              reasoningEffort: "high",
            },
          }),
        },
      );

      assert.equal(result.ok, true);
      const expectedNextKey = "t100";
      assert.equal(result.nextEligibleTask.taskKey, expectedNextKey);
      assert.equal(result.taskContext.taskKey, expectedNextKey);
      assert.equal(result.taskContext.repositoryKey, "lewo");
      assert.equal(
        result.taskContext.taskNamedCommandsAuthority,
        ORDINARY_CHECKS_TASK_NAMED_COMMANDS_AUTHORITY_SOURCE,
      );
      const expectedCmds = commandsForTaskFixture(expectedNextKey);
      assert.deepEqual(result.taskContext.taskNamedCommands, expectedCmds);
      // Sparse t100 authority remains in the production table after the live
      // frontier moves past t100. Do not treat this as a second hardcoded
      // current-frontier canary — TA019 H owns that edge.
      assert.equal(T100_SPARSE.length, 1);
      assert.ok(
        T100_SPARSE.every((c) => c.includes("--manifest-path backend/Cargo.toml")),
      );
      assert.ok(
        T100_SPARSE.some(
          (c) =>
            c.includes("--test profile_audit_outbox_t100") &&
            c.includes("--nocapture"),
        ),
      );
      // Prove values came from production result construction — not a local
      // reconstruct. New adopt preflight freezes ordinary-checks authority.
      assert.equal(
        Object.prototype.hasOwnProperty.call(result.taskContext, "taskNamedCommands"),
        true,
      );
      assert.equal(result.workerLiveness, "live_current");
      assert.equal(result.modelInference, "not_invoked");
      assert.equal(result.modelRuntime.reviewer.backend, "cursor");
      assert.equal(result.modelRuntime.reviewer.model, "grok-4.6");
      assert.equal(result.modelRuntime.reviewer.reasoningEffort, "high");
      assert.ok(result.baseline && result.baseline.baselineCompletedCount > 0);
    } finally {
      fs.rmSync(layout.baseRoot, { recursive: true, force: true });
      fs.rmSync(repoRoot, { recursive: true, force: true });
    }
  });

  it("18. TA026 identity binds new authority sources under src/", () => {
    const files = listIdentitySourceFiles(agentOrchestrationRoot());
    assert.ok(files.includes("validation/cargo-grammar.ts"));
    assert.ok(files.includes("validation/gates-path.ts"));
    assert.ok(files.includes("validation/gates.ts"));
    assert.ok(files.includes("workspace/task-named-commands-authority.ts"));
    assert.ok(files.includes("client/development-preflight.ts"));
  });

  it("19. validation child env excludes credentials and unsafe ambient controls", () => {
    const env = buildValidationChildEnvironment({
      PATH: "/usr/bin",
      HOME: "/home/lewo",
      OPENAI_API_KEY: "sk-test",
      CODEX_API_KEY: "codex-secret",
      NODE_OPTIONS: "--require ./evil.js",
      DOCKER_HOST: "unix:///var/run/docker.sock",
      DOCKER_CONTEXT: "desktop-linux",
      npm_config_userconfig: "/tmp/evil.npmrc",
    });
    assert.equal(env.OPENAI_API_KEY, undefined);
    assert.equal(env.CODEX_API_KEY, undefined);
    assert.equal(env.NODE_OPTIONS, undefined);
    assert.equal(env.DOCKER_HOST, undefined);
    assert.equal(env.DOCKER_CONTEXT, undefined);
    assert.equal(env.npm_config_userconfig, undefined);
    assert.equal(env.CI, "1");
    assert.equal(env.GIT_TERMINAL_PROMPT, "0");
    assert.equal(env.PATH, "/usr/bin");
    assert.equal(env.HOME, "/home/lewo");
  });
});

describe("TA027 cargo grammar closed surface", () => {
  it("accepts T100-equivalent trusted forms with --manifest-path", () => {
    for (const identity of [
      ...LEWO_BACKEND_RUST_FAMILY_COMMANDS,
      ...T100_SPARSE,
    ]) {
      const resolved = resolveRequiredCommandIdentity(identity);
      assert.equal(resolved.kind, "resolved", identity);
      if (resolved.kind !== "resolved") return;
      assert.equal(resolved.gate.argv[0], "cargo");
      assert.ok(resolved.gate.argv.includes("--manifest-path"));
      assert.ok(resolved.gate.argv.includes(LEWO_BACKEND_MANIFEST_PATH));
    }
  });
});
