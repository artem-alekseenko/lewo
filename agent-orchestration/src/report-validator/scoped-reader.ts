import type { ArtifactRef, ExecutionScopeKey } from "../contracts/identifiers.js";
import type { ArtifactByteReader } from "../validate/artifact-byte-reader.js";
import type { FilesystemArtifactStore } from "../storage/filesystem-artifact-store.js";

/**
 * ArtifactByteReader scoped to a trusted ExecutionScopeKey.
 * Artifact reads never escape the claimed run namespace.
 */
export function createScopedArtifactByteReader(input: {
  artifactStore: FilesystemArtifactStore;
  executionScopeKey: ExecutionScopeKey;
}): ArtifactByteReader {
  return {
    async read(ref: ArtifactRef): Promise<Uint8Array> {
      return input.artifactStore.read({
        executionScopeKey: input.executionScopeKey,
        ref,
      });
    },
  };
}
