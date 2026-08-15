/**
 * Kernel-backed local process identity fencing (TA020).
 *
 * A numeric PID is diagnostic only. Ownership decisions require PID + Linux
 * /proc/<pid>/stat field 22 (starttime ticks). Fail closed when identity
 * cannot be proven — never signal a process from PID alone.
 */

import fs from "node:fs";

export type LocalProcessExpectedKind =
  | "supervisor"
  | "orchestration"
  | "workspace"
  | "executor"
  | "validation"
  | "report-validator"
  | "reviewer"
  | "commit"
  | "publisher";

export interface LocalProcessIdentity {
  readonly pid: number;
  readonly startTimeTicks: string;
  readonly expectedKind: LocalProcessExpectedKind;
}

export type ProcessIdentityStatus =
  | "matched"
  | "stale"
  | "absent"
  | "unverifiable";

export type SignalOwnedProcessResult =
  | { readonly outcome: "signaled"; readonly signal: NodeJS.Signals }
  | { readonly outcome: "skipped"; readonly reason: ProcessIdentityStatus }
  | { readonly outcome: "error"; readonly message: string };

export interface ProcessIdentityFence {
  readonly platformSupportsIdentity: () => boolean;
  readonly readStartTimeTicks: (pid: number) => string | null | "unverifiable";
  readonly captureProcessIdentity: (
    pid: number,
    expectedKind: LocalProcessExpectedKind,
  ) => LocalProcessIdentity;
  readonly classifyProcessIdentity: (
    identity: LocalProcessIdentity,
  ) => ProcessIdentityStatus;
  readonly processIdentityMatches: (identity: LocalProcessIdentity) => boolean;
  readonly signalOwnedProcess: (
    identity: LocalProcessIdentity,
    signal: NodeJS.Signals,
  ) => SignalOwnedProcessResult;
}

/**
 * Parse Linux /proc/<pid>/stat field 22 (starttime) from a raw stat line.
 * Fail closed on malformed input — never invent an identity.
 */
export function parseProcStatStartTimeTicks(statLine: string): string | null {
  if (typeof statLine !== "string" || statLine.length === 0) {
    return null;
  }
  const closeParen = statLine.lastIndexOf(")");
  if (closeParen < 0 || closeParen + 2 >= statLine.length) {
    return null;
  }
  const rest = statLine.slice(closeParen + 2).trimEnd().split(/\s+/);
  // After comm: field 3 is rest[0]; field 22 (starttime) is rest[19].
  const startTimeTicks = rest[19];
  if (
    startTimeTicks === undefined ||
    !/^\d+$/.test(startTimeTicks) ||
    startTimeTicks.length === 0
  ) {
    return null;
  }
  return startTimeTicks;
}

export function platformSupportsProcProcessIdentity(
  platform: NodeJS.Platform = process.platform,
): boolean {
  return platform === "linux";
}

function defaultReadStartTimeTicks(
  pid: number,
): string | null | "unverifiable" {
  if (!platformSupportsProcProcessIdentity()) {
    return "unverifiable";
  }
  if (!Number.isInteger(pid) || pid <= 0) {
    return null;
  }
  try {
    const raw = fs.readFileSync(`/proc/${pid}/stat`, "utf8");
    const ticks = parseProcStatStartTimeTicks(raw);
    return ticks;
  } catch (error) {
    const code =
      error !== null &&
      typeof error === "object" &&
      "code" in error &&
      typeof (error as { code?: unknown }).code === "string"
        ? (error as { code: string }).code
        : undefined;
    if (code === "ENOENT" || code === "ESRCH") {
      return null;
    }
    // EACCES / unexpected parse failures → unverifiable (fail closed).
    return "unverifiable";
  }
}

export function createProcessIdentityFence(options?: {
  readonly platformSupportsIdentity?: () => boolean;
  readonly readStartTimeTicks?: (
    pid: number,
  ) => string | null | "unverifiable";
}): ProcessIdentityFence {
  const platformSupportsIdentity =
    options?.platformSupportsIdentity ??
    (() => platformSupportsProcProcessIdentity());
  const readStartTimeTicks =
    options?.readStartTimeTicks ?? defaultReadStartTimeTicks;

  const classifyProcessIdentity = (
    identity: LocalProcessIdentity,
  ): ProcessIdentityStatus => {
    if (
      identity === null ||
      typeof identity !== "object" ||
      !Number.isInteger(identity.pid) ||
      identity.pid <= 0 ||
      typeof identity.startTimeTicks !== "string" ||
      !/^\d+$/.test(identity.startTimeTicks)
    ) {
      return "unverifiable";
    }
    if (!platformSupportsIdentity()) {
      return "unverifiable";
    }
    const live = readStartTimeTicks(identity.pid);
    if (live === "unverifiable") {
      return "unverifiable";
    }
    if (live === null) {
      return "absent";
    }
    if (live === identity.startTimeTicks) {
      return "matched";
    }
    return "stale";
  };

  const captureProcessIdentity = (
    pid: number,
    expectedKind: LocalProcessExpectedKind,
  ): LocalProcessIdentity => {
    if (!platformSupportsIdentity()) {
      throw new Error(
        "local process identity fencing requires Linux /proc; this platform cannot prove process ownership",
      );
    }
    if (!Number.isInteger(pid) || pid <= 0) {
      throw new Error(`invalid pid for process identity capture: ${pid}`);
    }
    const ticks = readStartTimeTicks(pid);
    if (ticks === null) {
      throw new Error(
        `failed to capture process identity for pid=${pid}: process absent`,
      );
    }
    if (ticks === "unverifiable") {
      throw new Error(
        `failed to capture process identity for pid=${pid}: /proc identity unverifiable`,
      );
    }
    return {
      pid,
      startTimeTicks: ticks,
      expectedKind,
    };
  };

  const processIdentityMatches = (
    identity: LocalProcessIdentity,
  ): boolean => classifyProcessIdentity(identity) === "matched";

  const signalOwnedProcess = (
    identity: LocalProcessIdentity,
    signal: NodeJS.Signals,
  ): SignalOwnedProcessResult => {
    const status = classifyProcessIdentity(identity);
    if (status !== "matched") {
      return { outcome: "skipped", reason: status };
    }
    try {
      process.kill(identity.pid, signal);
      return { outcome: "signaled", signal };
    } catch (error) {
      const message =
        error instanceof Error ? error.message : String(error);
      // Between classify and kill the process may have exited — treat as skip.
      if (
        typeof error === "object" &&
        error !== null &&
        "code" in error &&
        ((error as { code?: string }).code === "ESRCH" ||
          (error as { code?: string }).code === "ENOENT")
      ) {
        return { outcome: "skipped", reason: "absent" };
      }
      return { outcome: "error", message };
    }
  };

  return {
    platformSupportsIdentity,
    readStartTimeTicks,
    captureProcessIdentity,
    classifyProcessIdentity,
    processIdentityMatches,
    signalOwnedProcess,
  };
}

/** Default fence used by development:runtime on Linux/WSL. */
export const defaultProcessIdentityFence: ProcessIdentityFence =
  createProcessIdentityFence();

export function captureProcessIdentity(
  pid: number,
  expectedKind: LocalProcessExpectedKind,
): LocalProcessIdentity {
  return defaultProcessIdentityFence.captureProcessIdentity(pid, expectedKind);
}

export function classifyProcessIdentity(
  identity: LocalProcessIdentity,
): ProcessIdentityStatus {
  return defaultProcessIdentityFence.classifyProcessIdentity(identity);
}

export function processIdentityMatches(
  identity: LocalProcessIdentity,
): boolean {
  return defaultProcessIdentityFence.processIdentityMatches(identity);
}

export function signalOwnedProcess(
  identity: LocalProcessIdentity,
  signal: NodeJS.Signals,
): SignalOwnedProcessResult {
  return defaultProcessIdentityFence.signalOwnedProcess(identity, signal);
}

export function isValidLocalProcessIdentity(
  value: unknown,
): value is LocalProcessIdentity {
  if (value === null || typeof value !== "object") {
    return false;
  }
  const v = value as Partial<LocalProcessIdentity>;
  return (
    Number.isInteger(v.pid) &&
    (v.pid as number) > 0 &&
    typeof v.startTimeTicks === "string" &&
    /^\d+$/.test(v.startTimeTicks) &&
    typeof v.expectedKind === "string" &&
    v.expectedKind.length > 0
  );
}
