/**
 * Public export surface for @lewo/agent-orchestration (TA004/TA005).
 *
 * Workflow entrypoints are consumed via the Worker workflowsPath bundle.
 * This module exports contracts, pure helpers, and decoders for library use.
 */

export * from "./contracts/index.js";
export * from "./decode/index.js";
export * from "./pure/index.js";
export * from "./runtime/task-queues.js";
export {
  DEFAULT_TEMPORAL_ADDRESS,
  DEFAULT_TEMPORAL_NAMESPACE,
  loadTemporalRuntimeConfig,
} from "./runtime/config.js";
