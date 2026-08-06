import type { ArtifactProducer } from "../runtime/capability-ids.js";
import type { ArtifactStoreAuthority } from "../storage/filesystem-artifact-store.js";
import { failBoundary } from "../storage/errors.js";
import type { CapabilityRoot } from "../runtime/capability-roots.js";

/**
 * Build role-scoped artifact authority from producer capability roots.
 *
 * writeProducer: zero or one writable producer for this Worker.
 * readProducers: explicit authorized producers (must include write when set).
 */
export function buildArtifactStoreAuthority(input: {
  roots: Readonly<Partial<Record<ArtifactProducer, CapabilityRoot>>>;
  writeProducer?: ArtifactProducer;
  readProducers: readonly ArtifactProducer[];
}): ArtifactStoreAuthority {
  const readRoots: string[] = [];
  for (const producer of input.readProducers) {
    const root = input.roots[producer];
    if (root === undefined) {
      failBoundary(
        "orchestration_invariant_failed",
        "artifact capability root missing for authorized producer",
      );
    }
    readRoots.push(root);
  }
  if (input.writeProducer !== undefined) {
    const writeRoot = input.roots[input.writeProducer];
    if (writeRoot === undefined) {
      failBoundary(
        "orchestration_invariant_failed",
        "artifact write capability root missing",
      );
    }
    return { writeRoot, readRoots };
  }
  return { readRoots };
}

/** Minimal producer matrices derived from Activity dataflow (incl. correction). */
export const ARTIFACT_ROLE_MATRIX = {
  workspace: {
    writeProducer: "workspace" as const,
    readProducers: ["workspace"] as const,
  },
  executor: {
    writeProducer: "executor" as const,
    // Correction reads validation + reviewer evidence; prior draft is own.
    readProducers: ["executor", "validation", "reviewer"] as const,
  },
  validation: {
    writeProducer: "validation" as const,
    // Reads executor drafts/changes + workspace measurements.
    readProducers: ["validation", "executor", "workspace"] as const,
  },
  reviewer: {
    writeProducer: "reviewer" as const,
    // Evidence set may include workspace/executor/validation artifacts.
    readProducers: [
      "reviewer",
      "validation",
      "executor",
      "workspace",
    ] as const,
  },
  commit: {
    readProducers: [
      "workspace",
      "executor",
      "validation",
      "reviewer",
    ] as const,
  },
  "report-validator": {
    readProducers: [
      "workspace",
      "executor",
      "validation",
      "reviewer",
    ] as const,
  },
} as const;
