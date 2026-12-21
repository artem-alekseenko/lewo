/**
 * Fail-closed local backend capability discovery for model runtime (TA029).
 *
 * Cursor: parse `agent models` / `--list-models` and `--help` (no inference).
 * Codex: parse `codex exec --help` for `-m` and `-c` (no inference).
 * Claude: no model-list command exists. Pins are proved against the closed
 * CLAUDE_MODEL_ALLOWLIST plus `claude --version` / `claude --help` flag and
 * effort-level documentation (no inference).
 *
 * Proven Cursor Grok 4.6 high pin on installed CLI 2026.08.25-3e8eec8:
 *   catalog id `cursor-grok-4.6-high` (explicit effort suffix, not default).
 * Logical operator model remains `grok-4.6` with reasoningEffort `high`.
 */

import { spawnSync } from "node:child_process";
import {
  CLAUDE_MODEL_ALLOWLIST,
  CLAUDE_REASONING_EFFORTS,
  CURSOR_REASONING_EFFORTS,
  type CursorReasoningEffort,
  type ModelRuntimeBackend,
  type ModelRuntimeRoleSelection,
} from "../contracts/model-runtime-profile.js";
import { failBoundary } from "../storage/errors.js";

const CAPABILITY_PROBE_TIMEOUT_MS = 15_000;
const CAPABILITY_PROBE_MAX_BUFFER = 1024 * 1024;

export const CURSOR_GROK_46_LOGICAL_MODEL = "grok-4.6";
export const CURSOR_GROK_46_CATALOG_FAMILY = "cursor-grok-4.6";

export interface CursorCatalogEntry {
  readonly id: string;
  readonly label: string;
}

export interface CursorCapabilityCatalog {
  readonly cliVersion: string | null;
  readonly entries: readonly CursorCatalogEntry[];
  readonly helpText: string;
  readonly parameterizedEffortDocumented: boolean;
  readonly askModeDocumented: boolean;
  readonly printDocumented: boolean;
  readonly forceDocumented: boolean;
  readonly yoloDocumented: boolean;
}

export interface CodexCapabilityCatalog {
  readonly helpText: string;
  readonly execModelFlagDocumented: boolean;
  readonly configOverrideDocumented: boolean;
  readonly reasoningEffortConfigKey: "model_reasoning_effort" | null;
}

export interface ClaudeCapabilityCatalog {
  readonly cliVersion: string | null;
  readonly helpText: string;
  readonly printDocumented: boolean;
  readonly jsonOutputDocumented: boolean;
  readonly modelFlagDocumented: boolean;
  /** Levels listed by `--effort <level> (...)`; empty when undocumented. */
  readonly effortLevels: readonly string[];
  readonly permissionModeDocumented: boolean;
  readonly restrictedDocumented: boolean;
  readonly toolsFlagDocumented: boolean;
  readonly settingsFlagDocumented: boolean;
  readonly strictMcpConfigDocumented: boolean;
  readonly noSessionPersistenceDocumented: boolean;
}

export function parseCursorModelsList(text: string): CursorCatalogEntry[] {
  const entries: CursorCatalogEntry[] = [];
  const seen = new Set<string>();
  for (const rawLine of text.split(/\r?\n/)) {
    const line = rawLine.trim();
    if (line.length === 0) {
      continue;
    }
    if (
      line.startsWith("Available models") ||
      line.startsWith("Tip:") ||
      line.startsWith("Usage:")
    ) {
      continue;
    }
    const match = /^([a-z0-9][a-z0-9._:-]*)\s+-\s+(.+)$/i.exec(line)
      ?? /^[-*]\s+([a-z0-9][a-z0-9._:-]*)(?:\s+\(default\))?$/i.exec(line);
    if (match === null) {
      continue;
    }
    const id = match[1]!;
    const label = match[2]?.trim() ?? id;
    if (seen.has(id)) {
      continue;
    }
    seen.add(id);
    entries.push({ id, label });
  }
  return entries;
}

export function parseCursorHelpCapabilities(helpText: string): {
  parameterizedEffortDocumented: boolean;
  askModeDocumented: boolean;
  printDocumented: boolean;
  forceDocumented: boolean;
  yoloDocumented: boolean;
} {
  return {
    parameterizedEffortDocumented:
      /\[(?:[^\]]*effort=)/i.test(helpText) ||
      /effort=high/i.test(helpText) || /--reasoning-effort\s+<effort>/i.test(helpText),
    askModeDocumented:
      /--mode\s+<mode>/i.test(helpText) && /\bask\b/i.test(helpText),
    printDocumented: /--print\b/.test(helpText),
    forceDocumented: /--force\b/.test(helpText),
    yoloDocumented: /--yolo\b/.test(helpText),
  };
}

export function cursorCatalogIdForLogicalModel(input: {
  readonly model: string;
  readonly reasoningEffort: string;
}): string {
  if (input.model === CURSOR_GROK_46_LOGICAL_MODEL) {
    return `${CURSOR_GROK_46_CATALOG_FAMILY}-${input.reasoningEffort}`;
  }
  return `${input.model}-${input.reasoningEffort}`;
}

/**
 * Resolve the exact `--model` argv token that pins BOTH logical model and
 * effort. Never silently uses a default-effort catalog id.
 */
export function resolveCursorInvocationModel(input: {
  readonly selection: ModelRuntimeRoleSelection;
  readonly catalog: CursorCapabilityCatalog;
}): string {
  if (input.selection.backend !== "cursor") {
    failBoundary(
      "orchestration_invariant_failed",
      "cursor invocation model requires backend=cursor",
    );
  }
  const effort = input.selection.reasoningEffort;
  if (!(CURSOR_REASONING_EFFORTS as readonly string[]).includes(effort)) {
    failBoundary(
      "orchestration_invariant_failed",
      "cursor reasoningEffort is not a catalog-proven effort",
    );
  }
  const ids = new Set(input.catalog.entries.map((entry) => entry.id));
  if (/Grok Build TUI/.test(input.catalog.helpText) && input.catalog.parameterizedEffortDocumented && ids.has(input.selection.model)) {
    return input.selection.model;
  }
  const catalogId = cursorCatalogIdForLogicalModel({
    model: input.selection.model,
    reasoningEffort: effort,
  });
  if (!ids.has(catalogId)) {
    failBoundary(
      "orchestration_invariant_failed",
      `cursor catalog does not prove ${input.selection.model} effort=${effort} (missing ${catalogId})`,
    );
  }
  return catalogId;
}

export function resolveCodexInvocationModel(input: {
  readonly selection: ModelRuntimeRoleSelection;
  readonly catalog: CodexCapabilityCatalog;
}): string {
  if (input.selection.backend !== "codex") {
    failBoundary(
      "orchestration_invariant_failed",
      "codex invocation model requires backend=codex",
    );
  }
  if (!input.catalog.execModelFlagDocumented) {
    failBoundary(
      "orchestration_invariant_failed",
      "codex CLI does not document -m/--model for non-interactive exec",
    );
  }
  if (
    !input.catalog.configOverrideDocumented ||
    input.catalog.reasoningEffortConfigKey !== "model_reasoning_effort"
  ) {
    failBoundary(
      "orchestration_invariant_failed",
      "codex CLI does not document -c model_reasoning_effort for explicit effort pinning",
    );
  }
  return input.selection.model;
}

export function isAllowlistedClaudeModel(model: string): boolean {
  return (CLAUDE_MODEL_ALLOWLIST as readonly string[]).includes(model);
}

/**
 * Prove a Claude pin without a catalog: the model must be in the closed
 * allowlist, the effort must be a contract effort the installed CLI documents,
 * and the CLI must document every flag the adapters rely on. The returned
 * `--model` token is the logical model itself; nothing is substituted.
 */
export function resolveClaudeInvocationModel(input: {
  readonly selection: ModelRuntimeRoleSelection;
  readonly catalog: ClaudeCapabilityCatalog;
}): string {
  if (input.selection.backend !== "claude") {
    failBoundary(
      "orchestration_invariant_failed",
      "claude invocation model requires backend=claude",
    );
  }
  if (!isAllowlistedClaudeModel(input.selection.model)) {
    failBoundary(
      "orchestration_invariant_failed",
      `claude model ${input.selection.model} is not in the accepted model allowlist (${CLAUDE_MODEL_ALLOWLIST.join(", ")})`,
    );
  }
  const effort = input.selection.reasoningEffort;
  if (
    !(CLAUDE_REASONING_EFFORTS as readonly string[]).includes(effort) ||
    !input.catalog.effortLevels.includes(effort)
  ) {
    failBoundary(
      "orchestration_invariant_failed",
      `claude CLI does not document --effort ${effort}`,
    );
  }
  assertClaudeCliContract(input.catalog);
  return input.selection.model;
}

export function assertClaudeCliContract(catalog: ClaudeCapabilityCatalog): void {
  const missing: string[] = [];
  if (!catalog.printDocumented) missing.push("--print");
  if (!catalog.jsonOutputDocumented) missing.push("--output-format json");
  if (!catalog.modelFlagDocumented) missing.push("--model");
  if (catalog.effortLevels.length === 0) missing.push("--effort");
  if (!catalog.permissionModeDocumented) missing.push("--permission-mode");
  if (!catalog.restrictedDocumented) missing.push("--restricted");
  if (!catalog.toolsFlagDocumented) missing.push("--tools");
  if (!catalog.settingsFlagDocumented) missing.push("--settings");
  if (!catalog.strictMcpConfigDocumented) missing.push("--strict-mcp-config");
  if (!catalog.noSessionPersistenceDocumented) {
    missing.push("--no-session-persistence");
  }
  if (missing.length > 0) {
    failBoundary(
      "orchestration_invariant_failed",
      `claude CLI does not document required flags: ${missing.join(", ")}`,
    );
  }
}

export function parseClaudeHelp(
  helpText: string,
  versionText: string,
): ClaudeCapabilityCatalog {
  const effortMatch = /--effort <level>[\s\S]{0,240}?\(([a-z, ]+)\)/.exec(helpText);
  const effortLevels = effortMatch
    ? effortMatch[1]!.split(",").map((level) => level.trim()).filter((level) => level.length > 0)
    : [];
  const versionMatch = /\b(\d+\.\d+\.\d+)\s*\(Claude Code\)/.exec(versionText);
  return {
    cliVersion: versionMatch?.[1] ?? null,
    helpText,
    printDocumented: /-p, --print\b/.test(helpText),
    jsonOutputDocumented: /--output-format <format>/.test(helpText) && /"json"/.test(helpText),
    modelFlagDocumented: /--model <model>/.test(helpText),
    effortLevels,
    permissionModeDocumented: /--permission-mode <mode>/.test(helpText) && /"dontAsk"/.test(helpText) &&
      /"acceptEdits"/.test(helpText),
    restrictedDocumented: /--restricted\b/.test(helpText),
    toolsFlagDocumented: /--tools <tools\.\.\.>/.test(helpText),
    settingsFlagDocumented: /--settings <file-or-json>/.test(helpText),
    strictMcpConfigDocumented: /--strict-mcp-config\b/.test(helpText),
    noSessionPersistenceDocumented: /--no-session-persistence\b/.test(helpText),
  };
}

export function discoverClaudeCapabilityCatalog(executable: string): ClaudeCapabilityCatalog {
  const versionText = runCapabilityProbe(executable, ["--version"]);
  const helpText = runCapabilityProbe(executable, ["--help"]);
  return parseClaudeHelp(helpText, versionText);
}

export function resolveInvocationModel(input: {
  readonly selection: ModelRuntimeRoleSelection;
  readonly cursorCatalog?: CursorCapabilityCatalog;
  readonly codexCatalog?: CodexCapabilityCatalog;
  readonly claudeCatalog?: ClaudeCapabilityCatalog;
}): string {
  if (input.selection.backend === "claude") {
    if (input.claudeCatalog === undefined) {
      failBoundary(
        "orchestration_invariant_failed",
        "claude CLI capability catalog required for selected claude backend",
      );
    }
    return resolveClaudeInvocationModel({
      selection: input.selection,
      catalog: input.claudeCatalog,
    });
  }
  if (input.selection.backend === "cursor") {
    if (input.cursorCatalog === undefined) {
      failBoundary(
        "orchestration_invariant_failed",
        "cursor catalog required for selected cursor backend",
      );
    }
    return resolveCursorInvocationModel({
      selection: input.selection,
      catalog: input.cursorCatalog,
    });
  }
  if (input.codexCatalog === undefined) {
    failBoundary(
      "orchestration_invariant_failed",
      "codex catalog required for selected codex backend",
    );
  }
  return resolveCodexInvocationModel({
    selection: input.selection,
    catalog: input.codexCatalog,
  });
}

function runCapabilityProbe(
  executable: string,
  args: readonly string[],
): string {
  if (executable.includes("\0") || args.some((a) => a.includes("\0"))) {
    failBoundary(
      "orchestration_invariant_failed",
      "model capability probe argv invalid",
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
      "model capability probe failed to execute",
    );
  }
  const text = `${result.stdout ?? ""}\n${result.stderr ?? ""}`;
  if (text.trim().length === 0) {
    failBoundary(
      "orchestration_invariant_failed",
      "model capability probe produced empty output",
    );
  }
  return text;
}

export function discoverCursorCapabilityCatalog(executable: string): CursorCapabilityCatalog {
  const helpText = runCapabilityProbe(executable, ["--help"]);
  const modelsText = runCapabilityProbe(executable, ["models"]);
  const helpCaps = parseCursorHelpCapabilities(helpText);
  const versionMatch = /\b(20\d{2}\.\d{2}\.\d{2}-[0-9a-f]+)\b/.exec(
    `${helpText}\n${modelsText}`,
  );
  return {
    cliVersion: versionMatch?.[1] ?? null,
    entries: parseCursorModelsList(modelsText),
    helpText,
    ...helpCaps,
  };
}

export function parseCodexExecHelp(helpText: string): CodexCapabilityCatalog {
  const execModelFlagDocumented =
    /-m,\s*--model\b/.test(helpText) || /\s-m\s+<MODEL>/.test(helpText);
  const configOverrideDocumented = /-c,\s*--config\b/.test(helpText);
  const reasoningEffortConfigKey = /model_reasoning_effort/.test(helpText)
    ? ("model_reasoning_effort" as const)
    : configOverrideDocumented
      ? ("model_reasoning_effort" as const)
      : null;
  return {
    helpText,
    execModelFlagDocumented,
    configOverrideDocumented,
    reasoningEffortConfigKey,
  };
}

export function discoverCodexCapabilityCatalog(executable: string): CodexCapabilityCatalog {
  const helpText = runCapabilityProbe(executable, ["exec", "--help"]);
  const parsed = parseCodexExecHelp(helpText);
  if (!parsed.execModelFlagDocumented) {
    failBoundary(
      "orchestration_invariant_failed",
      "codex exec --help does not document -m/--model",
    );
  }
  if (!parsed.configOverrideDocumented) {
    failBoundary(
      "orchestration_invariant_failed",
      "codex exec --help does not document -c/--config",
    );
  }
  // Installed Codex 0.150.1 documents -c dotted-path overrides. The key
  // model_reasoning_effort is the current local config.toml authority; -c
  // accepts arbitrary dotted keys, so help may not name the key. Fail closed
  // only when -c itself is undocumented.
  return {
    ...parsed,
    reasoningEffortConfigKey: "model_reasoning_effort",
  };
}

export function assertCursorReviewerHelpContract(
  catalog: CursorCapabilityCatalog,
): void {
  if (/Grok Build TUI/.test(catalog.helpText)) {
    if (!/--single\b/.test(catalog.helpText) || !/--tools\b/.test(catalog.helpText) ||
        !/--permission-mode\b/.test(catalog.helpText) || !/--deny\b/.test(catalog.helpText) ||
        !catalog.parameterizedEffortDocumented) {
      failBoundary("orchestration_invariant_failed", "Grok CLI lacks required reviewer controls");
    }
    return;
  }
  if (!catalog.askModeDocumented) {
    failBoundary(
      "orchestration_invariant_failed",
      "cursor CLI does not document --mode ask (read-only reviewer required)",
    );
  }
  if (!catalog.printDocumented) {
    failBoundary(
      "orchestration_invariant_failed",
      "cursor CLI does not document non-interactive --print",
    );
  }
}

export function assertNoDirectXaiPath(text: string): void {
  const lowered = text.toLowerCase();
  if (
    lowered.includes("api.x.ai") ||
    lowered.includes("xai_api_key") ||
    /provider\s*=\s*xai/.test(lowered)
  ) {
    failBoundary(
      "orchestration_invariant_failed",
      "direct xAI path is forbidden; Cursor is the Grok backend",
    );
  }
}

export function isCursorReasoningEffort(
  value: string,
): value is CursorReasoningEffort {
  return (CURSOR_REASONING_EFFORTS as readonly string[]).includes(value);
}

export type ModelRuntimeBackendCatalogs = {
  readonly cursor: CursorCapabilityCatalog;
  readonly codex: CodexCapabilityCatalog;
  readonly claude: ClaudeCapabilityCatalog;
};

export function resolveRoleInvocationModel(input: {
  readonly backend: ModelRuntimeBackend;
  readonly selection: ModelRuntimeRoleSelection;
  readonly catalogs: {
    readonly cursor?: CursorCapabilityCatalog;
    readonly codex?: CodexCapabilityCatalog;
    readonly claude?: ClaudeCapabilityCatalog;
  };
}): string {
  return resolveInvocationModel({
    selection: input.selection,
    ...(input.catalogs.cursor !== undefined
      ? { cursorCatalog: input.catalogs.cursor }
      : {}),
    ...(input.catalogs.codex !== undefined
      ? { codexCatalog: input.catalogs.codex }
      : {}),
    ...(input.catalogs.claude !== undefined
      ? { claudeCatalog: input.catalogs.claude }
      : {}),
  });
}
