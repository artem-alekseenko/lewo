import fs from "node:fs/promises";
import path from "node:path";
import type { ArtifactRef } from "../contracts/identifiers.js";
import { decodeArtifactRef } from "../decode/artifacts.js";
import { assertObject, failDecode } from "../decode/errors.js";
import type { ArtifactByteReader } from "../validate/artifact-byte-reader.js";

export class LocalArtifactResolverError extends Error {
  override readonly name = "LocalArtifactResolverError";

  constructor(message: string) {
    super(message);
  }
}

export interface LocalArtifactMapEntry {
  ref: string;
  path: string;
}

/**
 * CLI-only adapter: explicit opaque-ref → relative-path mapping under a root.
 * This is NOT the TA007 ArtifactStore contract.
 *
 * Mapping JSON uses an array of entries so duplicate/conflicting refs remain
 * detectable after JSON.parse (object-key maps cannot preserve duplicates).
 */
export function createLocalMappedArtifactReader(input: {
  rootDirectory: string;
  mappings: ReadonlyMap<string, string>;
}): ArtifactByteReader {
  const rootRealPromise = fs.realpath(input.rootDirectory).catch((err) => {
    throw new LocalArtifactResolverError(
      `artifact root is not readable: ${err instanceof Error ? err.message : "unknown"}`,
    );
  });

  return {
    async read(ref: ArtifactRef): Promise<Uint8Array> {
      const rootReal = await rootRealPromise;
      const relative = input.mappings.get(ref);
      if (relative === undefined) {
        throw new LocalArtifactResolverError(
          `missing ArtifactRef mapping for opaque ref`,
        );
      }
      if (path.isAbsolute(relative)) {
        throw new LocalArtifactResolverError(
          "artifact mapping must be a relative path (absolute escape rejected)",
        );
      }
      const normalized = path.normalize(relative);
      if (
        normalized === ".." ||
        normalized.startsWith(`..${path.sep}`) ||
        normalized.includes(`${path.sep}..${path.sep}`) ||
        normalized.endsWith(`${path.sep}..`)
      ) {
        throw new LocalArtifactResolverError(
          "artifact mapping path escape (..) rejected",
        );
      }
      const joined = path.join(rootReal, normalized);
      let targetReal: string;
      try {
        targetReal = await fs.realpath(joined);
      } catch {
        throw new LocalArtifactResolverError(
          "mapped artifact is missing or unreadable",
        );
      }
      const rootPrefix = rootReal.endsWith(path.sep)
        ? rootReal
        : `${rootReal}${path.sep}`;
      if (targetReal !== rootReal && !targetReal.startsWith(rootPrefix)) {
        throw new LocalArtifactResolverError(
          "artifact mapping symlink/path escape outside configured root rejected",
        );
      }
      try {
        return new Uint8Array(await fs.readFile(targetReal));
      } catch {
        throw new LocalArtifactResolverError(
          "mapped artifact is missing or unreadable",
        );
      }
    },
  };
}

export function decodeLocalArtifactMap(
  value: unknown,
  label = "LocalArtifactMap",
): {
  rootDirectory: string;
  mappings: ReadonlyMap<string, string>;
} {
  assertObject(value, label);
  if (typeof value.rootDirectory !== "string" || value.rootDirectory.length === 0) {
    failDecode(`${label}.rootDirectory: must be non-empty string`);
  }
  if (!Array.isArray(value.mappings)) {
    failDecode(
      `${label}.mappings: must be an array of { ref, path } entries`,
    );
  }
  const mappings = new Map<string, string>();
  for (let index = 0; index < value.mappings.length; index += 1) {
    const entry = value.mappings[index];
    assertObject(entry, `${label}.mappings[${index}]`);
    if (typeof entry.ref !== "string" || entry.ref.length === 0) {
      failDecode(`${label}.mappings[${index}].ref: must be non-empty string`);
    }
    if (typeof entry.path !== "string" || entry.path.length === 0) {
      failDecode(
        `${label}.mappings[${index}].path: must be non-empty relative path`,
      );
    }
    const ref = decodeArtifactRef(entry.ref, `${label}.mappings[${index}].ref`);
    const existing = mappings.get(ref);
    if (existing !== undefined) {
      if (existing === entry.path) {
        failDecode(`${label}: duplicate ArtifactRef mapping entry`);
      }
      failDecode(`${label}: conflicting ArtifactRef mapping`);
    }
    mappings.set(ref, entry.path);
  }
  return {
    rootDirectory: value.rootDirectory,
    mappings,
  };
}
