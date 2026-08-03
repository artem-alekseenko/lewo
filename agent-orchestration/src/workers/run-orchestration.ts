import path from "node:path";
import { NativeConnection, Worker } from "@temporalio/worker";
import { loadTemporalRuntimeConfig } from "../runtime/config.js";
import { TASK_QUEUES } from "../runtime/task-queues.js";
import { installWorkerSignalShutdown } from "./graceful-shutdown.js";

/**
 * Workflow-only orchestration Worker.
 * No Activities are registered on agent-orchestration.
 */
async function main(): Promise<void> {
  const config = loadTemporalRuntimeConfig();
  const connection = await NativeConnection.connect({
    address: config.address,
  });

  const workflowsPath = path.join(__dirname, "../workflows/index.js");

  const worker = await Worker.create({
    connection,
    namespace: config.namespace,
    taskQueue: TASK_QUEUES.orchestration,
    workflowsPath,
    // Explicitly no activities — Workflow-only trust boundary.
  });

  installWorkerSignalShutdown(worker);

  console.error(
    `orchestration worker listening namespace=${config.namespace} address=${config.address} taskQueue=${TASK_QUEUES.orchestration}`,
  );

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
