import { afterEach, describe, expect, it, vi } from "vitest";
import {
  OperationIdLifecycleError,
  createOperationId,
  createOperationIdLifecycle,
  isOperationId,
  isOperationIdLifecycleError,
  type OperationIdEntropy,
} from "@/features/onboarding/application/operation_id";

const SAMPLE_V4_A = "550e8400-e29b-41d4-a716-446655440000";
const SAMPLE_V4_B = "6ba7b810-9dad-41d1-80b4-00c04fd430c8";
const NIL_UUID = "00000000-0000-0000-0000-000000000000";
const UUID_V1 = "6ba7b810-9dad-11d1-80b4-00c04fd430c8";

function sequenceEntropy(ids: readonly string[]): OperationIdEntropy {
  let index = 0;
  return {
    randomUUID() {
      const next = ids[index];
      index += 1;
      if (next === undefined) {
        throw new Error("entropy exhausted");
      }
      return next;
    },
  };
}

describe("OperationId lifecycle", () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("creates a UUIDv4 OperationId before document resolve (FR-OFF-002)", () => {
    const lifecycle = createOperationIdLifecycle({
      entropy: sequenceEntropy([SAMPLE_V4_A, SAMPLE_V4_B]),
    });

    expect(lifecycle.current()).toBeUndefined();
    const created = lifecycle.createBeforeDocumentResolve();

    expect(isOperationId(created)).toBe(true);
    expect(created).toBe(SAMPLE_V4_A);
    expect(lifecycle.requireForDocumentResolve()).toBe(created);
  });

  it("reuses the same ID across create-before-resolve and require-for-resolve", () => {
    const randomUUID = vi.fn(() => SAMPLE_V4_A);
    const lifecycle = createOperationIdLifecycle({
      entropy: { randomUUID },
    });

    const first = lifecycle.createBeforeDocumentResolve();
    const second = lifecycle.createBeforeDocumentResolve();
    const forResolve = lifecycle.requireForDocumentResolve();

    expect(first).toBe(SAMPLE_V4_A);
    expect(second).toBe(first);
    expect(forResolve).toBe(first);
    expect(randomUUID).toHaveBeenCalledTimes(1);
  });

  it("fails closed on document resolve when the ID was never created", () => {
    const randomUUID = vi.fn(() => SAMPLE_V4_A);
    const lifecycle = createOperationIdLifecycle({
      entropy: { randomUUID },
    });

    expect(() => lifecycle.requireForDocumentResolve()).toThrow(
      OperationIdLifecycleError,
    );
    try {
      lifecycle.requireForDocumentResolve();
      expect.unreachable("requireForDocumentResolve must fail closed");
    } catch (error) {
      expect(isOperationIdLifecycleError(error)).toBe(true);
      if (isOperationIdLifecycleError(error)) {
        expect(error.code).toBe("operation_id_not_created");
        expect(error.message).toBe("error.operation_id_not_created");
      }
    }
    expect(lifecycle.current()).toBeUndefined();
    expect(randomUUID).not.toHaveBeenCalled();
  });

  it("mints a new ID for a new logical mutation and then keeps that ID stable", () => {
    const lifecycle = createOperationIdLifecycle({
      entropy: sequenceEntropy([SAMPLE_V4_A, SAMPLE_V4_B]),
    });

    const original = lifecycle.createBeforeDocumentResolve();
    const replacement = lifecycle.beginNewLogicalMutation();

    expect(original).toBe(SAMPLE_V4_A);
    expect(replacement).toBe(SAMPLE_V4_B);
    expect(replacement).not.toBe(original);
    expect(lifecycle.createBeforeDocumentResolve()).toBe(replacement);
    expect(lifecycle.requireForDocumentResolve()).toBe(replacement);
  });

  it("rejects non-v4 entropy instead of inventing an identifier (RV-SEC-002)", () => {
    expect(() =>
      createOperationId({ randomUUID: () => NIL_UUID }),
    ).toThrow(OperationIdLifecycleError);
    expect(() =>
      createOperationId({ randomUUID: () => UUID_V1 }),
    ).toThrow(OperationIdLifecycleError);
    expect(() =>
      createOperationId({ randomUUID: () => "not-a-uuid" }),
    ).toThrow(OperationIdLifecycleError);

    const lifecycle = createOperationIdLifecycle({
      entropy: { randomUUID: () => NIL_UUID },
    });
    expect(() => lifecycle.createBeforeDocumentResolve()).toThrow(
      OperationIdLifecycleError,
    );
    expect(lifecycle.current()).toBeUndefined();
  });

  it("uses platform CSPRNG UUIDv4 when entropy is not injected", () => {
    const lifecycle = createOperationIdLifecycle();
    const created = lifecycle.createBeforeDocumentResolve();

    expect(isOperationId(created)).toBe(true);
    expect(lifecycle.requireForDocumentResolve()).toBe(created);
  });

  it("does not persist the OperationId in IndexedDB or Web Storage (ADR-0005)", () => {
    const localSet = vi.spyOn(globalThis.localStorage, "setItem");
    const sessionSet = vi.spyOn(globalThis.sessionStorage, "setItem");
    const indexedDbOpen =
      globalThis.indexedDB === undefined
        ? undefined
        : vi.spyOn(globalThis.indexedDB, "open");

    const lifecycle = createOperationIdLifecycle({
      entropy: sequenceEntropy([SAMPLE_V4_A]),
    });
    lifecycle.createBeforeDocumentResolve();
    lifecycle.requireForDocumentResolve();

    expect(localSet).not.toHaveBeenCalled();
    expect(sessionSet).not.toHaveBeenCalled();
    if (indexedDbOpen !== undefined) {
      expect(indexedDbOpen).not.toHaveBeenCalled();
    }
  });

  it("keeps independent lifecycles on separate IDs", () => {
    const first = createOperationIdLifecycle({
      entropy: sequenceEntropy([SAMPLE_V4_A]),
    });
    const second = createOperationIdLifecycle({
      entropy: sequenceEntropy([SAMPLE_V4_B]),
    });

    expect(first.createBeforeDocumentResolve()).toBe(SAMPLE_V4_A);
    expect(second.createBeforeDocumentResolve()).toBe(SAMPLE_V4_B);
  });
});
