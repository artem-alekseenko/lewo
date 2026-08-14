import path from "node:path";

/** Package root (`agent-orchestration/`) regardless of compiled test output layout. */
export function agentOrchestrationRoot(): string {
  // dist-test/test/** → ../../../ ; also works when cwd is the package root.
  return path.resolve(__dirname, "../../..");
}

/** Bundled Workflow entry used by Workers and replay. */
export function orchestrationWorkflowsPath(): string {
  return path.join(
    agentOrchestrationRoot(),
    "dist",
    "workflows",
    "index.js",
  );
}

/**
 * Test-only Workflow bundle: production DevelopmentRunWorkflow + stub
 * RunTaskWorkflow for terminal mapping / identity probes (TA016).
 */
export function ta016HarnessWorkflowsPath(): string {
  return path.join(
    agentOrchestrationRoot(),
    "dist-test",
    "test",
    "helpers",
    "ta016-harness-workflows.js",
  );
}

/**
 * Test-only Workflow bundle for TA018 Client source-gate seeding.
 * Includes a provenance stub registered as `DevelopmentRunWorkflow` plus
 * deliberately wrong-type fixtures (`Ta018SeedDevelopmentRunResultWorkflow`).
 */
export function ta018HarnessWorkflowsPath(): string {
  return path.join(
    agentOrchestrationRoot(),
    "dist-test",
    "test",
    "helpers",
    "ta018-harness-workflows.js",
  );
}

export function replayFixturesDir(): string {
  // Production replay gate sets LEWO_REPLAY_CORPUS_DIR to the exact combined
  // golden+live corpus that must be replayed and attested.
  const override = process.env.LEWO_REPLAY_CORPUS_DIR;
  if (override && override.length > 0) {
    return path.resolve(override);
  }
  return path.join(agentOrchestrationRoot(), "test", "fixtures", "replay");
}
