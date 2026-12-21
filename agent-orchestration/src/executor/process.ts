import { spawn, type ChildProcessByStdio } from "node:child_process";
import type { Readable } from "node:stream";
import { CancelledFailure } from "@temporalio/activity";
import type { ProviderInvocation } from "./providers/types.js";
import { failBoundary } from "../storage/errors.js";
import { collectCodexTurnUsage, collectCursorReviewOutput, readClaudeTokenUsage, readCursorTokenUsage, type ProviderTokenUsage } from "../runtime/model-invocation-resource-usage.js";

export type ProcessTerminationReason =
  | "exit"
  | "timeout"
  | "cancelled"
  | "spawn_error";

export interface BoundedStreamCapture {
  bytes: Uint8Array;
  truncated: boolean;
  capturedByteLength: number;
  observedByteLength: number;
}

export interface AgentProcessResult {
  exitCode: number | null;
  signal: NodeJS.Signals | null;
  stdout: BoundedStreamCapture;
  stderr: BoundedStreamCapture;
  terminationReason: ProcessTerminationReason;
  /**
   * True only after the ChildProcess `spawn` event (OS accepted the child).
   * Async ENOENT/`error` before `spawn` leaves this false.
   */
  spawned: boolean;
  tokenUsage?: ProviderTokenUsage;
  cursorReviewMessage?: Uint8Array;
}

export interface RunAgentProcessOptions {
  invocation: ProviderInvocation;
  timeoutMs: number;
  maxStdoutBytes: number;
  maxStderrBytes: number;
  captureCursorReview?: boolean;
  cancellationSignal?: AbortSignal | undefined;
  /** Called periodically so Temporal can deliver cancellation. */
  onHeartbeat?: ((details: { phase: string }) => void) | undefined;
  heartbeatIntervalMs?: number | undefined;
  /**
   * Fired exactly once from the ChildProcess `spawn` event — not from the
   * synchronous return of `spawn()`. Async ENOENT never fires this.
   */
  onSpawned?: (() => void) | undefined;
}

/** Grace period between SIGTERM and SIGKILL for the owned process group. */
const PROCESS_GROUP_TERM_GRACE_MS = 2_000;
/** Bounded wait after SIGKILL for the owned process group to disappear. */
const PROCESS_GROUP_KILL_DEADLINE_MS = 5_000;
const PROCESS_GROUP_KILL_POLL_MS = 50;

/**
 * Spawn exactly one coding-agent child with argv array (no shell).
 * Returns structured settlement for every physical launch attempt, including
 * timeout, cancellation, and spawn_error. Does not throw those outcomes away
 * before callers can persist invocation provenance.
 *
 * `spawn_error` with `spawned: false` means the OS never accepted a child
 * (sync spawn throw or async error before the `spawn` event). The provider
 * launch was still attempted; callers may persist failed provenance.
 */
export async function settleAgentProcess(
  options: RunAgentProcessOptions,
): Promise<AgentProcessResult> {
  if (
    options.invocation.args.some(
      (arg) => typeof arg !== "string" || arg.includes("\0"),
    )
  ) {
    failBoundary(
      "orchestration_invariant_failed",
      "provider invocation args are invalid",
    );
  }

  let child: ChildProcessByStdio<null, Readable, Readable>;
  try {
    child = spawn(options.invocation.executable, [...options.invocation.args], {
      cwd: options.invocation.cwd,
      env: options.invocation.env,
      stdio: ["ignore", "pipe", "pipe"],
      // Own process group so we can terminate owned descendants.
      detached: true,
      shell: false,
    });
  } catch {
    return {
      exitCode: null,
      signal: null,
      stdout: emptyCapture(),
      stderr: emptyCapture(),
      terminationReason: "spawn_error",
      spawned: false,
    };
  }

  let physicalSpawnOccurred = false;
  let onSpawnedFired = false;
  const markSpawned = (): void => {
    if (onSpawnedFired) {
      return;
    }
    onSpawnedFired = true;
    physicalSpawnOccurred = true;
    try {
      options.onSpawned?.();
    } catch {
      // Observational callback must not suppress process ownership.
    }
  };

  const stdout = createBoundedCollector(options.maxStdoutBytes);
  const stderr = createBoundedCollector(options.maxStderrBytes);
  const usage = options.invocation.backend === "codex" ? collectCodexTurnUsage() : undefined;
  const cursorReview = options.captureCursorReview
    ? collectCursorReviewOutput(options.maxStdoutBytes)
    : undefined;
  child.stdout.on("data", (chunk: Buffer) => {
    stdout.push(chunk);
    usage?.push(chunk);
    cursorReview?.push(chunk);
  });
  child.stderr.on("data", (chunk: Buffer) => stderr.push(chunk));

  let terminationReason: ProcessTerminationReason = "exit";
  let settleError: Error | undefined;
  let timedOut = false;
  let cancelled = false;

  /** Only one termination sequence owns cleanup. */
  let cleanupPromise: Promise<void> | null = null;

  const beginOwnedTermination = (
    reason: "timeout" | "cancelled",
  ): Promise<void> => {
    if (reason === "timeout") {
      timedOut = true;
      terminationReason = "timeout";
    } else {
      cancelled = true;
      terminationReason = "cancelled";
    }
    if (cleanupPromise !== null) {
      return cleanupPromise;
    }
    cleanupPromise = terminateProcessGroup(child.pid);
    return cleanupPromise;
  };

  // Register spawn / error / close before timeout or cancellation can race.
  const exitPromise = new Promise<{
    code: number | null;
    signal: NodeJS.Signals | null;
  }>((resolve) => {
    child.once("spawn", () => {
      markSpawned();
    });
    child.once("error", (error) => {
      settleError = error;
      resolve({ code: null, signal: null });
    });
    child.once("close", (code, signal) => {
      resolve({ code, signal });
    });
  });

  const heartbeatMs = options.heartbeatIntervalMs ?? 5_000;
  const heartbeatTimer =
    options.onHeartbeat === undefined
      ? undefined
      : setInterval(() => {
          try {
            options.onHeartbeat?.({ phase: "agent_running" });
          } catch {
            // Heartbeat conversion failures are surfaced by Temporal separately.
          }
        }, heartbeatMs);
  // Heartbeats are observational; they must not keep the event loop alive alone.
  heartbeatTimer?.unref?.();

  const timeoutTimer = setTimeout(() => {
    void beginOwnedTermination("timeout");
  }, options.timeoutMs);

  const onAbort = (): void => {
    void beginOwnedTermination("cancelled");
  };
  if (options.cancellationSignal?.aborted) {
    onAbort();
  } else {
    options.cancellationSignal?.addEventListener("abort", onAbort, {
      once: true,
    });
  }

  try {
    options.onHeartbeat?.({
      phase: physicalSpawnOccurred ? "agent_spawned" : "agent_starting",
    });
  } catch {
    // ignore
  }

  try {
    const { code, signal } = await exitPromise;
    clearTimeout(timeoutTimer);
    if (heartbeatTimer !== undefined) {
      clearInterval(heartbeatTimer);
    }
    options.cancellationSignal?.removeEventListener("abort", onAbort);

    // Always finish process-group cleanup before settling — including after an
    // otherwise-normal CLI parent exit (untrusted agents may leave descendants).
    if (cleanupPromise !== null) {
      await cleanupPromise;
    } else {
      cleanupPromise = terminateProcessGroup(child.pid);
      await cleanupPromise;
    }

    if (settleError !== undefined && !timedOut && !cancelled) {
      terminationReason = "spawn_error";
    } else if (timedOut) {
      terminationReason = "timeout";
    } else if (cancelled) {
      terminationReason = "cancelled";
    } else {
      terminationReason = "exit";
    }

    const capturedStdout = stdout.finish();
    const cursorReviewOutput = terminationReason === "exit" && code === 0
      ? cursorReview?.finish()
      : undefined;
    const tokenUsage = options.invocation.backend === "codex"
      ? usage?.finish()
      : cursorReview !== undefined
        ? cursorReviewOutput?.usage
        : !capturedStdout.truncated && terminationReason === "exit" && code === 0
          ? options.invocation.backend === "claude"
            ? readClaudeTokenUsage(capturedStdout.bytes)
            : readCursorTokenUsage(capturedStdout.bytes)
          : undefined;
    return {
      exitCode: code,
      signal,
      stdout: capturedStdout,
      stderr: stderr.finish(),
      terminationReason,
      // Only the spawn event proves a real OS child; pid alone is insufficient
      // because async ENOENT can still assign a transient ChildProcess.
      spawned: physicalSpawnOccurred,
      ...(tokenUsage === undefined ? {} : { tokenUsage }),
      ...(cursorReviewOutput === undefined ? {} : { cursorReviewMessage: cursorReviewOutput.message }),
    };
  } finally {
    clearTimeout(timeoutTimer);
    if (heartbeatTimer !== undefined) {
      clearInterval(heartbeatTimer);
    }
    options.cancellationSignal?.removeEventListener("abort", onAbort);
  }
}

/**
 * Executor/validation compatibility wrapper: same physical spawn as
 * {@link settleAgentProcess}, then maps timeout/cancel to the historical
 * thrown types. Reviewer must use {@link settleAgentProcess} so provenance
 * can persist before classification.
 */
export async function runAgentProcess(
  options: RunAgentProcessOptions,
): Promise<AgentProcessResult> {
  const result = await settleAgentProcess(options);
  if (result.terminationReason === "cancelled") {
    throw new CancelledFailure("executor activity cancelled");
  }
  if (result.terminationReason === "timeout") {
    throw new ExecutorProcessTimeoutError("executor process timed out");
  }
  return result;
}

export class ExecutorProcessTimeoutError extends Error {
  override readonly name = "ExecutorProcessTimeoutError";

  constructor(message: string) {
    super(message);
  }
}

export function isExecutorProcessTimeoutError(
  error: unknown,
): error is ExecutorProcessTimeoutError {
  return error instanceof ExecutorProcessTimeoutError;
}

/**
 * Request termination of the owned process group, wait a bounded grace period,
 * escalate to SIGKILL if needed, then return only after the group is gone
 * (or fail closed if it survives the SIGKILL deadline).
 * Timers used here are intentionally *not* unref'd — correctness depends on them.
 */
async function terminateProcessGroup(pid: number | undefined): Promise<void> {
  if (pid === undefined || pid <= 0) {
    return;
  }
  // Fast path: normal CLI parent exit with no surviving owned descendants.
  if (!processGroupExists(pid)) {
    return;
  }

  signalProcessGroup(pid, "SIGTERM");
  await sleepRefed(PROCESS_GROUP_TERM_GRACE_MS);

  if (!processGroupExists(pid)) {
    return;
  }

  signalProcessGroup(pid, "SIGKILL");
  const deadline = Date.now() + PROCESS_GROUP_KILL_DEADLINE_MS;
  while (processGroupExists(pid)) {
    if (Date.now() >= deadline) {
      failBoundary(
        "orchestration_invariant_failed",
        "executor process group survived SIGKILL cleanup deadline",
      );
    }
    await sleepRefed(PROCESS_GROUP_KILL_POLL_MS);
  }
}

function signalProcessGroup(
  pid: number,
  signal: NodeJS.Signals,
): void {
  try {
    process.kill(-pid, signal);
  } catch {
    try {
      process.kill(pid, signal);
    } catch {
      // already exited
    }
  }
}

function processGroupExists(pid: number): boolean {
  try {
    process.kill(-pid, 0);
    return true;
  } catch {
    try {
      process.kill(pid, 0);
      return true;
    } catch {
      return false;
    }
  }
}

/** Sleep that keeps the event loop alive (cleanup correctness). */
function sleepRefed(ms: number): Promise<void> {
  return new Promise((resolve) => {
    setTimeout(resolve, ms);
  });
}

function emptyCapture(): BoundedStreamCapture {
  return {
    bytes: new Uint8Array(),
    truncated: false,
    capturedByteLength: 0,
    observedByteLength: 0,
  };
}

function createBoundedCollector(maxBytes: number): {
  push: (chunk: Buffer) => void;
  finish: () => BoundedStreamCapture;
} {
  const chunks: Buffer[] = [];
  let captured = 0;
  let observed = 0;
  let truncated = false;

  return {
    push(chunk: Buffer): void {
      observed += chunk.byteLength;
      if (truncated) {
        return;
      }
      const remaining = maxBytes - captured;
      if (remaining <= 0) {
        truncated = true;
        return;
      }
      if (chunk.byteLength <= remaining) {
        chunks.push(chunk);
        captured += chunk.byteLength;
        return;
      }
      chunks.push(chunk.subarray(0, remaining));
      captured += remaining;
      truncated = true;
    },
    finish(): BoundedStreamCapture {
      return {
        bytes: Buffer.concat(chunks, captured),
        truncated,
        capturedByteLength: captured,
        observedByteLength: observed,
      };
    },
  };
}
