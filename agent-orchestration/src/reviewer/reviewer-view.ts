import fs from "node:fs";
import path from "node:path";
import type { ArtifactBinding } from "../contracts/artifacts.js";
import type { ExecutionScopeKey } from "../contracts/identifiers.js";
import { failBoundary } from "../storage/errors.js";
import { ensureDirContained, resolveContainedPath } from "../storage/safe-path.js";
import { hashToSafeFileStem } from "../storage/opaque-id.js";
import { runRootSegments } from "../storage/layout.js";
import { materializeReviewSnapshotTree } from "./snapshot-observe.js";

export interface VerifiedEvidenceItem {
  binding: ArtifactBinding;
  bytes: Uint8Array;
}

export interface ReviewerEvidenceManifestItem {
  order: number;
  /** Staging path relative to evidence/ (trusted-generated, never from ArtifactRef). */
  relativePath: string;
  ref: string;
  digest: string;
}

export interface ReviewerEvidenceManifest {
  schemaVersion: "reviewer-evidence-manifest/1";
  items: ReviewerEvidenceManifestItem[];
}

export interface TrustedReviewerView {
  /** Wrapper root containing subject/ + evidence/. */
  viewRootAbs: string;
  subjectAbs: string;
  evidenceDirAbs: string;
  evidenceManifestAbs: string;
  manifest: ReviewerEvidenceManifest;
}

/**
 * After all evidence/snapshot checks pass, materialize a fresh sealed reviewer
 * input view that exposes exactly the verified evidence bytes and snapshot
 * subject — never an ArtifactStore directory or executor worktree.
 */
export function materializeTrustedReviewerView(input: {
  storageRoot: string;
  executionScopeKey: ExecutionScopeKey;
  renderAttempt: number;
  archiveBytes: Uint8Array;
  verifiedEvidence: readonly VerifiedEvidenceItem[];
}): TrustedReviewerView {
  const viewsParent = ensureDirContained(input.storageRoot, [
    ...runRootSegments(input.executionScopeKey),
    "reviewer-views",
  ]);

  // Fresh exclusive directory per physical render attempt.
  let viewRootAbs: string;
  try {
    viewRootAbs = fs.mkdtempSync(
      path.join(viewsParent, `render-${input.renderAttempt}-`),
    );
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer view directory create failed",
    );
  }
  fs.chmodSync(viewRootAbs, 0o700);

  const subjectAbs = path.join(viewRootAbs, "subject");
  const evidenceDirAbs = path.join(viewRootAbs, "evidence");
  fs.mkdirSync(evidenceDirAbs, { mode: 0o700 });

  materializeReviewSnapshotTree({
    archiveBytes: input.archiveBytes,
    destinationAbs: subjectAbs,
  });

  const manifestItems: ReviewerEvidenceManifestItem[] = [];
  for (let i = 0; i < input.verifiedEvidence.length; i += 1) {
    const item = input.verifiedEvidence[i]!;
    const orderPrefix = String(i).padStart(3, "0");
    // Opaque staging name from digest — never from ArtifactRef text.
    const opaque = hashToSafeFileStem(item.binding.digest);
    const relativePath = `${orderPrefix}-${opaque}.bin`;
    const stagingAbs = path.join(evidenceDirAbs, relativePath);
    if (!stagingAbs.startsWith(`${evidenceDirAbs}${path.sep}`)) {
      failBoundary(
        "orchestration_invariant_failed",
        "reviewer evidence staging path escaped evidence directory",
      );
    }
    try {
      const fd = fs.openSync(
        stagingAbs,
        fs.constants.O_WRONLY |
          fs.constants.O_CREAT |
          fs.constants.O_EXCL |
          fs.constants.O_NOFOLLOW,
        0o440,
      );
      try {
        fs.writeFileSync(fd, item.bytes);
        fs.fchmodSync(fd, 0o440);
      } finally {
        fs.closeSync(fd);
      }
    } catch {
      failBoundary(
        "orchestration_invariant_failed",
        "reviewer evidence staging write failed",
      );
    }
    manifestItems.push({
      order: i,
      relativePath,
      ref: item.binding.ref,
      digest: item.binding.digest,
    });
  }

  const manifest: ReviewerEvidenceManifest = {
    schemaVersion: "reviewer-evidence-manifest/1",
    items: manifestItems,
  };
  const evidenceManifestAbs = path.join(evidenceDirAbs, "manifest.json");
  const manifestBytes = new TextEncoder().encode(
    `${JSON.stringify(manifest, null, 2)}\n`,
  );
  try {
    const fd = fs.openSync(
      evidenceManifestAbs,
      fs.constants.O_WRONLY |
        fs.constants.O_CREAT |
        fs.constants.O_EXCL |
        fs.constants.O_NOFOLLOW,
      0o440,
    );
    try {
      fs.writeFileSync(fd, manifestBytes);
      fs.fchmodSync(fd, 0o440);
    } finally {
      fs.closeSync(fd);
    }
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer evidence manifest write failed",
    );
  }

  // Seal view root (subject already sealed by materialize; evidence files 0440).
  try {
    fs.chmodSync(evidenceDirAbs, 0o550);
    fs.chmodSync(viewRootAbs, 0o550);
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer view seal failed",
    );
  }

  // Containment proof relative to storage root.
  resolveContainedPath(
    input.storageRoot,
    path.relative(input.storageRoot, viewRootAbs).split(path.sep),
  );

  return {
    viewRootAbs,
    subjectAbs,
    evidenceDirAbs,
    evidenceManifestAbs,
    manifest,
  };
}
