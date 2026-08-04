import assert from "node:assert/strict";
import { describe, it } from "node:test";
import {
  canonicalizeImplementationSourceProvenance,
  sha256SourceBindingDigest,
} from "../src/canonical/implementation-source.js";
import type { ImplementationSourceProvenance } from "../src/contracts/sources.js";
import { DecodeError } from "../src/decode/errors.js";
import {
  brandArtifactDigest,
  decodeAuthorizationDigest,
} from "../src/decode/digests.js";
import { decodeArtifactRef } from "../src/decode/artifacts.js";
import {
  reviewerActivityKey,
  validateImplActivityKey,
} from "../src/pure/activity-keys.js";
import { brandEvidenceSetDigest } from "../src/validate/hash.js";
import {
  fakeImplementationReportBinding,
  newCorrelationId,
  scopeFor,
  TA007_TASK_KEY,
} from "./helpers/ta007-fixtures.js";

function binding(refSuffix: string, digestByte: string) {
  return {
    ref: decodeArtifactRef(`ar1.${refSuffix.padEnd(64, "0").slice(0, 64)}`),
    digest: brandArtifactDigest(`sha256:${digestByte.repeat(32)}`),
  };
}

describe("TA007 SourceBindingDigest / activity keys", () => {
  it("37-39 / R22. SourceBindingDigest field sensitivity per branch", () => {
    const scope = scopeFor({
      workflowId: "lewo:v1:demo-repo:demo-task",
      requestCorrelationId: newCorrelationId(),
    });
    const passed: ImplementationSourceProvenance = {
      kind: "validation",
      validationKind: "passed",
      validationResult: binding("pass", "aa"),
      treeRevision: "a".repeat(40),
    };
    const blocked: ImplementationSourceProvenance = {
      kind: "validation",
      validationKind: "blocked_external",
      validationResult: binding("blk", "bb"),
      treeRevision: "b".repeat(40),
      externalBlockCodes: ["environment_unavailable"],
    };
    const executorBlocked: ImplementationSourceProvenance = {
      kind: "executor_blocked",
      blockerEvidence: binding("evi", "cc"),
      externalBlockCodes: ["external_prerequisite"],
      workspaceMeasurement: {
        measurement: binding("meas", "dd"),
        workspaceRef: { __brand: "WorkspaceRef", id: "ws1." + "e".repeat(64) },
        treeRevision: "c".repeat(40),
        executionScopeKey: scope,
        taskKey: TA007_TASK_KEY,
        requestCorrelationId: newCorrelationId(),
        logicalImplementationAttempt: 0,
      },
    };

    assert.equal(
      sha256SourceBindingDigest(passed),
      sha256SourceBindingDigest({ ...passed }),
    );
    assert.notEqual(
      sha256SourceBindingDigest(passed),
      sha256SourceBindingDigest(blocked),
    );
    assert.notEqual(
      sha256SourceBindingDigest(blocked),
      sha256SourceBindingDigest(executorBlocked),
    );

    // validation/passed fields
    assert.notEqual(
      sha256SourceBindingDigest(passed),
      sha256SourceBindingDigest({
        ...passed,
        validationResult: binding("pass", "ee"),
      }),
    );
    assert.notEqual(
      sha256SourceBindingDigest(passed),
      sha256SourceBindingDigest({
        ...passed,
        validationResult: {
          ...passed.validationResult,
          ref: decodeArtifactRef(`ar1.${"f".repeat(64)}`),
        },
      }),
    );
    assert.notEqual(
      sha256SourceBindingDigest(passed),
      sha256SourceBindingDigest({
        ...passed,
        treeRevision: "1".repeat(40),
      }),
    );

    // validation/blocked_external fields
    assert.notEqual(
      sha256SourceBindingDigest(blocked),
      sha256SourceBindingDigest({
        ...blocked,
        validationResult: binding("blk", "11"),
      }),
    );
    assert.notEqual(
      sha256SourceBindingDigest(blocked),
      sha256SourceBindingDigest({
        ...blocked,
        treeRevision: "2".repeat(40),
      }),
    );
    assert.notEqual(
      sha256SourceBindingDigest(blocked),
      sha256SourceBindingDigest({
        ...blocked,
        externalBlockCodes: ["normative_conflict"],
      }),
    );

    // executor_blocked fields
    assert.notEqual(
      sha256SourceBindingDigest(executorBlocked),
      sha256SourceBindingDigest({
        ...executorBlocked,
        blockerEvidence: binding("evi", "22"),
      }),
    );
    assert.notEqual(
      sha256SourceBindingDigest(executorBlocked),
      sha256SourceBindingDigest({
        ...executorBlocked,
        externalBlockCodes: ["environment_unavailable"],
      }),
    );
    assert.notEqual(
      sha256SourceBindingDigest(executorBlocked),
      sha256SourceBindingDigest({
        ...executorBlocked,
        workspaceMeasurement: {
          ...executorBlocked.workspaceMeasurement,
          measurement: binding("meas", "33"),
        },
      }),
    );
    assert.notEqual(
      sha256SourceBindingDigest(executorBlocked),
      sha256SourceBindingDigest({
        ...executorBlocked,
        workspaceMeasurement: {
          ...executorBlocked.workspaceMeasurement,
          workspaceRef: {
            __brand: "WorkspaceRef" as const,
            id: "ws1." + "9".repeat(64),
          },
        },
      }),
    );
    assert.notEqual(
      sha256SourceBindingDigest(executorBlocked),
      sha256SourceBindingDigest({
        ...executorBlocked,
        workspaceMeasurement: {
          ...executorBlocked.workspaceMeasurement,
          treeRevision: "4".repeat(40),
        },
      }),
    );
    assert.notEqual(
      sha256SourceBindingDigest(executorBlocked),
      sha256SourceBindingDigest({
        ...executorBlocked,
        workspaceMeasurement: {
          ...executorBlocked.workspaceMeasurement,
          executionScopeKey: scopeFor({
            workflowId: "lewo:v1:demo-repo:demo-task",
            requestCorrelationId: newCorrelationId(),
          }),
        },
      }),
    );
    assert.notEqual(
      sha256SourceBindingDigest(executorBlocked),
      sha256SourceBindingDigest({
        ...executorBlocked,
        workspaceMeasurement: {
          ...executorBlocked.workspaceMeasurement,
          taskKey: "other-task",
        },
      }),
    );
    assert.notEqual(
      sha256SourceBindingDigest(executorBlocked),
      sha256SourceBindingDigest({
        ...executorBlocked,
        workspaceMeasurement: {
          ...executorBlocked.workspaceMeasurement,
          requestCorrelationId: newCorrelationId(),
        },
      }),
    );
    assert.notEqual(
      sha256SourceBindingDigest(executorBlocked),
      sha256SourceBindingDigest({
        ...executorBlocked,
        workspaceMeasurement: {
          ...executorBlocked.workspaceMeasurement,
          logicalImplementationAttempt: 1,
        },
      }),
    );

    // Canonicalizer rejects noncanonical externalBlockCodes via cast.
    assert.throws(
      () =>
        canonicalizeImplementationSourceProvenance({
          ...blocked,
          externalBlockCodes: [
            "normative_conflict",
            "environment_unavailable",
          ] as never,
        }),
      (err: unknown) => err instanceof DecodeError,
    );

    // Invalid discriminators cannot canonicalize (no implicit fallback).
    assert.throws(
      () =>
        canonicalizeImplementationSourceProvenance({
          kind: "bogus",
          blockerEvidence: binding("evi", "cc"),
          externalBlockCodes: ["external_prerequisite"],
          workspaceMeasurement: executorBlocked.workspaceMeasurement,
        } as never),
      (err: unknown) => err instanceof DecodeError,
    );
    assert.throws(
      () =>
        canonicalizeImplementationSourceProvenance({
          kind: "validation",
          validationKind: "bogus",
          validationResult: binding("blk", "bb"),
          treeRevision: "b".repeat(40),
          externalBlockCodes: ["environment_unavailable"],
        } as never),
      (err: unknown) => err instanceof DecodeError,
    );
    assert.throws(
      () =>
        canonicalizeImplementationSourceProvenance({
          kind: "bogus",
          blockerEvidence: binding("evi", "cc"),
          externalBlockCodes: ["external_prerequisite"],
          workspaceMeasurement: executorBlocked.workspaceMeasurement,
        } as never),
      (err: unknown) => err instanceof DecodeError,
    );
    assert.throws(
      () =>
        sha256SourceBindingDigest({
          kind: "validation",
          validationKind: "bogus",
          validationResult: binding("blk", "bb"),
          treeRevision: "b".repeat(40),
          externalBlockCodes: ["environment_unavailable"],
        } as never),
      (err: unknown) => err instanceof DecodeError,
    );
    assert.throws(
      () =>
        canonicalizeImplementationSourceProvenance({
          ...passed,
          externalBlockCodes: ["environment_unavailable"],
        } as never),
      (err: unknown) => err instanceof DecodeError,
    );
  });

  it("40. validate-impl key requires SourceBindingDigest without artifact read", () => {
    const scope = scopeFor({
      workflowId: "lewo:v1:demo-repo:demo-task",
      requestCorrelationId: newCorrelationId(),
    });
    const source: ImplementationSourceProvenance = {
      kind: "validation",
      validationKind: "passed",
      validationResult: fakeImplementationReportBinding("v"),
      treeRevision: "d".repeat(40),
    };
    const sourceBindingDigest = sha256SourceBindingDigest(source);
    const key = validateImplActivityKey({
      executionScopeKey: scope,
      reportDigest: brandArtifactDigest(`sha256:${"12".repeat(32)}`),
      sourceBindingDigest,
      logicalImplementationAttempt: 0,
    });
    assert.equal(key.startsWith(`${scope}:validate-impl:`), true);
    assert.equal(key.includes(sourceBindingDigest), true);
  });

  it("41-42. Changed EvidenceSetDigest changes reviewer identity; same keeps it", () => {
    const scope = scopeFor({
      workflowId: "lewo:v1:demo-repo:demo-task",
      requestCorrelationId: newCorrelationId(),
    });
    const base = {
      executionScopeKey: scope,
      logicalReviewAttempt: 0,
      implementationReportDigest: brandArtifactDigest(
        `sha256:${"33".repeat(32)}`,
      ),
      treeRevision: "e".repeat(40),
      authorizationDigest: decodeAuthorizationDigest(
        `sha256:${"44".repeat(32)}`,
      ),
      renderAttempt: 0,
    };
    const evidenceA = brandEvidenceSetDigest(`sha256:${"55".repeat(32)}`);
    const evidenceB = brandEvidenceSetDigest(`sha256:${"66".repeat(32)}`);
    const keyA = reviewerActivityKey({ ...base, evidenceSetDigest: evidenceA });
    const keyA2 = reviewerActivityKey({ ...base, evidenceSetDigest: evidenceA });
    const keyB = reviewerActivityKey({ ...base, evidenceSetDigest: evidenceB });
    assert.equal(keyA, keyA2);
    assert.notEqual(keyA, keyB);
    assert.equal(keyA.includes(evidenceA), true);
  });
});
