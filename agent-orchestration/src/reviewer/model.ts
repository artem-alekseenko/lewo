import fs from "node:fs";
import path from "node:path";
import { CancelledFailure } from "@temporalio/activity";
import {
  isExecutorProcessTimeoutError,
  runAgentProcess,
  type AgentProcessResult,
} from "../executor/process.js";
import { failBoundary } from "../storage/errors.js";
import type { ReviewerRuntimeConfig } from "./config.js";
import type { ReviewerProvider } from "./providers/index.js";
import { wrapProviderInvocationForSandbox } from "../runtime/provider-sandbox.js";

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
   * Sealed reviewer view root (subject/ + evidence/). Never an executor
   * worktree or raw ArtifactStore path.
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
    private readonly runProcess: typeof runAgentProcess = runAgentProcess,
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

    const invocation = wrapProviderInvocationForSandbox(
      {
        backend: rawInvocation.backend,
        executable: rawInvocation.executable,
        args: rawInvocation.args,
        cwd: rawInvocation.cwd,
        env: rawInvocation.env,
      },
      {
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
      },
    );

    let spawned = false;
    let processResult: AgentProcessResult;
    try {
      processResult = await this.runProcess({
        invocation,
        timeoutMs: this.config.processTimeoutMs,
        maxStdoutBytes: this.config.maxStdoutBytes,
        maxStderrBytes: this.config.maxStderrBytes,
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
    } catch (error) {
      if (isExecutorProcessTimeoutError(error)) {
        failBoundary(
          "orchestration_invariant_failed",
          "reviewer provider process timed out",
        );
      }
      if (error instanceof CancelledFailure) {
        throw error;
      }
      throw error;
    }

    if (processResult.terminationReason === "spawn_error") {
      failBoundary(
        "orchestration_invariant_failed",
        "reviewer provider process failed to spawn",
      );
    }
    if (processResult.terminationReason === "timeout") {
      failBoundary(
        "orchestration_invariant_failed",
        "reviewer provider process timed out",
      );
    }
    if (processResult.terminationReason === "cancelled") {
      failBoundary(
        "orchestration_invariant_failed",
        "reviewer provider process cancelled",
      );
    }
    if (processResult.exitCode !== 0) {
      failBoundary(
        "orchestration_invariant_failed",
        "reviewer provider process exited non-zero",
      );
    }

    const reviewResultBytes = extractReviewResultBytes({
      backend: rawInvocation.backend,
      outputLastMessagePath,
      stdout: processResult.stdout.bytes,
    });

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
      failBoundary(
        "orchestration_invariant_failed",
        "reviewer provider process failed to spawn",
      );
    }

    this.physicalSpawnCount += 1;
    input.onSpawned?.();

    if (this.failure === "timeout") {
      failBoundary(
        "orchestration_invariant_failed",
        "reviewer provider process timed out",
      );
    }
    if (this.failure === "cancelled") {
      throw new CancelledFailure("reviewer activity cancelled");
    }
    if (this.failure === "nonzero") {
      failBoundary(
        "orchestration_invariant_failed",
        "reviewer provider process exited non-zero",
      );
    }
    if (this.failure === "malformed") {
      failBoundary(
        "orchestration_invariant_failed",
        "reviewer model produced empty review result",
      );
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

function extractReviewResultBytes(input: {
  backend: "codex" | "cursor";
  outputLastMessagePath: string;
  stdout: Uint8Array;
}): Uint8Array {
  if (input.backend === "codex") {
    try {
      const text = fs.readFileSync(input.outputLastMessagePath);
      if (text.byteLength > 0) {
        return new Uint8Array(text);
      }
    } catch {
      // fall through to stdout
    }
  }
  if (input.stdout.byteLength === 0) {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer model produced empty review result",
    );
  }
  return input.stdout;
}
