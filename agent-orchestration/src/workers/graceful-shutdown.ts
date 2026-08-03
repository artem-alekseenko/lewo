import type { Worker } from "@temporalio/worker";

/**
 * Wire SIGINT/SIGTERM to Worker.shutdown() for graceful drain.
 */
export function installWorkerSignalShutdown(worker: Worker): void {
  let shuttingDown = false;
  const shutdown = (signal: string) => {
    if (shuttingDown) {
      return;
    }
    shuttingDown = true;
    // Avoid logging secrets or raw workflow payloads.
    console.error(`received ${signal}; shutting down worker`);
    worker.shutdown();
  };

  process.on("SIGINT", () => shutdown("SIGINT"));
  process.on("SIGTERM", () => shutdown("SIGTERM"));
}
