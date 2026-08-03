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
