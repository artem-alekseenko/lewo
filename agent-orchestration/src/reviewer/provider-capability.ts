import { spawnSync } from "node:child_process";
import type { ReviewerRuntimeConfig } from "./config.js";
import {
  assertCodexExactReadableRootPolicy,
  ensureReviewerCodexHome,
} from "./codex-filesystem-policy.js";
import { failBoundary } from "../storage/errors.js";
import { ensureDirContained } from "../storage/safe-path.js";
import {
  assertClaudeCliContract,
  assertCursorReviewerHelpContract,
  discoverClaudeCapabilityCatalog,
  discoverCursorCapabilityCatalog,
  parseCursorHelpCapabilities,
  parseCursorModelsList,
  resolveClaudeInvocationModel,
  resolveCursorInvocationModel,
  type ClaudeCapabilityCatalog,
  type CursorCapabilityCatalog,
} from "../runtime/model-runtime-capability.js";
import {
  assertCursorReviewerSandboxAvailable,
  assertSandboxedCursorReviewerReady,
  probeSandboxedCursorReviewerCapability,
} from "../runtime/cursor-reviewer-sandbox.js";

const CAPABILITY_PROBE_TIMEOUT_MS = 15_000;
const CAPABILITY_PROBE_MAX_BUFFER = 1024 * 1024;

/**
 * Bounded Worker-startup capability check.
 * Must run before the Worker accepts Activities — never inside runReviewer.
 *
 * Codex: prove exact readable-root / split filesystem policy via
 * `codex sandbox -P lewo-reviewer`.
 * Cursor (TA029): prove bubblewrap confinement substrate, `--mode ask`
 * help contract, and catalog pin. Never invokes model inference.
 * Ask-mode help is not the filesystem security proof.
 * Claude: prove the CLI documents the read-only reviewer flags and that the
 * configured pin is the allowlisted profile model. Never invokes a model.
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
    assertCursorReviewerSandboxAvailable();
    assertCursorReviewerCapabilities(config);
    return;
  }
  if (config.backend === "claude") {
    assertClaudeReviewerCapabilities(config);
    return;
  }
  failBoundary(
    "orchestration_invariant_failed",
    "unsupported reviewer backend for capability probe",
  );
}

export function assertClaudeReviewerCapabilities(
  config: ReviewerRuntimeConfig,
  catalog?: ClaudeCapabilityCatalog,
): void {
  const model = config.claudeModel?.trim();
  const effort = config.reasoningEffort?.trim();
  if (model === undefined || model.length === 0 || effort === undefined || effort.length === 0) {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer Claude backend requires an explicit model and reasoningEffort",
    );
  }
  const resolved = catalog ?? discoverClaudeCapabilityCatalog(config.claudeExecutable);
  assertClaudeCliContract(resolved);
  if (!/--disable-slash-commands\b/.test(resolved.helpText)) {
    failBoundary(
      "orchestration_invariant_failed",
      "claude CLI does not document --disable-slash-commands",
    );
  }
  const pin = resolveClaudeInvocationModel({
    selection: { backend: "claude", model, reasoningEffort: effort },
    catalog: resolved,
  });
  if (config.claudeInvocationModel?.trim() !== pin) {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer Claude invocation model does not match the proven pin",
    );
  }
}

export function assertCursorReviewerCapabilities(
  config: ReviewerRuntimeConfig,
  catalog?: CursorCapabilityCatalog,
): void {
  const logical = config.cursorModel?.trim();
  const effort = config.reasoningEffort?.trim();
  if (logical === undefined || logical.length === 0) {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer Cursor backend requires an explicit logical model",
    );
  }
  if (effort === undefined || effort.length === 0) {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer Cursor backend requires explicit reasoningEffort (default-high is not trusted authority)",
    );
  }
  const resolved =
    catalog ?? discoverCursorCapabilityCatalog(config.cursorAgentExecutable);
  const discoveredProtocol = /Grok Build TUI/.test(resolved.helpText) ? "grok" : "cursor";
  if ((config.cursorCliProtocol ?? "cursor") !== discoveredProtocol) {
    failBoundary("orchestration_invariant_failed", "reviewer CLI protocol differs from the proven runtime profile");
  }
  assertCursorReviewerHelpContract(resolved);
  const invocationModel = resolveCursorInvocationModel({
    selection: {
      backend: "cursor",
      model: logical,
      reasoningEffort: effort,
    },
    catalog: resolved,
  });
  const configuredInvocation = config.cursorInvocationModel?.trim();
  if (
    configuredInvocation !== undefined &&
    configuredInvocation !== invocationModel
  ) {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer Cursor invocation model does not match catalog-proven pin",
    );
  }
  const probeView = ensureDirContained(
    config.capabilities.reviewerProviderStateRoot,
    ["capability-probe", "view"],
  );
  const probeOut = ensureDirContained(
    config.capabilities.reviewerProviderStateRoot,
    ["capability-probe", "output"],
  );
  const proof = probeSandboxedCursorReviewerCapability({
    executable: config.cursorAgentExecutable,
    reviewerViewAbsPath: probeView,
    outputDirAbs: probeOut,
    providerStateRoot: config.capabilities.reviewerProviderStateRoot,
    parentEnv: process.env,
    requiredCatalogId: invocationModel,
    ...(config.cursorCliProtocol ? { cliProtocol: config.cursorCliProtocol } : {}),
  });
  assertSandboxedCursorReviewerReady(proof, invocationModel);
}

/**
 * @deprecated TA029 enables Cursor Ask-mode reviewer with an explicit catalog
 * pin. Production-disable is no longer the Cursor capability authority.
 */
export function assertCursorBackendDisabledForTa010(
  executable: string,
): void {
  const help = runCapabilityProbe(executable, ["--help"]);
  const caps = parseCursorHelpCapabilities(help);
  if (!caps.askModeDocumented || !caps.printDocumented) {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer Cursor CLI does not document --mode ask under non-interactive --print",
    );
  }
}

/** Ask-mode documentation check used by capability tests. */
export function assertCursorAskModeCapability(executable: string): void {
  const help = runCapabilityProbe(executable, ["--help"]);
  const caps = parseCursorHelpCapabilities(help);
  if (!caps.askModeDocumented) {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer Cursor CLI does not advertise --mode ask",
    );
  }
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

export { parseCursorModelsList };
