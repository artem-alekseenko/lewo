/**
 * Public export surface for @lewo/agent-orchestration (TA004–TA006).
 *
 * Workflow entrypoints are consumed via the Worker workflowsPath bundle.
 * This module exports contracts, pure helpers, decoders, and TA006 validation
 * core for library use. The report:validate CLI is a thin adapter over the
 * same validation functions.
 */

export * from "./contracts/index.js";
export * from "./decode/index.js";
export * from "./pure/index.js";
export * from "./validate/index.js";
export * from "./runtime/task-queues.js";
export {
  DEFAULT_TEMPORAL_ADDRESS,
  DEFAULT_TEMPORAL_NAMESPACE,
  loadTemporalRuntimeConfig,
} from "./runtime/config.js";
