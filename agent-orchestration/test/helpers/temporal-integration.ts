import { TestWorkflowEnvironment } from "@temporalio/testing";
import { Worker } from "@temporalio/worker";
import {
  assertOrchestrationWorkerIsWorkflowOnly,
  buildOrchestrationWorkerOptions,
} from "../../src/workers/orchestration-worker-options.js";
import { orchestrationWorkflowsPath } from "./package-paths.js";

export const TEST_NAMESPACE = "lewo-agent-dev";

export async function createOrchestrationTestEnv(): Promise<TestWorkflowEnvironment> {
  return TestWorkflowEnvironment.createLocal({
    server: { namespace: TEST_NAMESPACE },
  });
}

export async function createOrchestrationTestWorker(
  env: TestWorkflowEnvironment,
): Promise<Worker> {
  const options = buildOrchestrationWorkerOptions({
    connection: env.nativeConnection,
    namespace: env.namespace ?? TEST_NAMESPACE,
    workflowsPath: orchestrationWorkflowsPath(),
  });
  assertOrchestrationWorkerIsWorkflowOnly(options);
  return Worker.create(options);
}
