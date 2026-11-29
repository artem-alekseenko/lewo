import { sha256 } from "@noble/hashes/sha2.js";
import type { ExecutionScopeKey } from "../contracts/identifiers.js";
import { brandExecutionScopeKey } from "../decode/artifacts.js";
import {
  encodeBase32Unpadded,
  EXECUTION_SCOPE_KEY_BASE32_LENGTH,
} from "./base32.js";

/**
 * Authoritative ExecutionScopeKey derivation (also artifactDirectoryKey):
 *   base32(sha256(namespace + "\0" + workflowId + "\0" + requestCorrelationId))
 *
 * Uses @noble/hashes (pure) for Workflow-sandbox compatibility.
 * Does NOT use Temporal Run ID.
 */
export function deriveExecutionScopeKey(input: {
  namespace: string;
  workflowId: string;
  requestCorrelationId: string;
}): ExecutionScopeKey {
  const { namespace, workflowId, requestCorrelationId } = input;
  if (namespace.length === 0) {
    throw new Error("namespace must be non-empty");
  }
  if (workflowId.length === 0) {
    throw new Error("workflowId must be non-empty");
  }
  if (requestCorrelationId.length === 0) {
    throw new Error("requestCorrelationId must be non-empty");
  }

  const encoder = new TextEncoder();
  const ns = encoder.encode(namespace);
  const wid = encoder.encode(workflowId);
  const cid = encoder.encode(requestCorrelationId);
  const payload = new Uint8Array(ns.length + 1 + wid.length + 1 + cid.length);
  payload.set(ns, 0);
  payload[ns.length] = 0;
  payload.set(wid, ns.length + 1);
  payload[ns.length + 1 + wid.length] = 0;
  payload.set(cid, ns.length + 1 + wid.length + 1);

  const digest = sha256(payload);
  const encoded = encodeBase32Unpadded(digest);
  if (encoded.length !== EXECUTION_SCOPE_KEY_BASE32_LENGTH) {
    throw new Error(
      `ExecutionScopeKey encoding invariant failed: expected ${EXECUTION_SCOPE_KEY_BASE32_LENGTH} chars`,
    );
  }
  return brandExecutionScopeKey(encoded);
}
