import { failDecode } from "./errors.js";

/**
 * Shared deterministic decoder for trusted taskNamedCommands identities.
 * Used by TaskContext and RunValidation input boundaries — one grammar.
 *
 * Validates command identity only; does not invent shell execution semantics.
 */
export function decodeTaskNamedCommands(
  value: unknown,
  label: string,
): readonly string[] {
  if (!Array.isArray(value)) {
    failDecode(`${label}: must be an array`);
  }
  const out: string[] = [];
  for (let i = 0; i < value.length; i += 1) {
    const item = value[i];
    if (typeof item !== "string" || item.trim().length === 0) {
      failDecode(`${label}[${i}]: must be a non-empty string`);
    }
    if (
      item.includes("\0") ||
      item.includes("\n") ||
      item.includes("\r") ||
      item.length > 4_096
    ) {
      failDecode(`${label}[${i}]: invalid command identity`);
    }
    // Reject path-like smuggling disguised as commands.
    if (
      item.startsWith("/") ||
      item.startsWith("./") ||
      item.startsWith("../") ||
      /^[A-Za-z]:[\\/]/.test(item)
    ) {
      failDecode(`${label}[${i}]: must not be a filesystem path`);
    }
    out.push(item);
  }
  return out;
}
