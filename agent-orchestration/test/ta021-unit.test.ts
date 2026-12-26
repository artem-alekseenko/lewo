/**
 * TA021 — Local Development Operator CLI Defaults Parity.
 *
 * Exercises the shared operator CLI environment composition boundary
 * (`applyDevelopmentOperatorEnvironment`), not only
 * `applyDevelopmentLocalDefaults` in isolation.
 */

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { describe, it } from "node:test";
import { loadAuthorizedRerunBaseAuthority } from "../src/client/rerun-base-authority.js";
import { adoptDevelopmentRunWorkflow } from "../src/client/start-development-run.js";
import { SUPPORTED_ORCHESTRATION_POLICY_VERSION } from "../src/contracts/enums.js";
import {
  DEFAULT_DEVELOPMENT_COMMIT_TARGET_REF,
  DEFAULT_DEVELOPMENT_EXECUTOR_BACKEND,
  DEFAULT_DEVELOPMENT_REPOSITORY_KEY,
  DEFAULT_DEVELOPMENT_REVIEWER_BACKEND,
  DEFAULT_DEVELOPMENT_STORAGE_ROOT,
} from "../src/runtime/development-local-defaults.js";
import {
  applyDevelopmentOperatorEnvironment,
  DEVELOPMENT_OPERATOR_SHARED_ENV_KEYS,
  readDevelopmentOperatorSharedEnv,
} from "../src/runtime/development-operator-environment.js";
import {
  DEFAULT_TEMPORAL_ADDRESS,
  DEFAULT_TEMPORAL_NAMESPACE,
  loadTemporalConnectionConfig,
} from "../src/runtime/temporal-connection.js";
import { isOrchestrationBoundaryError } from "../src/storage/errors.js";
import { agentOrchestrationRoot } from "./helpers/package-paths.js";

const PACKAGE_ROOT = agentOrchestrationRoot();
const SRC_ROOT = path.join(PACKAGE_ROOT, "src");
const REPO_ROOT = path.resolve(PACKAGE_ROOT, "..");

const ABSENT_LOCAL_KEYS = [
  "LEWO_RUNTIME_MODE",
  "LEWO_REPOSITORY_KEY",
  "LEWO_REPOSITORY_ROOT",
  "LEWO_STORAGE_ROOT",
  "TEMPORAL_ADDRESS",
  "TEMPORAL_NAMESPACE",
  "LEWO_COMMIT_TARGET_REF",
  "LEWO_EXECUTOR_BACKEND",
  "LEWO_REVIEWER_BACKEND",
  "LEWO_COMMIT_AUTHOR_NAME",
  "LEWO_COMMIT_AUTHOR_EMAIL",
] as const;

const SECRET_ENV_KEYS = [
  "CODEX_API_KEY",
  "OPENAI_API_KEY",
  "GITHUB_TOKEN",
  "GH_TOKEN",
  "LEWO_PUBLICATION_GITHUB_TOKEN_PATH",
  "LEWO_PUBLICATION_SSH_PRIVATE_KEY_PATH",
  "SSH_PRIVATE_KEY",
  "TEMPORAL_TLS_KEY_PATH",
] as const;

function gitTopLevel(cwd: string): string {
  const result = spawnSync("git", ["rev-parse", "--show-toplevel"], {
    cwd,
    encoding: "utf8",
    shell: false,
  });
  assert.equal(result.status, 0, result.stderr);
  return (result.stdout ?? "").trim();
}

/** Mimic a clean operator shell with local non-secret vars absent. */
function absentLocalOperatorEnv(): NodeJS.ProcessEnv {
  const env: NodeJS.ProcessEnv = {
    PATH: process.env.PATH,
    HOME: process.env.HOME,
  };
  for (const key of ABSENT_LOCAL_KEYS) {
    delete env[key];
  }
  for (const key of SECRET_ENV_KEYS) {
    delete env[key];
  }
  return env;
}

/**
 * Preflight CLI composition: apply operator boundary before any config load
 * (same call site pattern as development-preflight-main.ts).
 */
function composePreflightOperatorEnv(
  base: NodeJS.ProcessEnv,
  options?: { packageRoot?: string; repositoryRoot?: string },
): NodeJS.ProcessEnv {
  const env = { ...base };
  const applyOptions: {
    packageRoot?: string;
    repositoryRoot?: string;
  } = {
    packageRoot: options?.packageRoot ?? PACKAGE_ROOT,
  };
  if (options?.repositoryRoot !== undefined) {
    applyOptions.repositoryRoot = options.repositoryRoot;
  }
  applyDevelopmentOperatorEnvironment(env, applyOptions);
  return env;
}

/**
 * Adopt / start / pause / resume / query / result CLI composition:
 * same shared boundary as development-run-main.ts.
 */
function composeAdoptOperatorEnv(
  base: NodeJS.ProcessEnv,
  options?: { packageRoot?: string; repositoryRoot?: string },
): NodeJS.ProcessEnv {
  const env = { ...base };
  const applyOptions: {
    packageRoot?: string;
    repositoryRoot?: string;
  } = {
    packageRoot: options?.packageRoot ?? PACKAGE_ROOT,
  };
  if (options?.repositoryRoot !== undefined) {
    applyOptions.repositoryRoot = options.repositoryRoot;
  }
  applyDevelopmentOperatorEnvironment(env, applyOptions);
  return env;
}

function boundary(code?: string) {
  return (error: unknown) => {
    assert.ok(isOrchestrationBoundaryError(error), String(error));
    if (code !== undefined) {
      assert.equal(error.code, code);
    }
    return true;
  };
}

function readSource(relativePath: string): string {
  return fs.readFileSync(path.join(SRC_ROOT, relativePath), "utf8");
}

describe("TA021 A — absent local env → operator defaults applied", () => {
  it("applies expected non-secret defaults via the operator CLI boundary", () => {
    const env = composeAdoptOperatorEnv(absentLocalOperatorEnv());
    const shared = readDevelopmentOperatorSharedEnv(env);

    assert.equal(shared.LEWO_RUNTIME_MODE, "development");
    assert.equal(shared.LEWO_REPOSITORY_KEY, DEFAULT_DEVELOPMENT_REPOSITORY_KEY);
    assert.equal(shared.LEWO_REPOSITORY_KEY, "lewo");
    assert.equal(shared.TEMPORAL_ADDRESS, DEFAULT_TEMPORAL_ADDRESS);
    assert.equal(shared.TEMPORAL_ADDRESS, "127.0.0.1:7233");
    assert.equal(shared.TEMPORAL_NAMESPACE, DEFAULT_TEMPORAL_NAMESPACE);
    assert.equal(shared.TEMPORAL_NAMESPACE, "lewo-agent-dev");
    assert.equal(shared.LEWO_STORAGE_ROOT, DEFAULT_DEVELOPMENT_STORAGE_ROOT);
    assert.equal(
      shared.LEWO_STORAGE_ROOT,
      path.join(os.homedir(), ".local", "share", "lewo-agent-orchestration"),
    );
    assert.equal(shared.LEWO_EXECUTOR_BACKEND, DEFAULT_DEVELOPMENT_EXECUTOR_BACKEND);
    assert.equal(shared.LEWO_REVIEWER_BACKEND, DEFAULT_DEVELOPMENT_REVIEWER_BACKEND);
    assert.equal(shared.LEWO_COMMIT_TARGET_REF, DEFAULT_DEVELOPMENT_COMMIT_TARGET_REF);
    assert.equal(shared.LEWO_COMMIT_TARGET_REF, "refs/heads/main");
  });
});

describe("TA021 B — preflight and adopt share identical local defaults", () => {
  it("resolves the same shared authority/config fields under identical absent env", () => {
    const base = absentLocalOperatorEnv();
    const preflightEnv = composePreflightOperatorEnv(base);
    const adoptEnv = composeAdoptOperatorEnv(base);

    const preflightShared = readDevelopmentOperatorSharedEnv(preflightEnv);
    const adoptShared = readDevelopmentOperatorSharedEnv(adoptEnv);

    assert.deepEqual(preflightShared, adoptShared);

    for (const key of DEVELOPMENT_OPERATOR_SHARED_ENV_KEYS) {
      assert.equal(preflightEnv[key], adoptEnv[key], key);
    }

    // Both composition paths can load Temporal + adopt authority without a
    // giant export block (config resolution only — no Workflow start).
    const temporalPreflight = loadTemporalConnectionConfig(preflightEnv);
    const temporalAdopt = loadTemporalConnectionConfig(adoptEnv);
    assert.equal(temporalPreflight.address, temporalAdopt.address);
    assert.equal(temporalPreflight.namespace, temporalAdopt.namespace);
    assert.equal(temporalPreflight.mode, "development");

    const authorityPreflight = loadAuthorizedRerunBaseAuthority(preflightEnv);
    const authorityAdopt = loadAuthorizedRerunBaseAuthority(adoptEnv);
    assert.equal(authorityPreflight.repositoryKey, authorityAdopt.repositoryKey);
    assert.equal(authorityPreflight.repositoryRoot, authorityAdopt.repositoryRoot);
    assert.equal(authorityPreflight.targetRef, authorityAdopt.targetRef);
  });
});

describe("TA021 C — explicit local env overrides preserved", () => {
  it("does not overwrite explicit non-empty operator values", () => {
    const customRoot = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-ta021-"));
    try {
      const env = composeAdoptOperatorEnv({
        ...absentLocalOperatorEnv(),
        LEWO_REPOSITORY_KEY: "custom",
        TEMPORAL_NAMESPACE: "custom-ns",
        LEWO_STORAGE_ROOT: customRoot,
      });
      const shared = readDevelopmentOperatorSharedEnv(env);
      assert.equal(shared.LEWO_REPOSITORY_KEY, "custom");
      assert.equal(shared.TEMPORAL_NAMESPACE, "custom-ns");
      assert.equal(shared.LEWO_STORAGE_ROOT, customRoot);
      assert.notEqual(shared.LEWO_REPOSITORY_KEY, "lewo");
      assert.notEqual(shared.TEMPORAL_NAMESPACE, "lewo-agent-dev");
      assert.notEqual(shared.LEWO_STORAGE_ROOT, DEFAULT_DEVELOPMENT_STORAGE_ROOT);
    } finally {
      fs.rmSync(customRoot, { recursive: true, force: true });
    }
  });
});

describe("TA021 D/E — production mode → no development defaults / fail closed", () => {
  it("does not synthesize LEWO_REPOSITORY_KEY under production mode", () => {
    const env: NodeJS.ProcessEnv = {
      ...absentLocalOperatorEnv(),
      LEWO_RUNTIME_MODE: "production",
    };
    applyDevelopmentOperatorEnvironment(env, { packageRoot: PACKAGE_ROOT });

    assert.equal(env.LEWO_RUNTIME_MODE, "production");
    assert.equal(env.LEWO_REPOSITORY_KEY, undefined);
    assert.equal(env.LEWO_REPOSITORY_ROOT, undefined);
    assert.equal(env.LEWO_STORAGE_ROOT, undefined);
    assert.equal(env.TEMPORAL_ADDRESS, undefined);
    assert.equal(env.TEMPORAL_NAMESPACE, undefined);
    assert.equal(env.LEWO_COMMIT_TARGET_REF, undefined);
    assert.equal(env.LEWO_EXECUTOR_BACKEND, undefined);
    assert.equal(env.LEWO_REVIEWER_BACKEND, undefined);
    assert.equal(env.LEWO_COMMIT_AUTHOR_NAME, undefined);
    assert.equal(env.LEWO_COMMIT_AUTHOR_EMAIL, undefined);
  });

  it("production missing repository key fails closed on development client authority path", () => {
    const env: NodeJS.ProcessEnv = {
      ...absentLocalOperatorEnv(),
      LEWO_RUNTIME_MODE: "production",
    };
    applyDevelopmentOperatorEnvironment(env, { packageRoot: PACKAGE_ROOT });

    assert.throws(
      () => loadAuthorizedRerunBaseAuthority(env),
      boundary("orchestration_invariant_failed"),
    );
    assert.throws(() => loadAuthorizedRerunBaseAuthority(env), (error: unknown) => {
      assert.ok(isOrchestrationBoundaryError(error));
      assert.match(error.message, /LEWO_REPOSITORY_KEY must be set/);
      return true;
    });
    assert.notEqual(env.LEWO_REPOSITORY_KEY, "lewo");
  });
});

describe("TA021 F — repository root derives from Git top-level", () => {
  it("sets LEWO_REPOSITORY_ROOT to git rev-parse --show-toplevel", () => {
    const expected = gitTopLevel(PACKAGE_ROOT);
    assert.equal(expected, REPO_ROOT);

    const env = composeAdoptOperatorEnv(absentLocalOperatorEnv());
    assert.equal(env.LEWO_REPOSITORY_ROOT, expected);
  });
});

describe("TA021 G — helper runs before adopt config/authority load", () => {
  it("CLI entrypoints invoke applyDevelopmentOperatorEnvironment before config work", () => {
    const runMain = readSource("client/development-run-main.ts");
    const preflightMain = readSource("client/development-preflight-main.ts");
    const publishMain = readSource("client/development-publish-main.ts");

    assert.match(runMain, /applyDevelopmentOperatorEnvironment\(process\.env\)/);
    assert.match(preflightMain, /applyDevelopmentOperatorEnvironment\(process\.env\)/);
    assert.match(publishMain, /applyDevelopmentOperatorEnvironment\(process\.env\)/);

    // Preflight no longer calls the lower-level helper directly.
    assert.doesNotMatch(preflightMain, /applyDevelopmentLocalDefaults/);
    assert.doesNotMatch(runMain, /applyDevelopmentLocalDefaults/);

    const adoptIdx = runMain.indexOf('case "adopt"');
    const helperIdx = runMain.indexOf(
      "applyDevelopmentOperatorEnvironment(process.env)",
    );
    assert.ok(helperIdx >= 0);
    assert.ok(adoptIdx > helperIdx, "operator env must run before adopt branch");
  });

  it("absent env without operator boundary cannot load adopt authority", () => {
    const env = absentLocalOperatorEnv();
    assert.throws(
      () => loadAuthorizedRerunBaseAuthority(env),
      (error: unknown) => {
        assert.ok(isOrchestrationBoundaryError(error));
        assert.match(error.message, /LEWO_REPOSITORY_KEY must be set/);
        return true;
      },
    );

    const prepared = composeAdoptOperatorEnv(env);
    const authority = loadAuthorizedRerunBaseAuthority(prepared);
    assert.equal(authority.repositoryKey, "lewo");
    assert.equal(authority.targetRef, "refs/heads/main");
  });
});

describe("TA021 H — invalid config → no Temporal Workflow start", () => {
  it("adopt path fails before workflow.start when repository key is missing", async () => {
    let startCalls = 0;
    const client = {
      workflow: {
        start: async () => {
          startCalls += 1;
          return {
            workflowId: "should-not-start",
            firstExecutionRunId: "should-not-start",
          };
        },
      },
    };

    const env: NodeJS.ProcessEnv = {
      ...absentLocalOperatorEnv(),
      LEWO_RUNTIME_MODE: "production",
    };
    applyDevelopmentOperatorEnvironment(env, { packageRoot: PACKAGE_ROOT });

    await assert.rejects(
      () =>
        adoptDevelopmentRunWorkflow(
          client as never,
          { address: "127.0.0.1:7233", namespace: "lewo-agent-dev" },
          {
            repositoryKey: "lewo",
            planSourceRevision: "0".repeat(40),
            sourcePlanLocator:
              "agent-orchestration/test/fixtures/plans/product-plan.md",
            baselineSourceLocator:
              "agent-orchestration/test/fixtures/plans/product-plan-baseline.json",
            orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
            policyVersion: "1.0.0",
          },
          {
            loadBaseAuthority: () => loadAuthorizedRerunBaseAuthority(env),
            createCorrelationId: () => "should-not-be-needed",
          },
        ),
      (error: unknown) => {
        assert.ok(isOrchestrationBoundaryError(error));
        assert.match(error.message, /LEWO_REPOSITORY_KEY must be set/);
        return true;
      },
    );
    assert.equal(startCalls, 0);
  });
});

describe("TA021 I — pause/resume/query/result use local Temporal defaults", () => {
  it("operator boundary supplies Temporal defaults without a giant export block", () => {
    const env = composeAdoptOperatorEnv(absentLocalOperatorEnv());
    const config = loadTemporalConnectionConfig(env);
    assert.equal(config.mode, "development");
    assert.equal(config.address, "127.0.0.1:7233");
    assert.equal(config.namespace, "lewo-agent-dev");
  });
});

describe("TA021 J — no secrets synthesized", () => {
  it("does not invent token/key/credential env vars", () => {
    const env = composeAdoptOperatorEnv(absentLocalOperatorEnv());
    for (const key of SECRET_ENV_KEYS) {
      assert.equal(env[key], undefined, key);
    }
    // Publication credential paths are never defaulted.
    assert.equal(env.LEWO_PUBLICATION_MODE, undefined);
    assert.equal(env.LEWO_PUBLICATION_REMOTE_URL, undefined);
  });
});

describe("TA021 K — no shell:true introduced", () => {
  it("operator environment and CLI entrypoints keep shell:false / argv arrays", () => {
    const files = [
      "runtime/development-operator-environment.ts",
      "runtime/development-local-defaults.ts",
      "client/development-run-main.ts",
      "client/development-preflight-main.ts",
      "client/development-publish-main.ts",
    ];
    for (const relative of files) {
      const source = readSource(relative);
      assert.doesNotMatch(source, /shell\s*:\s*true/, relative);
    }

    const defaults = readSource("runtime/development-local-defaults.ts");
    assert.match(defaults, /shell:\s*false/);
  });
});
