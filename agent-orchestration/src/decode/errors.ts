export class DecodeError extends Error {
  override readonly name = "DecodeError";

  constructor(message: string) {
    super(message);
  }
}

export function failDecode(message: string): never {
  throw new DecodeError(message);
}

export function assertObject(
  value: unknown,
  label: string,
): asserts value is Record<string, unknown> {
  if (value === null || typeof value !== "object" || Array.isArray(value)) {
    failDecode(`${label} must be a non-null object`);
  }
}

/** Closed exact field set: reject unknown keys and require every allowed key. */
export function assertExactKeys(
  value: Record<string, unknown>,
  allowed: readonly string[],
  label: string,
): void {
  const allowedSet = new Set(allowed);
  for (const key of Object.keys(value)) {
    if (!allowedSet.has(key)) {
      failDecode(`${label}: unknown field ${key}`);
    }
  }
  for (const key of allowed) {
    if (!(key in value)) {
      failDecode(`${label}: missing field ${key}`);
    }
  }
}

/** Exhaustive discriminant helper — assign to prove all union members handled. */
export function assertNever(value: never, label: string): never {
  failDecode(`${label}: unhandled discriminant`);
}
