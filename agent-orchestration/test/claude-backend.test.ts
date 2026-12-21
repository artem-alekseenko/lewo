/**
 * Claude Code CLI backend for executor and reviewer.
 *
 * No test invokes Claude inference. The live smoke run is
 * scripts/claude-backend-smoke.cjs (operator-invoked, subscription billed).
 */

import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { describe, it } from "node:test";
import { decodeModelRuntimeProfile } from "../src/decode/model-runtime-profile.js";
import { DecodeError } from "../src/decode/errors.js";
import {
  applyModelRuntimeProfileToEnv,
  persistModelRuntimeProfile,
} from "../src/runtime/model-runtime-profile.js";
import {
  parseClaudeHelp,
  resolveClaudeInvocationModel,
  type ClaudeCapabilityCatalog,
} from "../src/runtime/model-runtime-capability.js";
import {
  proveModelRuntimeProfilePins,
  resolveModelRuntimeAuthority,
} from "../src/runtime/model-runtime-authority.js";
import {
  parseDevelopmentModelsInitArgv,
  parseDevelopmentModelsSetArgv,
} from "../src/client/development-models-cli.js";
import {
  readClaudeTokenUsage,
  summarizeClaudePrintResult,
  extractTrustedTokenUsageFromStructuredMetadata,
} from "../src/runtime/model-invocation-resource-usage.js";
import { observeBackendModelEvidence } from "../src/runtime/model-invocation-provenance.js";
import {
  assertClaudeExecutorSandboxDependencies,
  buildChildEnvironment,
  CHILD_ENV_ALLOWLIST,
  createAgentExecutor,
  CLAUDE_EXECUTOR_SANDBOX_SETTINGS,
} from "../src/executor/providers/index.js";
import { CREDENTIAL_ENV_KEYS } from "../src/executor/result-publish.js";
import {
  assertClaudeReviewerArgsReadOnly,
  createReviewerProvider,
  CLAUDE_REVIEWER_TOOLS,
} from "../src/reviewer/providers/index.js";
import { extractClaudeReviewResultBytes } from "../src/reviewer/model.js";
import { assertClaudeReviewerCapabilities } from "../src/reviewer/provider-capability.js";
import { resourceAccountingCapabilityForBackend } from "../src/runtime/resource-accounting-capability.js";
import type { ExecutorRuntimeConfig } from "../src/executor/config.js";
import type { ReviewerRuntimeConfig } from "../src/reviewer/config.js";
import { OrchestrationBoundaryError } from "../src/storage/errors.js";
import { applyDevelopmentLocalDefaults } from "../src/runtime/development-local-defaults.js";
import { ta029CodexCatalog } from "./helpers/ta029-fixtures.js";

/** Excerpt of `claude --help` 2.1.353 with every line the parser reads. */
export const CLAUDE_HELP_SAMPLE = `Usage: claude [options] [command] [prompt]
  --disable-slash-commands              Disable all skills and commands
  --disallowedTools, --disallowed-tools <tools...>
  --effort <level>                      Effort level for the current session
                                        (low, medium, high, xhigh, max)
  --model <model>                       Model for the current session. Use an
  --no-session-persistence              Don't save sessions to disk; they can't
  --output-format <format>              Output format (only works with --print):
                                        "text" (default), "json" (single
                                        result), or "stream-json" (realtime
  --permission-mode <mode>              Permission mode to use for the session
                                        (choices: "acceptEdits", "auto",
                                        "bypassPermissions", "manual",
                                        "dontAsk", "plan")
  -p, --print                           Print response and exit (useful for
  --restricted                          Restricted mode: removes the built-in
  --settings <file-or-json>             Settings file or JSON string to load
  --strict-mcp-config                   Only use built-in MCP servers and those
  --tools <tools...>                    Built-in tools to make available: "" for
`;

const CLAUDE_VERSION_SAMPLE = "2.1.353 (Claude Code)\n";

/** Real `claude -p --output-format json` result (haiku, trimmed). */
const CLAUDE_RESULT_SAMPLE = {
  type: "result",
  subtype: "success",
  is_error: false,
  duration_ms: 645,
  duration_api_ms: 585,
  num_turns: 1,
  result: "ok",
  session_id: "3643eeb7-0cf9-4969-856d-c7ef97fd933b",
  total_cost_usd: 0.00067569,
  usage: {
    input_tokens: 2,
    cache_creation_input_tokens: 3335,
    cache_read_input_tokens: 649,
    output_tokens: 4,
    output_tokens_details: { thinking_tokens: 0 },
  },
  modelUsage: {
    "claude-haiku-5-5": { inputTokens: 2, outputTokens: 4, costUSD: 0.00067569 },
  },
};

function bytes(value: unknown): Uint8Array {
  return new TextEncoder().encode(JSON.stringify(value));
}

function claudeCatalog(): ClaudeCapabilityCatalog {
  return parseClaudeHelp(CLAUDE_HELP_SAMPLE, CLAUDE_VERSION_SAMPLE);
}

function isBoundary(err: unknown): boolean {
  return err instanceof OrchestrationBoundaryError &&
    err.code === "orchestration_invariant_failed";
}

function executorConfig(overrides: Partial<ExecutorRuntimeConfig> = {}): ExecutorRuntimeConfig {
  return {
    capabilities: {} as ExecutorRuntimeConfig["capabilities"],
    backend: "claude",
    claudeModel: "claude-opus-5-5",
    claudeInvocationModel: "claude-opus-5-5",
    reasoningEffort: "high",
    processTimeoutMs: 1_000,
    maxStdoutBytes: 4_096,
    maxStderrBytes: 4_096,
    codexExecutable: "codex",
    cursorAgentExecutable: "agent",
    claudeExecutable: "claude",
    ...overrides,
  };
}

function reviewerConfig(overrides: Partial<ReviewerRuntimeConfig> = {}): ReviewerRuntimeConfig {
  return {
    capabilities: {} as ReviewerRuntimeConfig["capabilities"],
    backend: "claude",
    claudeModel: "claude-opus-5-5",
    claudeInvocationModel: "claude-opus-5-5",
    reasoningEffort: "high",
    processTimeoutMs: 1_000,
    maxStdoutBytes: 4_096,
    maxStderrBytes: 4_096,
    codexExecutable: "codex",
    cursorAgentExecutable: "agent",
    claudeExecutable: "claude",
    ...overrides,
  };
}

function profile(executorModel = "claude-opus-5-5", executorEffort = "high") {
  return {
    schemaVersion: "model-runtime-profile/1" as const,
    roles: {
      executor: { backend: "claude" as const, model: executorModel, reasoningEffort: executorEffort },
      reviewer: { backend: "codex" as const, model: "gpt-6.2-sol", reasoningEffort: "high" },
    },
  };
}

describe("claude backend: profile decoder and CLI parsing", () => {
  it("decodes claude roles and keeps codex/cursor roles unchanged", () => {
    const decoded = decodeModelRuntimeProfile(profile());
    assert.equal(decoded.roles.executor.backend, "claude");
    assert.equal(decoded.roles.reviewer.backend, "codex");
    const cursor = decodeModelRuntimeProfile({
      schemaVersion: "model-runtime-profile/1",
      roles: {
        executor: { backend: "cursor", model: "grok-4.6", reasoningEffort: "high" },
        reviewer: { backend: "codex", model: "gpt-6.2-sol", reasoningEffort: "high" },
      },
    });
    assert.equal(cursor.roles.executor.backend, "cursor");
  });

  it("accepts every documented claude effort and rejects others", () => {
    for (const effort of ["low", "medium", "high", "xhigh", "max"]) {
      decodeModelRuntimeProfile(profile("claude-opus-5-5", effort));
    }
    for (const effort of ["minimal", "none", "high-fast"]) {
      assert.throws(
        () => decodeModelRuntimeProfile(profile("claude-opus-5-5", effort)),
        DecodeError,
      );
    }
  });

  it("rejects unknown backends", () => {
    const bad = profile();
    assert.throws(
      () =>
        decodeModelRuntimeProfile({
          ...bad,
          roles: { ...bad.roles, executor: { ...bad.roles.executor, backend: "anthropic" } },
        }),
      /must be codex, cursor or claude/,
    );
  });

  it("parses set and init with --backend claude", () => {
    assert.deepEqual(
      parseDevelopmentModelsSetArgv([
        "--role", "executor", "--backend", "claude",
        "--model", "claude-opus-5-5", "--reasoning-effort", "high",
      ]),
      { role: "executor", backend: "claude", model: "claude-opus-5-5", reasoningEffort: "high" },
    );
    const init = parseDevelopmentModelsInitArgv([
      "--executor-backend", "claude", "--executor-model", "claude-opus-5-5",
      "--executor-reasoning-effort", "high",
      "--reviewer-backend", "claude", "--reviewer-model", "claude-sonnet-5-5",
      "--reviewer-reasoning-effort", "medium",
    ]);
    assert.equal(init.executorBackend, "claude");
    assert.equal(init.reviewerBackend, "claude");
    assert.throws(
      () =>
        parseDevelopmentModelsSetArgv([
          "--role", "executor", "--backend", "anthropic",
          "--model", "claude-opus-5-5", "--reasoning-effort", "high",
        ]),
      /--backend must be codex, cursor or claude/,
    );
  });
});

describe("claude backend: model pin proof", () => {
  it("parses the CLI help contract", () => {
    const catalog = claudeCatalog();
    assert.equal(catalog.cliVersion, "2.1.353");
    assert.deepEqual(catalog.effortLevels, ["low", "medium", "high", "xhigh", "max"]);
    assert.equal(catalog.printDocumented, true);
    assert.equal(catalog.restrictedDocumented, true);
    assert.equal(catalog.strictMcpConfigDocumented, true);
  });

  it("accepts every allowlisted model and returns it unchanged", () => {
    for (const model of ["claude-opus-5-5", "claude-sonnet-5-5", "claude-haiku-5-5", "claude-fable-5-2"]) {
      assert.equal(
        resolveClaudeInvocationModel({
          selection: { backend: "claude", model, reasoningEffort: "high" },
          catalog: claudeCatalog(),
        }),
        model,
      );
    }
  });

  it("rejects unknown ids, aliases and undocumented efforts", () => {
    for (const model of ["opus", "claude-opus-4-1", "claude-opus-5-5-latest", "gpt-6.2-sol"]) {
      assert.throws(
        () =>
          resolveClaudeInvocationModel({
            selection: { backend: "claude", model, reasoningEffort: "high" },
            catalog: claudeCatalog(),
          }),
        /not in the accepted model allowlist/,
      );
    }
    const noMax = { ...claudeCatalog(), effortLevels: ["low", "medium", "high"] };
    assert.throws(
      () =>
        resolveClaudeInvocationModel({
          selection: { backend: "claude", model: "claude-opus-5-5", reasoningEffort: "max" },
          catalog: noMax,
        }),
      /does not document --effort max/,
    );
  });

  it("fails closed when the CLI lacks a required flag", () => {
    const helpWithoutRestricted = CLAUDE_HELP_SAMPLE.replace(/--restricted.*\n/, "");
    assert.throws(
      () =>
        resolveClaudeInvocationModel({
          selection: { backend: "claude", model: "claude-opus-5-5", reasoningEffort: "high" },
          catalog: parseClaudeHelp(helpWithoutRestricted, CLAUDE_VERSION_SAMPLE),
        }),
      /does not document required flags: --restricted/,
    );
  });

  it("probes only the claude and codex CLIs the profile selects", () => {
    let claude = 0;
    let codex = 0;
    let cursor = 0;
    const pins = proveModelRuntimeProfilePins(decodeModelRuntimeProfile(profile()), {}, {
      discoverClaude: () => {
        claude += 1;
        return claudeCatalog();
      },
      discoverCodex: () => {
        codex += 1;
        return ta029CodexCatalog();
      },
      discoverCursor: () => {
        cursor += 1;
        throw new Error("cursor must not be probed");
      },
    });
    assert.deepEqual([claude, codex, cursor], [1, 1, 0]);
    assert.equal(pins.executorInvocationModel, "claude-opus-5-5");
    assert.equal(pins.reviewerInvocationModel, "gpt-6.2-sol");
    assert.throws(
      () =>
        proveModelRuntimeProfilePins(
          decodeModelRuntimeProfile(profile("claude-opus-9-9")),
          {},
          { discoverClaude: claudeCatalog, discoverCodex: ta029CodexCatalog },
        ),
      isBoundary,
    );
  });

  it("injects the claude model env keys and clears peers", () => {
    const root = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-claude-"));
    try {
      persistModelRuntimeProfile({ storageRoot: root, profile: profile() });
      const env: NodeJS.ProcessEnv = applyDevelopmentLocalDefaults({
        LEWO_STORAGE_ROOT: root,
        LEWO_RUNTIME_MODE: "development",
        LEWO_EXECUTOR_CODEX_MODEL: "stale",
        LEWO_EXECUTOR_CURSOR_MODEL: "stale",
      });
      resolveModelRuntimeAuthority(env, {
        discoverClaude: claudeCatalog,
        discoverCodex: ta029CodexCatalog,
      });
      assert.equal(env.LEWO_EXECUTOR_BACKEND, "claude");
      assert.equal(env.LEWO_EXECUTOR_CLAUDE_MODEL, "claude-opus-5-5");
      assert.equal(env.LEWO_EXECUTOR_INVOCATION_MODEL, "claude-opus-5-5");
      assert.equal(env.LEWO_EXECUTOR_REASONING_EFFORT, "high");
      assert.equal(env.LEWO_EXECUTOR_CODEX_MODEL, undefined);
      assert.equal(env.LEWO_EXECUTOR_CURSOR_MODEL, undefined);
      assert.equal(env.LEWO_REVIEWER_CODEX_MODEL, "gpt-6.2-sol");
      assert.equal(env.LEWO_REVIEWER_CLAUDE_MODEL, undefined);
      // Switching back to codex removes the claude key again.
      applyModelRuntimeProfileToEnv(env, decodeModelRuntimeProfile({
        ...profile(),
        roles: { ...profile().roles, executor: { backend: "codex", model: "gpt-6.2-sol", reasoningEffort: "high" } },
      }), { executorInvocationModel: "gpt-6.2-sol", reviewerInvocationModel: "gpt-6.2-sol" });
      assert.equal(env.LEWO_EXECUTOR_CLAUDE_MODEL, undefined);
    } finally {
      fs.rmSync(root, { recursive: true, force: true });
    }
  });
});

describe("claude backend: executor adapter", () => {
  const workspace = "/tmp/lewo-worktree";

  it("builds non-interactive argv with the prompt as the last element after --", () => {
    const invocation = createAgentExecutor("claude").buildInvocation({
      workspaceAbsPath: workspace,
      instruction: "--model evil; rm -rf /",
      config: executorConfig(),
      parentEnv: { PATH: "/usr/bin", HOME: "/home/x" },
    });
    assert.equal(invocation.backend, "claude");
    assert.equal(invocation.executable, "claude");
    assert.equal(invocation.cwd, workspace);
    assert.deepEqual(invocation.args, [
      "-p", "--output-format", "json",
      "--model", "claude-opus-5-5", "--effort", "high",
      "--permission-mode", "acceptEdits", "--permission-prompts", "none",
      "--setting-sources", "project", "--strict-mcp-config", "--no-session-persistence",
      "--disallowedTools", "WebFetch,WebSearch",
      "--settings", JSON.stringify(CLAUDE_EXECUTOR_SANDBOX_SETTINGS),
      "--", "--model evil; rm -rf /",
    ]);
    assert.equal(invocation.args.indexOf("--"), invocation.args.length - 2);
    for (const forbidden of ["bypassPermissions", "--dangerously-skip-permissions", "--add-dir"]) {
      assert.equal(invocation.args.includes(forbidden), false);
    }
  });

  it("runs Cargo offline because the sandbox blocks the network", () => {
    const invocation = createAgentExecutor("claude").buildInvocation({
      workspaceAbsPath: workspace,
      instruction: "do it",
      config: executorConfig(),
      parentEnv: { PATH: "/usr/bin", HOME: "/home/x", CARGO_NET_OFFLINE: "false" },
    });
    assert.equal(invocation.env.CARGO_NET_OFFLINE, "true");
    assert.equal(invocation.env.PATH, "/usr/bin");
  });

  it("runs Bash only inside a mandatory Claude sandbox", () => {
    assert.deepEqual(CLAUDE_EXECUTOR_SANDBOX_SETTINGS.sandbox, {
      enabled: true,
      failIfUnavailable: true,
      autoAllowBashIfSandboxed: true,
      allowUnsandboxedCommands: false,
    });
  });

  it("fails closed without a pin, effort or with a substituted pin", () => {
    const build = (config: ExecutorRuntimeConfig, instruction = "do it") =>
      createAgentExecutor("claude").buildInvocation({
        workspaceAbsPath: workspace,
        instruction,
        config,
        parentEnv: {},
      });
    assert.throws(() => build(executorConfig({ claudeInvocationModel: undefined })), isBoundary);
    assert.throws(() => build(executorConfig({ reasoningEffort: undefined })), isBoundary);
    assert.throws(
      () => build(executorConfig({ claudeInvocationModel: "claude-haiku-5-5" })),
      /differs from the profile model/,
    );
    assert.throws(() => build(executorConfig(), ""), isBoundary);
  });

  it("refuses to start without the Claude sandbox programs", () => {
    assertClaudeExecutorSandboxDependencies(() => true);
    assert.throws(
      () => assertClaudeExecutorSandboxDependencies((exe) => exe !== "socat"),
      /requires socat on PATH/,
    );
  });
});

describe("claude backend: child environment", () => {
  it("passes Claude auth keys only when set and treats them as secrets", () => {
    for (const key of ["ANTHROPIC_API_KEY", "CLAUDE_CODE_OAUTH_TOKEN", "CLAUDE_CONFIG_DIR"]) {
      assert.ok((CHILD_ENV_ALLOWLIST as readonly string[]).includes(key), key);
    }
    for (const key of ["ANTHROPIC_API_KEY", "CLAUDE_CODE_OAUTH_TOKEN"]) {
      assert.ok((CREDENTIAL_ENV_KEYS as readonly string[]).includes(key), key);
    }
    const withKey = buildChildEnvironment({
      HOME: "/home/x",
      ANTHROPIC_API_KEY: "sk-test",
      LEWO_STORAGE_ROOT: "/secret/root",
      TEMPORAL_ADDRESS: "localhost:7233",
    });
    assert.equal(withKey.ANTHROPIC_API_KEY, "sk-test");
    assert.equal(withKey.HOME, "/home/x");
    assert.equal(withKey.LEWO_STORAGE_ROOT, undefined);
    assert.equal(withKey.TEMPORAL_ADDRESS, undefined);
    const without = buildChildEnvironment({ HOME: "/home/x", ANTHROPIC_API_KEY: "" });
    assert.equal("ANTHROPIC_API_KEY" in without, false);
  });
});

describe("claude backend: reviewer adapter", () => {
  const view = "/tmp/lewo-reviewer-view";

  it("builds read-only argv with the prompt after --", () => {
    const invocation = createReviewerProvider("claude").buildInvocation({
      snapshotAbsPath: view,
      instruction: "review this",
      config: reviewerConfig(),
      parentEnv: { HOME: "/home/x" },
      outputLastMessagePath: "/tmp/out.txt",
    });
    assert.equal(invocation.backend, "claude");
    assert.equal(invocation.cwd, view);
    assert.deepEqual(invocation.args, [
      "-p", "--output-format", "json",
      "--model", "claude-opus-5-5", "--effort", "high",
      "--restricted", "--tools", "Read,Glob,Grep",
      "--disallowedTools", "Bash,Edit,Write,NotebookEdit,WebFetch,WebSearch,Agent",
      "--permission-mode", "dontAsk", "--permission-prompts", "none",
      "--strict-mcp-config", "--no-session-persistence", "--disable-slash-commands",
      "--", "review this",
    ]);
    assert.equal(CLAUDE_REVIEWER_TOOLS.includes("Write"), false);
  });

  it("rejects any argv that could write, run commands or widen access", () => {
    const good = createReviewerProvider("claude").buildInvocation({
      snapshotAbsPath: view,
      instruction: "review",
      config: reviewerConfig(),
      parentEnv: {},
      outputLastMessagePath: "/tmp/out.txt",
    }).args;
    const end = good.indexOf("--");
    const withFlags = (...extra: string[]) => [...good.slice(0, end), ...extra, ...good.slice(end)];
    const replace = (from: string, to: string) => good.map((arg) => (arg === from ? to : arg));
    const variants: Array<[string, readonly string[]]> = [
      ["skip permissions", withFlags("--dangerously-skip-permissions")],
      ["allowed tools", withFlags("--allowedTools", "Bash")],
      ["extra dir", withFlags("--add-dir", "/home")],
      ["settings", withFlags("--settings", "{}")],
      ["mcp", withFlags("--mcp-config", "x.json")],
      ["write tools", replace("Read,Glob,Grep", "Read,Glob,Grep,Write")],
      ["accept edits", replace("dontAsk", "acceptEdits")],
      ["bypass", replace("dontAsk", "bypassPermissions")],
      ["no restricted", good.filter((arg) => arg !== "--restricted")],
      ["no strict mcp", good.filter((arg) => arg !== "--strict-mcp-config")],
    ];
    for (const [label, args] of variants) {
      assert.throws(() => assertClaudeReviewerArgsReadOnly(args), isBoundary, label);
    }
    // Prompt text after `--` is not inspected as flags.
    assertClaudeReviewerArgsReadOnly([...good.slice(0, end), "--", "--dangerously-skip-permissions"]);
  });

  it("fails closed without a pin or with a substituted pin", () => {
    const build = (config: ReviewerRuntimeConfig) =>
      createReviewerProvider("claude").buildInvocation({
        snapshotAbsPath: view,
        instruction: "review",
        config,
        parentEnv: {},
        outputLastMessagePath: "/tmp/out.txt",
      });
    assert.throws(() => build(reviewerConfig({ claudeInvocationModel: undefined })), isBoundary);
    assert.throws(() => build(reviewerConfig({ claudeInvocationModel: "claude-sonnet-5-5" })), isBoundary);
  });

  it("proves reviewer capability from the CLI contract without inference", () => {
    assertClaudeReviewerCapabilities(reviewerConfig(), claudeCatalog());
    assert.throws(
      () => assertClaudeReviewerCapabilities(reviewerConfig({ claudeInvocationModel: "claude-haiku-5-5" }), claudeCatalog()),
      /does not match the proven pin/,
    );
    assert.throws(
      () => assertClaudeReviewerCapabilities(reviewerConfig({ claudeModel: "claude-x" }), claudeCatalog()),
      /allowlist/,
    );
  });

  it("takes the review from the JSON result only", () => {
    const capture = (value: Uint8Array, truncated = false) => ({
      bytes: value,
      truncated,
      capturedByteLength: value.byteLength,
      observedByteLength: value.byteLength,
    });
    const review = { ...CLAUDE_RESULT_SAMPLE, result: "{\"verdict\":\"accept\"}" };
    assert.equal(
      new TextDecoder().decode(extractClaudeReviewResultBytes(capture(bytes(review)))),
      "{\"verdict\":\"accept\"}",
    );
    for (const bad of [
      capture(bytes(review), true),
      capture(bytes({ ...review, is_error: true })),
      capture(bytes({ ...review, subtype: "error_max_turns" })),
      capture(new TextEncoder().encode("not json")),
    ]) {
      assert.equal(
        new TextDecoder().decode(extractClaudeReviewResultBytes(bad)),
        "Claude result has no final assistant message",
      );
    }
  });
});

describe("claude backend: usage and provenance", () => {
  it("parses tokens, cost, duration, model and session id", () => {
    const summary = summarizeClaudePrintResult(bytes(CLAUDE_RESULT_SAMPLE));
    assert.ok(summary);
    assert.equal(summary.finalMessage, "ok");
    assert.equal(summary.observedModel, "claude-haiku-5-5");
    assert.equal(summary.sessionId, "3643eeb7-0cf9-4969-856d-c7ef97fd933b");
    assert.equal(summary.totalCostUsd, 0.00067569);
    assert.equal(summary.durationMs, 645);
    assert.equal(summary.durationApiMs, 585);
    assert.equal(summary.numTurns, 1);
    const usage = extractTrustedTokenUsageFromStructuredMetadata({
      backend: "claude",
      structuredMetadata: readClaudeTokenUsage(bytes(CLAUDE_RESULT_SAMPLE)),
    });
    assert.deepEqual(usage, {
      status: "trusted",
      totalTokens: 2 + 3335 + 649 + 4,
      inputTokens: 2 + 3335 + 649,
      outputTokens: 4,
      cachedInputTokens: 649,
      reasoningTokens: 0,
    });
    // Symbol-keyed provenance helpers never leak into the usage record.
    assert.deepEqual(Object.getOwnPropertySymbols(usage), []);
  });

  it("records missing fields as unavailable, never as zero", () => {
    const {
      total_cost_usd: _cost,
      duration_ms: _duration,
      duration_api_ms: _api,
      modelUsage: _models,
      session_id: _session,
      ...bare
    } = CLAUDE_RESULT_SAMPLE;
    const summary = summarizeClaudePrintResult(bytes(bare));
    assert.ok(summary);
    assert.equal(summary.totalCostUsd, null);
    assert.equal(summary.durationMs, null);
    assert.equal(summary.durationApiMs, null);
    assert.equal(summary.observedModel, null);
    assert.equal(summary.sessionId, null);
    assert.ok(summary.usage);

    const noCache = { ...CLAUDE_RESULT_SAMPLE, usage: { input_tokens: 2, output_tokens: 4 } };
    assert.equal(readClaudeTokenUsage(bytes(noCache)), undefined);
    assert.deepEqual(
      extractTrustedTokenUsageFromStructuredMetadata({
        backend: "claude",
        structuredMetadata: readClaudeTokenUsage(bytes(noCache)),
      }),
      { status: "unavailable" },
    );
    assert.equal(readClaudeTokenUsage(bytes({ ...CLAUDE_RESULT_SAMPLE, is_error: true })), undefined);
    assert.equal(readClaudeTokenUsage(new TextEncoder().encode("{")), undefined);
    // Usage tagged for claude is not accepted as another backend's usage.
    assert.deepEqual(
      extractTrustedTokenUsageFromStructuredMetadata({
        backend: "cursor",
        structuredMetadata: readClaudeTokenUsage(bytes(CLAUDE_RESULT_SAMPLE)),
      }),
      { status: "unavailable" },
    );
  });

  it("proves the observed model from CLI-written modelUsage only", () => {
    const multi = {
      ...CLAUDE_RESULT_SAMPLE,
      result: "using claude-fable-5-2",
      modelUsage: {
        "claude-haiku-5-5": { outputTokens: 12 },
        "claude-opus-5-5": { outputTokens: 900 },
        "bad model id": { outputTokens: 10_000 },
      },
    };
    const observed = observeBackendModelEvidence({
      backend: "claude",
      stdoutText: JSON.stringify(multi),
      stderrText: "",
      structuredMetadata: readClaudeTokenUsage(bytes(multi)),
    });
    assert.equal(observed.observedModel, "claude-opus-5-5");
    assert.equal(observed.observedModelStatus, "proven");
    assert.equal(observed.observedReasoningEffortStatus, "unproven");
    assert.equal(observed.backendInvocationId, CLAUDE_RESULT_SAMPLE.session_id);

    const unproven = observeBackendModelEvidence({
      backend: "claude",
      stdoutText: JSON.stringify(multi),
      stderrText: "",
    });
    assert.equal(unproven.observedModel, null);
    assert.equal(unproven.observedModelStatus, "unproven");
  });

  it("declares claude resource accounting like the other headless CLIs", () => {
    const capability = resourceAccountingCapabilityForBackend("claude");
    assert.equal(capability.backend, "claude");
    assert.equal(capability.providerInvocationAccounting, "trusted");
  });
});
