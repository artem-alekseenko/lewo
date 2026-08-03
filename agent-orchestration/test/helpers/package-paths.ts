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

export function replayFixturesDir(): string {
  return path.join(agentOrchestrationRoot(), "test", "fixtures", "replay");
}
