import assert from "node:assert/strict";
import { describe, it } from "node:test";
import {
  buildChildEnvironment,
  CHILD_ENV_ALLOWLIST,
} from "../src/executor/providers/types.js";
import {
  assertProviderChildEnvironmentClean,
  buildBubblewrapArgv,
  wrapProviderInvocationForSandbox,
} from "../src/runtime/provider-sandbox.js";
import { isOrchestrationBoundaryError } from "../src/storage/errors.js";

describe("provider child environment + sandbox", () => {
  it("buildChildEnvironment strips Temporal secrets and capability roots", () => {
    const child = buildChildEnvironment({
      PATH: "/usr/bin",
      TEMPORAL_TLS_KEY_PATH: "/secret/key.pem",
      TEMPORAL_ADDRESS: "127.0.0.1:7233",
      LEWO_CAP_ARTIFACTS_EXECUTOR: "/var/lib/cap",
      LEWO_REPOSITORY_ROOT: "/srv/repo",
      GIT_DIR: "/evil",
      DOCKER_HOST: "unix:///var/run/docker.sock",
      OPENAI_API_KEY: "provider-only",
      SSH_AUTH_SOCK: "/tmp/ssh",
    });
    assert.equal(child.OPENAI_API_KEY, "provider-only");
    assert.equal(child.TEMPORAL_TLS_KEY_PATH, undefined);
    assert.equal(child.LEWO_CAP_ARTIFACTS_EXECUTOR, undefined);
    assert.equal(child.LEWO_REPOSITORY_ROOT, undefined);
    assert.equal(child.GIT_DIR, undefined);
    assert.equal(child.DOCKER_HOST, undefined);
    assert.equal(child.SSH_AUTH_SOCK, undefined);
    assertProviderChildEnvironmentClean(child);
    for (const key of CHILD_ENV_ALLOWLIST) {
      assert.ok(typeof key === "string");
    }
  });

  it("production sandbox wraps provider argv with bubblewrap and fails closed without substrate", () => {
    const base = {
      backend: "codex" as const,
      executable: "/usr/bin/codex",
      args: ["exec", "do-work"],
      cwd: "/work/tree",
      env: buildChildEnvironment({ PATH: "/usr/bin", HOME: "/home/x" }),
    };
    const wrapped = wrapProviderInvocationForSandbox(base, {
      env: { LEWO_RUNTIME_MODE: "production", LEWO_PROVIDER_SANDBOX: "bubblewrap" },
      bubblewrapAvailable: true,
      plan: {
        role: "executor",
        readWriteMounts: [{ hostPath: "/work/tree" }],
        readOnlyMounts: [],
      },
    });
    assert.equal(wrapped.executable, "bwrap");
    assert.ok(wrapped.args.includes("--die-with-parent"));
    assert.ok(wrapped.args.includes("--unshare-pid"));
    assert.ok(wrapped.args.includes("/usr/bin/codex"));
    assert.doesNotMatch(wrapped.args.join(" "), /TEMPORAL_TLS_KEY/);

    assert.throws(
      () =>
        wrapProviderInvocationForSandbox(base, {
          env: { LEWO_RUNTIME_MODE: "production" },
          bubblewrapAvailable: false,
          plan: {
            role: "executor",
            readWriteMounts: [{ hostPath: "/work/tree" }],
            readOnlyMounts: [],
          },
        }),
      (err: unknown) => isOrchestrationBoundaryError(err),
    );

    const argv = buildBubblewrapArgv(
      {
        role: "reviewer",
        readWriteMounts: [{ hostPath: "/out" }],
        readOnlyMounts: [{ hostPath: "/view", readOnly: true }],
      },
      base,
    );
    assert.ok(argv.args.includes("--ro-bind"));
    assert.ok(argv.args.includes("--cap-drop"));
  });

  it("development mode does not require bubblewrap", () => {
    const base = {
      backend: "codex" as const,
      executable: "/usr/bin/codex",
      args: ["exec"],
      cwd: "/work",
      env: buildChildEnvironment({ PATH: "/usr/bin" }),
    };
    const out = wrapProviderInvocationForSandbox(base, {
      env: { LEWO_RUNTIME_MODE: "development" },
      bubblewrapAvailable: false,
    });
    assert.equal(out.executable, "/usr/bin/codex");
  });

  it("Cursor reviewer sandbox is required even in development", () => {
    const base = {
      backend: "cursor" as const,
      executable: "/usr/bin/true",
      args: ["--print", "--mode", "ask"],
      cwd: "/view",
      env: buildChildEnvironment({ PATH: "/usr/bin" }),
    };
    assert.throws(
      () =>
        wrapProviderInvocationForSandbox(base, {
          env: { LEWO_RUNTIME_MODE: "development" },
          bubblewrapAvailable: false,
          requirement: "always",
          plan: {
            role: "reviewer",
            readWriteMounts: [{ hostPath: "/out" }],
            readOnlyMounts: [{ hostPath: "/view", readOnly: true }],
          },
        }),
      (err: unknown) => isOrchestrationBoundaryError(err),
    );
    const wrapped = wrapProviderInvocationForSandbox(base, {
      env: { LEWO_RUNTIME_MODE: "development" },
      bubblewrapAvailable: true,
      requirement: "always",
      plan: {
        role: "reviewer",
        readWriteMounts: [{ hostPath: "/out" }],
        readOnlyMounts: [{ hostPath: "/view", readOnly: true }],
      },
    });
    assert.equal(wrapped.executable, "bwrap");
  });
});
