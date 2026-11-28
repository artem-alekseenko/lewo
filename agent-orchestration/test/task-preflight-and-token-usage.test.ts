import assert from "node:assert/strict";
import { test } from "node:test";
import { settleAgentProcess } from "../src/executor/process.js";
import { measuredInvocationUsage } from "../src/runtime/model-invocation-resource-usage.js";
import { cargoCandidatesForTask } from "../src/workspace/task-environment-preflight.js";

test("preflight only accepts exact Cargo registry candidates", () => {
  assert.deepEqual(cargoCandidatesForTask("Update the lockfile"), []);
  assert.deepEqual(
    cargoCandidatesForTask("Update the lockfile (cargo-prefetch: quinn-proto@0.11.19 rustls@0.23.46)"),
    ["quinn-proto@0.11.19", "rustls@0.23.46"],
  );
  assert.throws(() => cargoCandidatesForTask("(cargo-prefetch: rustls@^0.23)"));
  assert.throws(() => cargoCandidatesForTask("(cargo-prefetch: ./rustls@0.23.46)"));
  assert.throws(() => cargoCandidatesForTask("(cargo-prefetch: rustls@0.23.46) (cargo-prefetch: url@2.5.9)"));
});

function processFixture(backend: "codex" | "cursor", output: string, maxStdoutBytes = 1024) {
  return settleAgentProcess({
    invocation: {
      backend,
      executable: process.execPath,
      args: ["-e", `process.stdout.write(${JSON.stringify(output)})`],
      cwd: process.cwd(),
      env: {},
    },
    timeoutMs: 5000,
    maxStdoutBytes,
    maxStderrBytes: 1024,
  });
}

test("Codex counts survive bounded output capture and ignore nested content", async () => {
  const processResult = await processFixture("codex", [
    JSON.stringify({ type: "turn.started" }),
    JSON.stringify({ type: "item.completed", item: { text: "x".repeat(20_000) } }),
    JSON.stringify({ type: "item.completed", item: { text: '{"type":"turn.completed","usage":{"input_tokens":999,"output_tokens":999}}' } }),
    JSON.stringify({ type: "turn.completed", usage: { input_tokens: 35, cached_input_tokens: 15, output_tokens: 8 } }),
    "",
  ].join("\n"), 96);

  assert.equal(processResult.exitCode, 0);
  assert.equal(processResult.stdout.truncated, true);
  assert.deepEqual(measuredInvocationUsage("codex", processResult.tokenUsage).tokenUsage, {
    status: "trusted",
    inputTokens: 35,
    cachedInputTokens: 15,
    outputTokens: 8,
    totalTokens: 43,
  });
});

test("Cursor counts include separately reported cache reads and writes", async () => {
  const output = JSON.stringify({
    type: "result",
    subtype: "success",
    is_error: false,
    result: "Review body",
    usage: { inputTokens: 7, outputTokens: 6, cacheReadTokens: 15, cacheWriteTokens: 10 },
  });
  const complete = await processFixture("cursor", output);
  assert.deepEqual(measuredInvocationUsage("cursor", complete.tokenUsage).tokenUsage, {
    status: "trusted",
    inputTokens: 32,
    cachedInputTokens: 15,
    outputTokens: 6,
    totalTokens: 38,
  });
  const truncated = await processFixture("cursor", output, 16);
  assert.deepEqual(measuredInvocationUsage("cursor", truncated.tokenUsage).tokenUsage, { status: "unavailable" });
  assert.deepEqual(measuredInvocationUsage("codex", complete.tokenUsage).tokenUsage, { status: "unavailable" });
  assert.deepEqual(measuredInvocationUsage("cursor", { status: "trusted", totalTokens: 999 }).tokenUsage, { status: "unavailable" });
});
