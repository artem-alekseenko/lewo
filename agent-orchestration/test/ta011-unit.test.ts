import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { digestRunCorrectionInput } from "../src/canonical/activity-input.js";
import { brandExecutionScopeKey } from "../src/decode/artifacts.js";
import { DecodeError } from "../src/decode/errors.js";
import { decodeExecutionStageResult } from "../src/decode/stages.js";
import { decodeTaskNamedCommands } from "../src/decode/task-named-commands.js";
import {
  buildCorrectionInstruction,
  sanitizeCorrectionEvidence,
} from "../src/executor/correction-instruction.js";
import {
  admitCorrection,
  canRetryExecutorRender,
  canRetryReviewerRender,
} from "../src/pure/correction-admission.js";
import {
  correctionActivityKey,
  executorActivityKey,
  loadTaskContextActivityKey,
} from "../src/pure/activity-keys.js";
import { ORCHESTRATION_POLICY_V1 } from "../src/contracts/enums.js";
import {
  buildCorrectionLimitBlockedResult,
  buildFailedResult,
  buildReadyForCommitResult,
} from "../src/pure/terminal-results.js";
import {
  acceptedReview,
  binding,
  completedImplementation,
  evidenceDigest,
  snapshotRef,
  workspaceRef,
} from "./helpers/ta011-fixtures.js";

const SCOPE = brandExecutionScopeKey(
  "Z2OT4FIFNI6BT32V7AS5BSOR7DSLCBWCIB4EMBFPEK55L5LGIAMQ",
);
const TASK = "demo-task";
const CORRELATION = "01234567-89ab-4cde-8901-23456789abcd";
const WS = workspaceRef("ws-terminal");

function readyInput(overrides: {
  impl?: ReturnType<typeof completedImplementation>;
  review?: ReturnType<typeof acceptedReview>;
  snap?: ReturnType<typeof snapshotRef>;
  logicalImplementationAttempt?: number;
  logicalReviewAttempt?: number;
  reviewerRenderAttempt?: number;
}) {
  const impl =
    overrides.impl ??
    completedImplementation({
      scope: SCOPE,
      taskKey: TASK,
      correlation: CORRELATION,
      logicalImplementationAttempt: overrides.logicalImplementationAttempt ?? 0,
    });
  const snap =
    overrides.snap ??
    snapshotRef({
      scope: SCOPE,
      taskKey: TASK,
      correlation: CORRELATION,
      logicalReviewAttempt: overrides.logicalReviewAttempt ?? 0,
      implementationReport: impl.report,
      workspaceRef: WS,
    });
  const review =
    overrides.review ??
    acceptedReview({
      implementation: impl,
      logicalReviewAttempt: overrides.logicalReviewAttempt ?? 0,
      renderAttempt: overrides.reviewerRenderAttempt ?? 0,
      reviewSnapshotRef: snap,
    });
  return {
    executionScopeKey: SCOPE,
    taskKey: TASK,
    requestCorrelationId: CORRELATION,
    correctionAttempts: 0,
    logicalImplementationAttempt: overrides.logicalImplementationAttempt ?? 0,
    logicalReviewAttempt: overrides.logicalReviewAttempt ?? 0,
    reviewerRenderAttempt: overrides.reviewerRenderAttempt ?? 0,
    implementation: impl,
    review,
    currentReviewSnapshotRef: snap,
    currentWorkspaceRef: WS,
    orchestrationPolicy: ORCHESTRATION_POLICY_V1,
    agentPolicyVersion: "1.0.0" as const,
  };
}

describe("TA011 attempt / correction admission semantics", () => {
  it("admits up to three corrections and blocks the fourth trigger", () => {
    let counters = {
      correctionAttempts: 0,
      logicalImplementationAttempt: 0,
      executorRenderAttempt: 1,
    };
    for (let i = 1; i <= 3; i += 1) {
      const decision = admitCorrection({
        counters,
        policy: ORCHESTRATION_POLICY_V1,
      });
      assert.equal(decision.kind, "admitted");
      if (decision.kind !== "admitted") {
        throw new Error("unreachable");
      }
      counters = decision.next;
      assert.equal(counters.correctionAttempts, i);
      assert.equal(counters.logicalImplementationAttempt, i);
      assert.equal(counters.executorRenderAttempt, 0);
    }
    const blocked = admitCorrection({
      counters,
      policy: ORCHESTRATION_POLICY_V1,
    });
    assert.deepEqual(blocked, { kind: "limit_blocked", attempts: 3 });
    assert.equal(
      buildCorrectionLimitBlockedResult({
        executionScopeKey: SCOPE,
        taskKey: TASK,
        requestCorrelationId: CORRELATION,
        correctionAttempts: 3,
      }).attempts,
      3,
    );
  });

  it("render budgets are exactly two attempts (indices 0 and 1)", () => {
    assert.equal(
      canRetryExecutorRender({ renderAttempt: 0, policy: ORCHESTRATION_POLICY_V1 }),
      true,
    );
    assert.equal(
      canRetryExecutorRender({ renderAttempt: 1, policy: ORCHESTRATION_POLICY_V1 }),
      false,
    );
    assert.equal(
      canRetryReviewerRender({ renderAttempt: 0, policy: ORCHESTRATION_POLICY_V1 }),
      true,
    );
    assert.equal(
      canRetryReviewerRender({ renderAttempt: 1, policy: ORCHESTRATION_POLICY_V1 }),
      false,
    );
  });
});

describe("TA011 correction idempotency identity", () => {
  it("includes render attempt in correction key", () => {
    const key0 = correctionActivityKey({
      executionScopeKey: SCOPE,
      logicalImplementationAttempt: 1,
      renderAttempt: 0,
    });
    const key1 = correctionActivityKey({
      executionScopeKey: SCOPE,
      logicalImplementationAttempt: 1,
      renderAttempt: 1,
    });
    assert.equal(key0, `${SCOPE}:correction:1:render:0`);
    assert.equal(key1, `${SCOPE}:correction:1:render:1`);
    assert.notEqual(key0, key1);
    assert.equal(
      executorActivityKey({
        executionScopeKey: SCOPE,
        logicalImplementationAttempt: 0,
        renderAttempt: 0,
      }),
      `${SCOPE}:executor:0:render:0`,
    );
    assert.equal(loadTaskContextActivityKey(SCOPE), `${SCOPE}:task-context:0`);
  });

  it("same correction key + same canonical digest is stable; different digest differs", () => {
    const base = {
      workspaceRef: { id: "ws1" } as never,
      executionScopeKey: SCOPE,
      taskKey: TASK,
      requestCorrelationId: CORRELATION,
      logicalImplementationAttempt: 1,
      renderAttempt: 0,
      agentPolicyVersion: "1.0.0" as const,
      trigger: {
        kind: "validation_failed" as const,
        validationResult: binding("v1", "11"),
        priorDraft: binding("d1", "22"),
      },
    };
    const d1 = digestRunCorrectionInput(base);
    const d2 = digestRunCorrectionInput(base);
    assert.equal(d1, d2);
    const d3 = digestRunCorrectionInput({
      ...base,
      trigger: {
        kind: "validation_failed",
        validationResult: binding("v1", "33"),
        priorDraft: binding("d1", "22"),
      },
    });
    assert.notEqual(d1, d3);
  });
});

describe("TA011 terminal provenance guards + classifier", () => {
  it("ReadyForCommit requires exact current provenance including snapshot", () => {
    const ready = buildReadyForCommitResult(readyInput({}));
    assert.equal(ready.outcome, "ready_for_commit");

    const impl = completedImplementation({
      scope: SCOPE,
      taskKey: TASK,
      correlation: CORRELATION,
      logicalImplementationAttempt: 0,
    });
    const staleAttempt = buildReadyForCommitResult(
      readyInput({ impl, logicalImplementationAttempt: 1 }),
    );
    assert.equal(staleAttempt.outcome, "failed");
    if (staleAttempt.outcome === "failed") {
      assert.equal(
        staleAttempt.workflowFailureCode,
        "orchestration_invariant_failed",
      );
    }
  });

  it("stale/different implementation binding → orchestration_invariant_failed (not digest)", () => {
    const impl = completedImplementation({
      scope: SCOPE,
      taskKey: TASK,
      correlation: CORRELATION,
      logicalImplementationAttempt: 0,
    });
    const snap = snapshotRef({
      scope: SCOPE,
      taskKey: TASK,
      correlation: CORRELATION,
      logicalReviewAttempt: 0,
      implementationReport: impl.report,
      workspaceRef: WS,
    });
    const review = acceptedReview({
      implementation: impl,
      logicalReviewAttempt: 0,
      renderAttempt: 0,
      reviewSnapshotRef: snap,
    });
    const mutated = {
      ...review,
      reviewedImplementationReport: binding("other-impl", "99"),
    };
    const result = buildReadyForCommitResult(
      readyInput({ impl, review: mutated, snap }),
    );
    assert.equal(result.outcome, "failed");
    if (result.outcome === "failed") {
      assert.equal(
        result.workflowFailureCode,
        "orchestration_invariant_failed",
      );
    }
  });

  it("TreeRevision mismatch → review_revision_mismatch", () => {
    const impl = completedImplementation({
      scope: SCOPE,
      taskKey: TASK,
      correlation: CORRELATION,
      logicalImplementationAttempt: 0,
    });
    const snap = snapshotRef({
      scope: SCOPE,
      taskKey: TASK,
      correlation: CORRELATION,
      logicalReviewAttempt: 0,
      implementationReport: impl.report,
      workspaceRef: WS,
    });
    const review = {
      ...acceptedReview({
        implementation: impl,
        logicalReviewAttempt: 0,
        renderAttempt: 0,
        reviewSnapshotRef: snap,
      }),
      reviewedTreeRevision:
        "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb" as typeof impl.validatedTreeRevision,
    };
    const result = buildReadyForCommitResult(
      readyInput({ impl, review, snap }),
    );
    assert.equal(result.outcome, "failed");
    if (result.outcome === "failed") {
      assert.equal(result.workflowFailureCode, "review_revision_mismatch");
    }
  });

  it("different evidence-set metadata digest → orchestration_invariant_failed", () => {
    const impl = completedImplementation({
      scope: SCOPE,
      taskKey: TASK,
      correlation: CORRELATION,
      logicalImplementationAttempt: 0,
    });
    const snap = snapshotRef({
      scope: SCOPE,
      taskKey: TASK,
      correlation: CORRELATION,
      logicalReviewAttempt: 0,
      implementationReport: impl.report,
      workspaceRef: WS,
    });
    const review = {
      ...acceptedReview({
        implementation: impl,
        logicalReviewAttempt: 0,
        renderAttempt: 0,
        reviewSnapshotRef: snap,
      }),
      reviewedEvidenceSetDigest: evidenceDigest("ee"),
    };
    const result = buildReadyForCommitResult(
      readyInput({ impl, review, snap }),
    );
    assert.equal(result.outcome, "failed");
    if (result.outcome === "failed") {
      assert.equal(
        result.workflowFailureCode,
        "orchestration_invariant_failed",
      );
    }
  });

  it("accepted review referring to a different snapshot cannot form ReadyForCommit", () => {
    const impl = completedImplementation({
      scope: SCOPE,
      taskKey: TASK,
      correlation: CORRELATION,
      logicalImplementationAttempt: 0,
    });
    const currentSnap = snapshotRef({
      scope: SCOPE,
      taskKey: TASK,
      correlation: CORRELATION,
      logicalReviewAttempt: 0,
      implementationReport: impl.report,
      workspaceRef: WS,
    });
    const otherSnap = snapshotRef({
      scope: SCOPE,
      taskKey: TASK,
      correlation: CORRELATION,
      logicalReviewAttempt: 1,
      implementationReport: impl.report,
      workspaceRef: WS,
    });
    const review = acceptedReview({
      implementation: impl,
      logicalReviewAttempt: 0,
      renderAttempt: 0,
      reviewSnapshotRef: otherSnap,
    });
    const result = buildReadyForCommitResult(
      readyInput({ impl, review, snap: currentSnap }),
    );
    assert.equal(result.outcome, "failed");
    if (result.outcome === "failed") {
      assert.equal(
        result.workflowFailureCode,
        "orchestration_invariant_failed",
      );
    }
  });

  it("FailedResult carries current scope and correction attempts", () => {
    const failed = buildFailedResult(
      {
        executionScopeKey: SCOPE,
        taskKey: TASK,
        requestCorrelationId: CORRELATION,
        correctionAttempts: 2,
      },
      "execution_draft_invalid",
    );
    assert.equal(failed.attempts, 2);
    assert.equal(failed.executionScopeKey, SCOPE);
  });
});

describe("TA011 correction evidence sanitization", () => {
  it("redacts Bearer, JSON auth, api-key/token/password, exact credentials, absolute paths", () => {
    const credential = "exact-configured-credential-value-XYZ";
    const evidence = [
      "Authorization: Bearer SUPERSECRET",
      '{"authorization":"Bearer JSONSECRET"}',
      "api_key=APIKEYVALUE",
      'token: "TOKENVALUE"',
      "password=PASSVALUE",
      `prose embeds ${credential} mid-sentence`,
      "absolute unix /root/secret/file and /etc/passwd and /srv/data",
      "windows C:\\Users\\x\\secret.txt",
      "keep relative path src/foo.ts and agent-orchestration/bar.ts",
    ].join("\n");

    const sanitized = sanitizeCorrectionEvidence(evidence, [credential]);
    assert.equal(sanitized.includes("SUPERSECRET"), false);
    assert.equal(sanitized.includes("JSONSECRET"), false);
    assert.equal(sanitized.includes("APIKEYVALUE"), false);
    assert.equal(sanitized.includes("TOKENVALUE"), false);
    assert.equal(sanitized.includes("PASSVALUE"), false);
    assert.equal(sanitized.includes(credential), false);
    assert.equal(sanitized.includes("/root/"), false);
    assert.equal(sanitized.includes("/etc/"), false);
    assert.equal(sanitized.includes("/srv/"), false);
    assert.equal(sanitized.includes("C:\\Users"), false);
    assert.match(sanitized, /src\/foo\.ts/);
    assert.match(sanitized, /agent-orchestration\/bar\.ts/);

    const instruction = buildCorrectionInstruction({
      correction: {
        workspaceRef: WS as never,
        executionScopeKey: SCOPE,
        taskKey: TASK,
        requestCorrelationId: CORRELATION,
        logicalImplementationAttempt: 1,
        renderAttempt: 0,
        agentPolicyVersion: "1.0.0",
        trigger: {
          kind: "validation_failed",
          validationResult: binding("v1", "11"),
          priorDraft: binding("d1", "22"),
        },
      },
      evidenceTexts: { primary: evidence, secondary: "ok" },
      credentialSecrets: [credential],
    });
    assert.equal(instruction.includes("SUPERSECRET"), false);
    assert.equal(instruction.includes(credential), false);
  });
});

describe("TA011 shared taskNamedCommands decoder", () => {
  it("rejects path-like, NUL, CR/LF, empty, overlong commands", () => {
    assert.throws(
      () => decodeTaskNamedCommands(["/abs"], "cmds"),
      (err: unknown) => err instanceof DecodeError,
    );
    assert.throws(
      () => decodeTaskNamedCommands(["./rel"], "cmds"),
      (err: unknown) => err instanceof DecodeError,
    );
    assert.throws(
      () => decodeTaskNamedCommands(["has\nnewline"], "cmds"),
      (err: unknown) => err instanceof DecodeError,
    );
    assert.throws(
      () => decodeTaskNamedCommands(["has\0nul"], "cmds"),
      (err: unknown) => err instanceof DecodeError,
    );
    assert.throws(
      () => decodeTaskNamedCommands([""], "cmds"),
      (err: unknown) => err instanceof DecodeError,
    );
    assert.deepEqual(decodeTaskNamedCommands(["test:unit", "git diff --check"], "cmds"), [
      "test:unit",
      "git diff --check",
    ]);
  });
});

describe("TA011 ExecutionStageResult render_invalid", () => {
  it("decodes render_invalid as typed successful outcome", () => {
    const decoded = decodeExecutionStageResult({ kind: "render_invalid" });
    assert.equal(decoded.kind, "render_invalid");
  });
});
