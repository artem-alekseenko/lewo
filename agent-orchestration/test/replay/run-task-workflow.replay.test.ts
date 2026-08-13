import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { describe, it } from "node:test";
import { Worker } from "@temporalio/worker";
import {
  assertEventHistorySafe,
  extractWorkflowExecutionStartedInput,
  extractWorkflowIdFromHistory,
} from "../../src/replay/event-history-safety.js";
import {
  orchestrationWorkflowsPath,
  replayFixturesDir,
} from "../helpers/package-paths.js";
import {
  assertRequiredReplayFixturesPresent,
  listCommittedReplayHistoryFilenames,
  REQUIRED_TA005_REPLAY_FIXTURES,
  resolveReplayFixturePath,
} from "../helpers/replay-fixtures.js";
import { TEST_NAMESPACE } from "../helpers/temporal-integration.js";

const EXPECTED_AGENT_POLICY_VERSION = "1.0.0";
const EXPECTED_ORCHESTRATION_POLICY_VERSION = "1.0.0";

describe("RunTaskWorkflow replay gate (FR-ORCH-036)", () => {
  it("discovers every committed *.history.json and fails on nondeterminism", async () => {
    const dir = replayFixturesDir();
    const discovered = listCommittedReplayHistoryFilenames(dir);
    assertRequiredReplayFixturesPresent(discovered);

    for (const filename of discovered) {
      const fullPath = resolveReplayFixturePath(filename, dir);
      const raw = fs.readFileSync(fullPath, "utf8");
      assertEventHistorySafe(raw, filename);

      const history = JSON.parse(raw) as unknown;
      const workflowId = extractWorkflowIdFromHistory(history);

      // Fixtures are recorded against the integration TestWorkflowEnvironment
      // namespace. Offline replay must use the same namespace so Workflow code
      // that derives ExecutionScopeKey via workflowInfo().namespace matches
      // child results (TA016/TA017 DevelopmentRun identity checks).
      // ReplayWorkerOptions typings Omit `namespace` (defaults to "default"),
      // but compileWorkerOptions still forwards it at runtime.
      const replayOptions = {
        workflowsPath: orchestrationWorkflowsPath(),
      };
      Object.assign(replayOptions, { namespace: TEST_NAMESPACE });
      await Worker.runReplayHistory(replayOptions, history, workflowId);
    }
  });

  it("decodes TA005 cancellation fixture inputs and asserts policy versions", () => {
    for (const filename of REQUIRED_TA005_REPLAY_FIXTURES) {
      const raw = fs.readFileSync(resolveReplayFixturePath(filename), "utf8");
      const history = JSON.parse(raw) as unknown;
      const input = extractWorkflowExecutionStartedInput(history);
      assert.ok(
        input !== null && typeof input === "object",
        `${filename}: started input must be an object`,
      );
      const record = input as Record<string, unknown>;
      assert.equal(
        record.policyVersion,
        EXPECTED_AGENT_POLICY_VERSION,
        `${filename}: AgentPolicyVersion / policyVersion`,
      );
      assert.equal(
        record.orchestrationPolicyVersion,
        EXPECTED_ORCHESTRATION_POLICY_VERSION,
        `${filename}: OrchestrationPolicyVersion`,
      );
    }
  });

  it("does not regenerate golden histories during the normal test run", () => {
    // Structural guard: this suite only reads fixtures; generation lives in
    // scripts/generate-replay-fixtures.cjs and requires an explicit npm script.
    const generator = path.join(
      path.resolve(replayFixturesDir(), "..", "..", ".."),
      "scripts",
      "generate-replay-fixtures.cjs",
    );
    assert.ok(
      fs.existsSync(generator),
      `expected explicit generate-replay-fixtures.cjs tooling at ${generator}`,
    );
    assert.equal(process.env.LEWO_REGENERATE_REPLAY_FIXTURES, undefined);
  });
});
