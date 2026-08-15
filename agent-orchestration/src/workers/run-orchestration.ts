import path from "node:path";
import { NativeConnection, Worker } from "@temporalio/worker";
import {
  buildNativeConnectionConnectOptions,
  loadTemporalConnectionConfig,
} from "../runtime/temporal-connection.js";
import { TASK_QUEUES } from "../runtime/task-queues.js";
import { installWorkerSignalShutdown } from "./graceful-shutdown.js";
import {
  assertOrchestrationWorkerIsWorkflowOnly,
  buildOrchestrationWorkerOptions,
} from "./orchestration-worker-options.js";
import { emitWorkerReady } from "./emit-worker-ready.js";

/**
 * Workflow-only orchestration Worker.
 * No Activities are registered on agent-orchestration.
 * No ArtifactStore / workspace / snapshot / repository filesystem capability.
 */
async function main(): Promise<void> {
  const config = loadTemporalConnectionConfig();
  const connection = await NativeConnection.connect(
    buildNativeConnectionConnectOptions(config),
  );

  const workflowsPath = path.join(__dirname, "../workflows/index.js");
  const workerOptions = buildOrchestrationWorkerOptions({
    connection,
    namespace: config.namespace,
    workflowsPath,
  });
  assertOrchestrationWorkerIsWorkflowOnly(workerOptions);

  const worker = await Worker.create(workerOptions);

  installWorkerSignalShutdown(worker);

  console.error(
    `orchestration worker listening namespace=${config.namespace} address=${config.address} taskQueue=${TASK_QUEUES.orchestration} mode=${config.mode}`,
  );
  emitWorkerReady({
    role: "orchestration",
    taskQueue: TASK_QUEUES.orchestration,
  });

  try {
    await worker.run();
  } finally {
    await connection.close();
  }
}

main().catch((error: unknown) => {
  console.error(
    error instanceof Error ? error.message : "orchestration worker failed",
  );
  process.exitCode = 1;
});
