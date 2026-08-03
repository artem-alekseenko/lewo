/**
 * Runtime configuration for Workers and operator clients.
 * Defaults target the TA003 local loopback topology.
 */

export const DEFAULT_TEMPORAL_ADDRESS = "127.0.0.1:7233";
export const DEFAULT_TEMPORAL_NAMESPACE = "lewo-agent-dev";

export interface TemporalRuntimeConfig {
  address: string;
  namespace: string;
}

function isLoopbackAddress(address: string): boolean {
  const host = address.includes("://")
    ? new URL(address).hostname
    : address.split(":")[0] ?? "";
  return host === "127.0.0.1" || host === "localhost" || host === "::1";
}

export function loadTemporalRuntimeConfig(
  env: NodeJS.ProcessEnv = process.env,
): TemporalRuntimeConfig {
  const address = env.TEMPORAL_ADDRESS?.trim() || DEFAULT_TEMPORAL_ADDRESS;
  const namespace = env.TEMPORAL_NAMESPACE?.trim() || DEFAULT_TEMPORAL_NAMESPACE;

  if (address.length === 0) {
    throw new Error("TEMPORAL_ADDRESS must be non-empty when set");
  }
  if (namespace.length === 0) {
    throw new Error("TEMPORAL_NAMESPACE must be non-empty when set");
  }
  if (!/^[A-Za-z0-9._-]+$/.test(namespace)) {
    throw new Error("TEMPORAL_NAMESPACE has invalid characters");
  }

  // Keep local defaults on loopback; allow explicit override but warn via throw
  // if someone tries to use a non-loopback host without an explicit allow flag.
  const allowNonLoopback = env.TEMPORAL_ALLOW_NON_LOOPBACK === "1";
  if (!isLoopbackAddress(address) && !allowNonLoopback) {
    throw new Error(
      `TEMPORAL_ADDRESS must be loopback for local TA003/TA004 topology (got ${address}). Set TEMPORAL_ALLOW_NON_LOOPBACK=1 only for explicitly authorized non-local use.`,
    );
  }

  return { address, namespace };
}
