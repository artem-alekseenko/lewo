/**
 * Canonical Base32 for ExecutionScopeKey / artifactDirectoryKey.
 *
 * Representation: RFC 4648 Base32 alphabet (A-Z2-7), uppercase, **no padding**.
 * SHA-256 digests always encode to exactly 52 characters.
 */

const ALPHABET = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

export function encodeBase32Unpadded(bytes: Uint8Array): string {
  let bits = 0;
  let value = 0;
  let output = "";

  for (const byte of bytes) {
    value = (value << 8) | byte;
    bits += 8;
    while (bits >= 5) {
      output += ALPHABET[(value >>> (bits - 5)) & 31];
      bits -= 5;
    }
  }

  if (bits > 0) {
    output += ALPHABET[(value << (5 - bits)) & 31];
  }

  return output;
}

export const EXECUTION_SCOPE_KEY_BASE32_LENGTH = 52;
