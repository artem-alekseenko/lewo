import fs from "node:fs";
import path from "node:path";
import { CancelledFailure } from "@temporalio/activity";
import {
  settleAgentProcess,
  type AgentProcessResult,
} from "../executor/process.js";
import { failBoundary } from "../storage/errors.js";
import { ReviewerAttemptInterruptedError } from "./attempt-journal.js";
import type { ReviewerRuntimeConfig } from "./config.js";
import type { ReviewerProvider } from "./providers/index.js";
import { wrapProviderInvocationForSandbox } from "../runtime/provider-sandbox.js";
import { wrapCursorReviewerInvocation } from "../runtime/cursor-reviewer-sandbox.js";
import { summarizeClaudePrintResult } from "../runtime/model-invocation-resource-usage.js";

/**
 * Untrusted model/provider result. Must never carry trusted envelope fields.
 */
export interface ReviewerModelRawResult {
  reviewResultBytes: Uint8Array;
  spawned: boolean;
  processResult: AgentProcessResult;
}

export interface ReviewerModelRunInput {
  /**
   * Sealed reviewer view root (subject-index.json + subject-data/ + evidence/).
   * Never an executor worktree or raw ArtifactStore path.
   */
  reviewerViewAbsPath: string;
  instruction: string;
  outputDirAbs: string;
  cancellationSignal?: AbortSignal | undefined;
  onHeartbeat?: ((details: { phase: string }) => void) | undefined;
  /**
   * Fired immediately when a physical model process is created (or when a
   * fake model simulates physical spawn). Service uses this for claim retention.
   */
  onSpawned?: (() => void) | undefined;
}

/**
 * Production reviewer model runner: fresh process, read-only provider mode,
 * captures untrusted review JSON bytes only.
 */
export class ProcessReviewerModel {
  constructor(
    private readonly provider: ReviewerProvider,
    private readonly config: ReviewerRuntimeConfig,
    private readonly parentEnv: NodeJS.ProcessEnv,
    private readonly runProcess: typeof settleAgentProcess = settleAgentProcess,
  ) {}

  async run(input: ReviewerModelRunInput): Promise<ReviewerModelRawResult> {
    fs.mkdirSync(input.outputDirAbs, { recursive: true, mode: 0o700 });
    const outputLastMessagePath = path.join(
      input.outputDirAbs,
      "review-last-message.txt",
    );
    try {
      fs.unlinkSync(outputLastMessagePath);
    } catch {
      // ignore
    }

    const rawInvocation = this.provider.buildInvocation({
      snapshotAbsPath: input.reviewerViewAbsPath,
      instruction: input.instruction,
      config: this.config,
      parentEnv: this.parentEnv,
      outputLastMessagePath,
    });

    if (rawInvocation.cwd.includes(`${path.sep}workspaces${path.sep}`)) {
      failBoundary(
        "orchestration_invariant_failed",
        "reviewer provider cwd must not be an executor worktree path",
      );
    }
    if (rawInvocation.cwd.includes(`${path.sep}artifacts${path.sep}`)) {
      failBoundary(
        "orchestration_invariant_failed",
        "reviewer provider cwd must not be an ArtifactStore path",
      );
    }

    const rawProviderInvocation = {
      backend: rawInvocation.backend,
      executable: rawInvocation.executable,
      args: rawInvocation.args,
      cwd: rawInvocation.cwd,
      env: rawInvocation.env,
    };
    const invocation =
      rawInvocation.backend === "cursor"
        ? wrapCursorReviewerInvocation({
            invocation: rawProviderInvocation,
            reviewerViewAbsPath: input.reviewerViewAbsPath,
            outputDirAbs: input.outputDirAbs,
            providerStateRoot:
              this.config.capabilities.reviewerProviderStateRoot,
            parentEnv: this.parentEnv,
            ...(this.config.cursorCliProtocol ? { cliProtocol: this.config.cursorCliProtocol } : {}),
          })
        : wrapProviderInvocationForSandbox(rawProviderInvocation, {
            env: this.parentEnv,
            plan: {
              role: "reviewer",
              readWriteMounts: [{ hostPath: input.outputDirAbs }],
              readOnlyMounts: [
                { hostPath: input.reviewerViewAbsPath, readOnly: true },
                {
                  hostPath: this.config.capabilities.reviewerProviderStateRoot,
                  readOnly: true,
                },
              ],
            },
          });

    let spawned = false;
    const processResult = await this.runProcess({
      invocation,
      timeoutMs: this.config.processTimeoutMs,
      maxStdoutBytes: this.config.maxStdoutBytes,
      maxStderrBytes: this.config.maxStderrBytes,
      captureCursorReview: rawInvocation.backend === "cursor",
      onSpawned: () => {
        spawned = true;
        try {
          input.onSpawned?.();
        } catch {
          // ignore observational callback errors
        }
      },
      ...(input.cancellationSignal !== undefined
        ? { cancellationSignal: input.cancellationSignal }
        : {}),
      ...(input.onHeartbeat !== undefined
        ? { onHeartbeat: input.onHeartbeat }
        : {}),
    });

    let reviewResultBytes: Uint8Array = new Uint8Array();
    if (processResult.terminationReason === "exit" && processResult.exitCode === 0) {
      if (rawInvocation.backend === "cursor") {
        reviewResultBytes = processResult.cursorReviewMessage?.byteLength
          ? processResult.cursorReviewMessage
          : new TextEncoder().encode("Cursor stream has no final assistant message");
      } else if (rawInvocation.backend === "claude") {
        reviewResultBytes = extractClaudeReviewResultBytes(processResult.stdout);
      } else {
        reviewResultBytes = extractCodexReviewResultBytes(outputLastMessagePath, processResult.stdout.bytes);
      }
    }

    return {
      reviewResultBytes,
      spawned: spawned || processResult.spawned,
      processResult,
    };
  }
}

export type ControllableReviewerFailure =
  | "pre_spawn_fail"
  | "spawn_error"
  | "timeout"
  | "cancelled"
  | "nonzero"
  | "malformed"
  | "success";

/**
 * Test model with explicit physical-spawn accounting for claim regressions.
 */
export class ControllableReviewerModel {
  invocationCount = 0;
  physicalSpawnCount = 0;
  lastReviewerViewAbsPath: string | undefined;
  lastInstruction: string | undefined;
  failure: ControllableReviewerFailure = "success";
  private readonly bytes: Uint8Array;

  constructor(reviewResultText: string) {
    this.bytes = new TextEncoder().encode(reviewResultText);
  }

  async run(input: ReviewerModelRunInput): Promise<ReviewerModelRawResult> {
    this.invocationCount += 1;
    this.lastReviewerViewAbsPath = input.reviewerViewAbsPath;
    this.lastInstruction = input.instruction;

    if (input.reviewerViewAbsPath.includes(`${path.sep}workspaces${path.sep}`)) {
      failBoundary(
        "orchestration_invariant_failed",
        "controllable reviewer received executor worktree path",
      );
    }

    if (this.failure === "pre_spawn_fail") {
      failBoundary(
        "orchestration_invariant_failed",
        "controllable reviewer pre-spawn failure",
      );
    }
    if (this.failure === "spawn_error") {
      // No child created — do not signal onSpawned.
      return {
        reviewResultBytes: new Uint8Array(),
        spawned: false,
        processResult: failedProcessResult("spawn_error", false, null),
      };
    }

    this.physicalSpawnCount += 1;
    input.onSpawned?.();

    if (this.failure === "timeout") {
      return {
        reviewResultBytes: new Uint8Array(),
        spawned: true,
        processResult: failedProcessResult("timeout", true, null),
      };
    }
    if (this.failure === "cancelled") {
      return {
        reviewResultBytes: new Uint8Array(),
        spawned: true,
        processResult: failedProcessResult("cancelled", true, null),
      };
    }
    if (this.failure === "nonzero") {
      return {
        reviewResultBytes: new Uint8Array(),
        spawned: true,
        processResult: failedProcessResult("exit", true, 1),
      };
    }
    if (this.failure === "malformed") {
      return {
        reviewResultBytes: new Uint8Array(),
        spawned: true,
        processResult: failedProcessResult("exit", true, 0),
      };
    }

    return {
      reviewResultBytes: this.bytes,
      spawned: true,
      processResult: {
        exitCode: 0,
        signal: null,
        stdout: {
          bytes: this.bytes,
          truncated: false,
          capturedByteLength: this.bytes.byteLength,
          observedByteLength: this.bytes.byteLength,
        },
        stderr: {
          bytes: new Uint8Array(),
          truncated: false,
          capturedByteLength: 0,
          observedByteLength: 0,
        },
        terminationReason: "exit",
        spawned: true,
      },
    };
  }
}

/**
 * Test/fake model: returns fixed bytes and counts invocations.
 * Cannot supply trusted envelope metadata.
 */
export class FakeReviewerModel {
  invocationCount = 0;
  physicalSpawnCount = 0;
  lastSnapshotAbsPath: string | undefined;
  lastReviewerViewAbsPath: string | undefined;
  lastInstruction: string | undefined;
  private readonly bytes: Uint8Array;

  constructor(reviewResultText: string) {
    this.bytes = new TextEncoder().encode(reviewResultText);
  }

  async run(input: ReviewerModelRunInput): Promise<ReviewerModelRawResult> {
    this.invocationCount += 1;
    this.physicalSpawnCount += 1;
    this.lastReviewerViewAbsPath = input.reviewerViewAbsPath;
    // Backward-compatible alias: view root is what providers receive as cwd.
    this.lastSnapshotAbsPath = input.reviewerViewAbsPath;
    this.lastInstruction = input.instruction;
    if (input.reviewerViewAbsPath.includes(`${path.sep}workspaces${path.sep}`)) {
      failBoundary(
        "orchestration_invariant_failed",
        "fake reviewer received executor worktree path",
      );
    }
    if (input.reviewerViewAbsPath.includes(`${path.sep}artifacts${path.sep}`)) {
      failBoundary(
        "orchestration_invariant_failed",
        "fake reviewer received ArtifactStore path",
      );
    }
    input.onSpawned?.();
    return {
      reviewResultBytes: this.bytes,
      spawned: true,
      processResult: {
        exitCode: 0,
        signal: null,
        stdout: {
          bytes: this.bytes,
          truncated: false,
          capturedByteLength: this.bytes.byteLength,
          observedByteLength: this.bytes.byteLength,
        },
        stderr: {
          bytes: new Uint8Array(),
          truncated: false,
          capturedByteLength: 0,
          observedByteLength: 0,
        },
        terminationReason: "exit",
        spawned: true,
      },
    };
  }
}

export type ReviewerModel = {
  run(input: ReviewerModelRunInput): Promise<ReviewerModelRawResult>;
};

/**
 * The Claude review is the `result` string of a complete, successful JSON
 * terminal object. Anything else yields a fixed non-review message that the
 * review decoder rejects.
 */
export function extractClaudeReviewResultBytes(
  stdout: AgentProcessResult["stdout"],
): Uint8Array {
  const message = stdout.truncated
    ? null
    : summarizeClaudePrintResult(stdout.bytes)?.finalMessage ?? null;
  return new TextEncoder().encode(
    message !== null && message.length > 0
      ? message
      : "Claude result has no final assistant message",
  );
}

function extractCodexReviewResultBytes(outputLastMessagePath: string, stdout: Uint8Array): Uint8Array {
  try {
    const text = fs.readFileSync(outputLastMessagePath);
    if (text.byteLength > 0) return new Uint8Array(text);
  } catch {
    // Fall through to stdout.
  }
  const lines = new TextDecoder().decode(stdout).split("\n").reverse();
  for (const line of lines) {
    try {
      const event = JSON.parse(line);
      if (event?.type === "item.completed" && event.item?.type === "agent_message" &&
          typeof event.item.text === "string") {
        return new TextEncoder().encode(event.item.text);
      }
    } catch {
      // A bounded capture may end in a partial event.
    }
  }
  return stdout;
}

function failedProcessResult(
  terminationReason: AgentProcessResult["terminationReason"],
  spawned: boolean,
  exitCode: number | null,
): AgentProcessResult {
  return {
    exitCode,
    signal: null,
    stdout: {
      bytes: new Uint8Array(),
      truncated: false,
      capturedByteLength: 0,
      observedByteLength: 0,
    },
    stderr: {
      bytes: new Uint8Array(),
      truncated: false,
      capturedByteLength: 0,
      observedByteLength: 0,
    },
    terminationReason,
    spawned,
  };
}

/**
 * Map a reviewer process settlement to its typed orchestration outcome.
 * Callers MUST persist provenance first.
 */
export function classifyReviewerProcessSettlement(
  result: AgentProcessResult,
): void {
  if (result.terminationReason === "spawn_error") {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer provider process failed to spawn",
    );
  }
  if (result.terminationReason === "timeout") {
    throw new ReviewerAttemptInterruptedError("reviewer provider process timed out");
  }
  if (result.terminationReason === "cancelled") {
    throw new CancelledFailure("reviewer activity cancelled");
  }
  if (result.exitCode !== 0) {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer provider process exited non-zero",
    );
  }
}
