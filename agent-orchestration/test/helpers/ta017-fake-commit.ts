/**
 * Controllable fake CommitTask Activity for TA017 DevelopmentRun integration.
 * Advances a tracked baseRevision chain so executionBaseRevision causal checks pass.
 */

import type { CommitAcceptedRevisionInput } from "../../src/contracts/commit.js";
import type {
  CommitFailedResult,
  CommitTaskResult,
  CommittedResult,
} from "../../src/contracts/commit.js";
import type { TreeRevision } from "../../src/contracts/identifiers.js";
import { decodeCommitAcceptedRevisionInput } from "../../src/decode/commit.js";
import { deriveExecutionScopeKey } from "../../src/pure/execution-scope.js";

export type Ta017CommitScenario =
  | "happy"
  | "failed"
  | "failed_required_only"
  | "failed_all_optional"
  | "failed_source_workflow_mismatch"
  | "failed_source_run_mismatch"
  | "failed_task_key_mismatch"
  | "failed_correlation_mismatch"
  | "failed_scope_mismatch"
  | "malformed"
  | "pause_once"
  | "source_workflow_mismatch"
  | "source_run_mismatch"
  | "task_key_mismatch"
  | "correlation_mismatch"
  | "scope_mismatch"
  | "accepted_revision_mismatch"
  | "base_revision_mismatch";

export interface Ta017FakeCommitControl {
  waitUntilPaused: () => Promise<void>;
  releasePause: () => void;
  /** Most recently produced commitRevision (happy path). */
  lastCommitRevision: () => string | null;
  /** Current expected base for the next commit. */
  currentBaseRevision: () => string;
  /** Reset chain base (required between independent campaigns). */
  resetBaseRevision: (revision: string) => void;
}

function makeCommitSha(seq: number): TreeRevision {
  const hex = seq.toString(16).padStart(39, "0");
  return (`c${hex}`).slice(0, 40) as TreeRevision;
}

function createDeferred() {
  let resolve!: () => void;
  const promise = new Promise<void>((r) => {
    resolve = r;
  });
  return { promise, resolve };
}

export function createTa017FakeCommitActivities(input: {
  initialBaseRevision: string;
  scenario?: Ta017CommitScenario;
  /** Pause once on entry regardless of scenario (for cancel-during-commit tests). */
  pauseOnce?: boolean;
}): {
  activities: {
    commitAcceptedRevision: (raw: unknown) => Promise<CommitTaskResult>;
  };
  control: Ta017FakeCommitControl;
  counters: { commits: number; failures: number };
} {
  const scenario = input.scenario ?? "happy";
  let nextBase = input.initialBaseRevision;
  let seq = 0;
  let lastCommit: string | null = null;
  const counters = { commits: 0, failures: 0 };

  let pauseReached = createDeferred();
  let pauseRelease = createDeferred();
  let pauseArmed = input.pauseOnce === true || scenario === "pause_once";

  const control: Ta017FakeCommitControl = {
    waitUntilPaused: () => pauseReached.promise,
    releasePause: () => {
      pauseRelease.resolve();
    },
    lastCommitRevision: () => lastCommit,
    currentBaseRevision: () => nextBase,
    resetBaseRevision: (revision: string) => {
      nextBase = revision;
    },
  };

  async function commitAcceptedRevision(raw: unknown): Promise<CommitTaskResult> {
    if (pauseArmed) {
      pauseArmed = false;
      pauseReached.resolve();
      await pauseRelease.promise;
    }

    if (scenario === "malformed") {
      counters.failures += 1;
      // Deliberately not a valid CommitTaskResult — the Temporal wire payload
      // is what matters for the "malformed" scenario, not the static type.
      return { outcome: "committed", notValid: true } as unknown as CommitTaskResult;
    }

    let decoded: CommitAcceptedRevisionInput;
    try {
      decoded = decodeCommitAcceptedRevisionInput(raw);
    } catch {
      counters.failures += 1;
      throw new Error("commitAcceptedRevision decode failed");
    }

    const ready = decoded.readyForCommit;

    const failedBase: CommitFailedResult = {
      outcome: "failed",
      commitFailureCode: "commit_failed_technical",
      sourceWorkflowId: decoded.sourceWorkflowId,
      sourceFirstExecutionRunId: decoded.sourceFirstExecutionRunId,
    };

    if (scenario === "failed" || scenario === "failed_all_optional") {
      counters.failures += 1;
      return {
        ...failedBase,
        taskKey: ready.taskKey,
        requestCorrelationId: ready.requestCorrelationId,
        executionScopeKey: ready.executionScopeKey,
      } satisfies CommitTaskResult;
    }

    if (scenario === "failed_required_only") {
      counters.failures += 1;
      return failedBase;
    }

    if (scenario === "failed_source_workflow_mismatch") {
      counters.failures += 1;
      return {
        ...failedBase,
        sourceWorkflowId: "lewo:v1:foreign:t001",
      };
    }

    if (scenario === "failed_source_run_mismatch") {
      counters.failures += 1;
      return {
        ...failedBase,
        sourceFirstExecutionRunId: "ffffffff-ffff-4fff-8fff-ffffffffffff",
      };
    }

    if (scenario === "failed_task_key_mismatch") {
      counters.failures += 1;
      return {
        ...failedBase,
        taskKey: "t999",
      };
    }

    if (scenario === "failed_correlation_mismatch") {
      counters.failures += 1;
      return {
        ...failedBase,
        requestCorrelationId: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
      };
    }

    if (scenario === "failed_scope_mismatch") {
      counters.failures += 1;
      return {
        ...failedBase,
        executionScopeKey: deriveExecutionScopeKey({
          namespace: "foreign-namespace",
          workflowId: "lewo:v1:foreign:t001",
          requestCorrelationId: "00000000-0000-4000-8000-000000000000",
        }),
      };
    }

    // Happy / committed mismatch scenarios (and pause_once → happy after release).
    seq += 1;
    const baseRevision = nextBase;
    const commitRevision = makeCommitSha(seq);

    const committed: CommittedResult = {
      outcome: "committed",
      sourceWorkflowId: decoded.sourceWorkflowId,
      sourceFirstExecutionRunId: decoded.sourceFirstExecutionRunId,
      executionScopeKey: ready.executionScopeKey,
      taskKey: ready.taskKey,
      requestCorrelationId: ready.requestCorrelationId,
      acceptedRevision: ready.acceptedRevision,
      baseRevision,
      commitRevision,
      targetRef: "refs/heads/main",
      implementationReport: ready.implementation.report,
      review: ready.review.review,
      reviewedSnapshotId: ready.review.reviewedSnapshotId,
      reviewedSnapshotAuthorizationDigest:
        ready.review.reviewedSnapshotAuthorizationDigest,
      disposition: "created",
    };

    let result: CommitTaskResult = committed;
    switch (scenario) {
      case "source_workflow_mismatch":
        result = { ...committed, sourceWorkflowId: "lewo:v1:foreign:t001" };
        break;
      case "source_run_mismatch":
        result = {
          ...committed,
          sourceFirstExecutionRunId: "ffffffff-ffff-4fff-8fff-ffffffffffff",
        };
        break;
      case "task_key_mismatch":
        result = { ...committed, taskKey: "t999" };
        break;
      case "correlation_mismatch":
        result = {
          ...committed,
          requestCorrelationId: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
        };
        break;
      case "scope_mismatch":
        result = {
          ...committed,
          executionScopeKey: deriveExecutionScopeKey({
            namespace: "foreign-namespace",
            workflowId: "lewo:v1:foreign:t001",
            requestCorrelationId: "00000000-0000-4000-8000-000000000000",
          }),
        };
        break;
      case "accepted_revision_mismatch":
        result = {
          ...committed,
          acceptedRevision: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
        };
        break;
      case "base_revision_mismatch":
        result = {
          ...committed,
          baseRevision: "dddddddddddddddddddddddddddddddddddddddd",
        };
        break;
      default:
        break;
    }

    counters.commits += 1;
    lastCommit = commitRevision;
    nextBase = commitRevision;
    return result;
  }

  return {
    activities: { commitAcceptedRevision },
    control,
    counters,
  };
}
