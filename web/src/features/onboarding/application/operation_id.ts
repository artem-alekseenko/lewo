/**
 * OperationId lifecycle helper (T207).
 *
 * FR-OFF-002: each logical profile mutation uses one stable client-generated
 * OperationId. Plan / ADR-0002: the client creates that ID before document
 * resolve so the server can preauthorize it. ADR-0005: the ID is
 * client-generated CSPRNG material later stored with the one pending mutation;
 * IndexedDB persistence remains T225. FR-OFF-008: this helper MUST NOT invent
 * or extend server-issued operation expiry from client wall time.
 *
 * Screen resolve (T208) and submit orchestration (T211) consume this helper.
 * This module does not call the authenticated HTTP client, persist credentials,
 * or import Vue, a router, or a global state library.
 */

/** Wire `OperationId` (`@format("uuid")`); this helper only mints UUIDv4. */
export type OperationId = string & { readonly __brand: "OperationId" };

/**
 * RFC 4122 version-4 UUID. Version nibble is `4`; variant is RFC 4122
 * (`8`, `9`, `a`, or `b`).
 */
const UUID_V4 =
  /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/i;

export const OPERATION_ID_LIFECYCLE_ERROR_CODES = [
  "operation_id_not_created",
  "operation_id_unavailable",
] as const;

export type OperationIdLifecycleErrorCode =
  (typeof OPERATION_ID_LIFECYCLE_ERROR_CODES)[number];

const OPERATION_ID_LIFECYCLE_ERROR_MESSAGE_IDS: {
  readonly [Code in OperationIdLifecycleErrorCode]: `error.${Code}`;
} = {
  operation_id_not_created: "error.operation_id_not_created",
  operation_id_unavailable: "error.operation_id_unavailable",
};

function isOperationIdLifecycleErrorCode(
  value: unknown,
): value is OperationIdLifecycleErrorCode {
  return (
    typeof value === "string" &&
    (OPERATION_ID_LIFECYCLE_ERROR_CODES as readonly string[]).includes(value)
  );
}

/**
 * Bounded lifecycle failure. Message is a stable messageId only.
 * Instances MUST NOT carry tokens, bindings, or raw entropy.
 */
export class OperationIdLifecycleError extends Error {
  readonly code: OperationIdLifecycleErrorCode;

  constructor(code: OperationIdLifecycleErrorCode) {
    const resolved: OperationIdLifecycleErrorCode =
      isOperationIdLifecycleErrorCode(code)
        ? code
        : "operation_id_unavailable";
    super(OPERATION_ID_LIFECYCLE_ERROR_MESSAGE_IDS[resolved]);
    this.name = "OperationIdLifecycleError";
    this.code = resolved;
  }

  toJSON(): {
    name: string;
    code: OperationIdLifecycleErrorCode;
    message: string;
  } {
    return {
      name: this.name,
      code: this.code,
      message: this.message,
    };
  }
}

export function isOperationIdLifecycleError(
  error: unknown,
): error is OperationIdLifecycleError {
  return error instanceof OperationIdLifecycleError;
}

export function isOperationId(value: unknown): value is OperationId {
  return typeof value === "string" && UUID_V4.test(value);
}

/** CSPRNG seam for tests. Production uses `globalThis.crypto.randomUUID`. */
export type OperationIdEntropy = {
  readonly randomUUID: () => string;
};

function resolveEntropy(entropy: OperationIdEntropy | undefined): OperationIdEntropy {
  if (entropy !== undefined) {
    return entropy;
  }
  const cryptoSource = globalThis.crypto;
  if (
    cryptoSource === undefined ||
    typeof cryptoSource.randomUUID !== "function"
  ) {
    throw new OperationIdLifecycleError("operation_id_unavailable");
  }
  return cryptoSource;
}

/**
 * Mint one UUIDv4 OperationId. Fails closed when entropy is missing or the
 * result is not RFC 4122 version 4 (RV-SEC-002: no heuristic invention).
 */
export function createOperationId(entropy?: OperationIdEntropy): OperationId {
  const source = resolveEntropy(entropy);
  let candidate: string;
  try {
    candidate = source.randomUUID();
  } catch {
    throw new OperationIdLifecycleError("operation_id_unavailable");
  }
  if (!isOperationId(candidate)) {
    throw new OperationIdLifecycleError("operation_id_unavailable");
  }
  return candidate;
}

export type OperationIdLifecycle = {
  /**
   * Create the ID if absent, otherwise reuse it. Call this before document
   * resolve so the same ID is what the server preauthorizes.
   */
  createBeforeDocumentResolve(): OperationId;
  /** Peek without creating. */
  current(): OperationId | undefined;
  /**
   * Return the already-created ID for resolve or mutation. Never mints.
   * Fails closed when `createBeforeDocumentResolve` has not run.
   */
  requireForDocumentResolve(): OperationId;
  /**
   * Start a new logical mutation (corrections use a new ID per ADR-0002).
   * The previous ID is replaced and is not reused.
   */
  beginNewLogicalMutation(): OperationId;
};

export type OperationIdLifecycleOptions = {
  readonly entropy?: OperationIdEntropy;
};

export function createOperationIdLifecycle(
  options: OperationIdLifecycleOptions = {},
): OperationIdLifecycle {
  const entropy = options.entropy;
  let current: OperationId | undefined;

  return {
    createBeforeDocumentResolve() {
      if (current === undefined) {
        current = createOperationId(entropy);
      }
      return current;
    },
    current() {
      return current;
    },
    requireForDocumentResolve() {
      if (current === undefined) {
        throw new OperationIdLifecycleError("operation_id_not_created");
      }
      return current;
    },
    beginNewLogicalMutation() {
      current = createOperationId(entropy);
      return current;
    },
  };
}
