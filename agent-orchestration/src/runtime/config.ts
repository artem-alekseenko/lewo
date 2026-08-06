/**
 * Runtime configuration for Workers and operator clients.
 *
 * TA013.1: prefer {@link loadTemporalConnectionConfig} from
 * `./temporal-connection.js` for connection construction (includes mTLS).
 */

export {
  DEFAULT_TEMPORAL_ADDRESS,
  DEFAULT_TEMPORAL_NAMESPACE,
  loadTemporalConnectionConfig,
  buildNativeConnectionConnectOptions,
  buildClientConnectionConnectOptions,
} from "./temporal-connection.js";
export type {
  TemporalConnectionConfig,
  NativeConnectionConnectOptions,
  ClientConnectionConnectOptions,
} from "./temporal-connection.js";

import { loadTemporalConnectionConfig } from "./temporal-connection.js";

export interface TemporalRuntimeConfig {
  address: string;
  namespace: string;
}

/**
 * Load Temporal address + namespace for the current runtime mode.
 *
 * Development: loopback defaults remain usable.
 * Production: explicit address + namespace required.
 */
export function loadTemporalRuntimeConfig(
  env: NodeJS.ProcessEnv = process.env,
): TemporalRuntimeConfig {
  const full = loadTemporalConnectionConfig(env);
  return { address: full.address, namespace: full.namespace };
}
