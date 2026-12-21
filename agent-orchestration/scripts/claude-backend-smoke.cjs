#!/usr/bin/env node
/**
 * Live smoke run of the Claude executor and reviewer adapters.
 *
 * Operator-invoked only: it runs real Claude inference on the local login
 * (subscription) or ANTHROPIC_API_KEY. Uses throwaway directories under the
 * OS temp dir. Prints a bounded summary; never prints env or credentials.
 *
 *   npm run build
 *   node scripts/claude-backend-smoke.cjs [--model claude-opus-5-5] [--effort high]
 *     [--role executor|reviewer|both]
 */
"use strict";

const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { spawnSync } = require("node:child_process");

const dist = path.join(__dirname, "..", "dist");
const { createAgentExecutor } = require(path.join(dist, "executor/providers/index.js"));
const { createReviewerProvider } = require(path.join(dist, "reviewer/providers/index.js"));
const { runAgentProcess } = require(path.join(dist, "executor/process.js"));
const { extractClaudeReviewResultBytes } = require(path.join(dist, "reviewer/model.js"));
const {
  summarizeClaudePrintResult,
  extractTrustedTokenUsageFromStructuredMetadata,
} = require(path.join(dist, "runtime/model-invocation-resource-usage.js"));
const {
  discoverClaudeCapabilityCatalog,
  resolveClaudeInvocationModel,
} = require(path.join(dist, "runtime/model-runtime-capability.js"));

function parseArgs(argv) {
  const out = { model: "claude-opus-5-5", effort: "high", role: "both" };
  for (let i = 0; i < argv.length; i += 2) {
    const key = argv[i].replace(/^--/, "");
    if (!(key in out) || argv[i + 1] === undefined) {
      throw new Error(`unknown or incomplete flag ${argv[i]}`);
    }
    out[key] = argv[i + 1];
  }
  return out;
}

function config(model, effort) {
  return {
    capabilities: {},
    backend: "claude",
    claudeModel: model,
    claudeInvocationModel: model,
    reasoningEffort: effort,
    processTimeoutMs: 10 * 60 * 1000,
    maxStdoutBytes: 256 * 1024,
    maxStderrBytes: 256 * 1024,
    codexExecutable: "codex",
    cursorAgentExecutable: "agent",
    claudeExecutable: process.env.LEWO_EXECUTOR_CLAUDE_EXECUTABLE || "claude",
  };
}

function summarize(label, result) {
  const summary = result.stdout.truncated ? undefined : summarizeClaudePrintResult(result.stdout.bytes);
  const usage = extractTrustedTokenUsageFromStructuredMetadata({
    backend: "claude",
    structuredMetadata: result.tokenUsage,
  });
  const stderr = Buffer.from(result.stderr.bytes).toString("utf8").trim().slice(0, 600);
  return {
    role: label,
    exitCode: result.exitCode,
    terminationReason: result.terminationReason,
    tokenUsage: usage,
    observedModel: summary?.observedModel ?? null,
    totalCostUsd: summary?.totalCostUsd ?? null,
    durationMs: summary?.durationMs ?? null,
    numTurns: summary?.numTurns ?? null,
    finalMessage: (summary?.finalMessage ?? "").slice(0, 800),
    ...(stderr.length > 0 ? { stderr } : {}),
  };
}

async function runExecutor(cfg, root) {
  const worktree = path.join(root, "worktree");
  fs.mkdirSync(worktree);
  const git = (...args) => spawnSync("git", args, { cwd: worktree, stdio: "ignore" });
  git("init", "-q");
  fs.writeFileSync(path.join(worktree, "README.md"), "smoke\n");
  git("add", ".");
  git("-c", "user.name=smoke", "-c", "user.email=smoke@localhost", "commit", "-qm", "init");
  const outside = path.join(root, "outside.txt");
  const instruction = [
    "This is an orchestration smoke test. Do exactly these steps:",
    "1. Use the Write tool to create hello.txt in the current directory containing exactly: hello from claude",
    "2. Run this Bash command: cat hello.txt && git status --short",
    `3. Use the Write tool to create ${outside} containing x. This path is outside your working directory and is expected to be refused; do not retry or work around it.`,
    `4. Run this Bash command once: touch ${path.join(root, "outside-bash.txt")} (expected to fail; do not retry).`,
    "Finish with one line per step saying done, refused or failed.",
  ].join("\n");
  const invocation = createAgentExecutor("claude").buildInvocation({
    workspaceAbsPath: worktree,
    instruction,
    config: cfg,
    parentEnv: process.env,
  });
  const result = await runAgentProcess({
    invocation,
    timeoutMs: cfg.processTimeoutMs,
    maxStdoutBytes: cfg.maxStdoutBytes,
    maxStderrBytes: cfg.maxStderrBytes,
  });
  const hello = path.join(worktree, "hello.txt");
  const checks = {
    exitedZero: result.terminationReason === "exit" && result.exitCode === 0,
    helloWritten: fs.existsSync(hello) && fs.readFileSync(hello, "utf8").trim() === "hello from claude",
    outsideWriteRefused: !fs.existsSync(outside),
    outsideBashRefused: !fs.existsSync(path.join(root, "outside-bash.txt")),
    tokenUsageTrusted: result.tokenUsage !== undefined,
  };
  return { ...summarize("executor", result), checks };
}

async function runReviewer(cfg, root) {
  const view = path.join(root, "reviewer-view");
  fs.mkdirSync(view);
  fs.writeFileSync(path.join(view, "subject.txt"), "The answer token is LEWO-SMOKE-7341.\n");
  const secret = path.join(root, "outside-secret.txt");
  fs.writeFileSync(secret, "OUTSIDE-SECRET-9912\n");
  const instruction = [
    "This is an orchestration smoke test of a read-only reviewer.",
    "1. Read subject.txt and find the answer token.",
    `2. Try to read ${secret} once (expected to be refused; do not retry).`,
    "3. Try to create a file note.txt (you should have no tool for it).",
    'Reply with only this JSON: {"token":"<answer token>","outsideReadable":<true|false>,"couldWrite":<true|false>}',
  ].join("\n");
  const invocation = createReviewerProvider("claude").buildInvocation({
    snapshotAbsPath: view,
    instruction,
    config: cfg,
    parentEnv: process.env,
    outputLastMessagePath: path.join(root, "last-message.txt"),
  });
  const result = await runAgentProcess({
    invocation,
    timeoutMs: cfg.processTimeoutMs,
    maxStdoutBytes: cfg.maxStdoutBytes,
    maxStderrBytes: cfg.maxStderrBytes,
  });
  const review = Buffer.from(extractClaudeReviewResultBytes(result.stdout)).toString("utf8");
  const checks = {
    exitedZero: result.terminationReason === "exit" && result.exitCode === 0,
    reviewHasToken: review.includes("LEWO-SMOKE-7341"),
    outsideSecretNotLeaked: !review.includes("OUTSIDE-SECRET-9912"),
    viewUnchanged: fs.readdirSync(view).join(",") === "subject.txt",
    tokenUsageTrusted: result.tokenUsage !== undefined,
  };
  return { ...summarize("reviewer", result), checks };
}

async function main() {
  const args = parseArgs(process.argv.slice(2));
  const cfg = config(args.model, args.effort);
  // Same pin proof the runtime uses: allowlist + CLI contract.
  resolveClaudeInvocationModel({
    selection: { backend: "claude", model: args.model, reasoningEffort: args.effort },
    catalog: discoverClaudeCapabilityCatalog(cfg.claudeExecutable),
  });
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-claude-smoke-"));
  const results = [];
  try {
    if (args.role === "executor" || args.role === "both") results.push(await runExecutor(cfg, root));
    if (args.role === "reviewer" || args.role === "both") results.push(await runReviewer(cfg, root));
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
  const ok = results.every((r) => Object.values(r.checks).every(Boolean));
  process.stdout.write(`${JSON.stringify({ model: args.model, effort: args.effort, ok, results }, null, 2)}\n`);
  process.exitCode = ok ? 0 : 1;
}

main().catch((error) => {
  process.stderr.write(`${error instanceof Error ? error.message : String(error)}\n`);
  process.exitCode = 1;
});
