import { spawnSync } from "node:child_process";
import type { ReviewerRuntimeConfig } from "./config.js";
import {
  assertCodexExactReadableRootPolicy,
  ensureReviewerCodexHome,
} from "./codex-filesystem-policy.js";
import { failBoundary } from "../storage/errors.js";

const CAPABILITY_PROBE_TIMEOUT_MS = 15_000;
const CAPABILITY_PROBE_MAX_BUFFER = 1024 * 1024;

/**
 * Bounded Worker-startup capability check.
 * Must run before the Worker accepts Activities — never inside runReviewer.
 *
 * Codex: prove exact readable-root / split filesystem policy via
 * `codex sandbox -P lewo-reviewer` (legacy `--sandbox read-only` is insufficient).
 * Sealed profile also disables sandbox network and web search.
 * Cursor: fail closed — Ask+`--print` does not prove workspace-only reads.
 */
export function assertReviewerProviderCapabilities(
  config: ReviewerRuntimeConfig,
): void {
  if (config.backend === "codex") {
    const sealed = ensureReviewerCodexHome({
      providerStateRoot: config.capabilities.reviewerProviderStateRoot,
      codexExecutable: config.codexExecutable,
    });
    assertCodexExactReadableRootPolicy({
      codexExecutable: config.codexExecutable,
      codexHomeAbs: sealed.codexHomeAbs,
      providerStateRoot: config.capabilities.reviewerProviderStateRoot,
    });
    return;
  }
  if (config.backend === "cursor") {
    assertCursorBackendDisabledForTa010(config.cursorAgentExecutable);
    return;
  }
  failBoundary(
    "orchestration_invariant_failed",
    "unsupported reviewer backend for capability probe",
  );
}

/**
 * Cursor CLI documents `--print` (non-interactive) as having access to all
 * tools including write/shell, while `--mode ask` is described as read-only
 * Q&A. Combined production invocation cannot prove exact workspace-only
 * readable-root confinement. TA010 therefore production-disables Cursor.
 */
export function assertCursorBackendDisabledForTa010(
  executable: string,
): never {
  // Still probe help so operators see a precise, evidence-based rejection.
  const help = runCapabilityProbe(executable, ["--help"]);
  const mentionsAsk = /\bask\b/i.test(help);
  const mentionsPrintFullAccess =
    /--print[\s\S]{0,200}write/i.test(help) ||
    /Has access to all tools/i.test(help);
  failBoundary(
    "orchestration_invariant_failed",
    mentionsAsk && mentionsPrintFullAccess
      ? "reviewer Cursor backend is production-disabled for TA010: --mode ask does not prove exact readable-root confinement under non-interactive --print"
      : "reviewer Cursor backend is production-disabled for TA010: exact workspace-only filesystem read policy cannot be proven",
  );
}

/** @deprecated Use assertCursorBackendDisabledForTa010 — Ask help text alone is insufficient. */
export function assertCursorAskModeCapability(executable: string): void {
  assertCursorBackendDisabledForTa010(executable);
}

/** @deprecated Prefer assertCodexExactReadableRootPolicy via assertReviewerProviderCapabilities. */
export function assertCodexReadOnlyCapability(executable: string): void {
  const help = runCapabilityProbe(executable, ["exec", "--help"]);
  const normalized = help.toLowerCase();
  if (!/\bexec\b/.test(normalized)) {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer Codex CLI does not advertise exec mode",
    );
  }
  // Legacy keyword check is intentionally insufficient for production enablement.
  if (!normalized.includes("sandbox")) {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer Codex CLI does not advertise sandbox support",
    );
  }
}

function runCapabilityProbe(
  executable: string,
  args: readonly string[],
): string {
  if (
    executable.includes("\0") ||
    args.some((a) => a.includes("\0"))
  ) {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer capability probe argv invalid",
    );
  }
  const result = spawnSync(executable, [...args], {
    encoding: "utf8",
    shell: false,
    timeout: CAPABILITY_PROBE_TIMEOUT_MS,
    maxBuffer: CAPABILITY_PROBE_MAX_BUFFER,
    env: {
      PATH: process.env.PATH,
      HOME: process.env.HOME,
      USER: process.env.USER,
      LANG: process.env.LANG,
      LC_ALL: process.env.LC_ALL,
    },
  });
  if (result.error) {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer provider capability probe failed to execute",
    );
  }
  const text = `${result.stdout ?? ""}\n${result.stderr ?? ""}`;
  if (text.trim().length === 0) {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer provider capability probe produced empty output",
    );
  }
  return text;
}
