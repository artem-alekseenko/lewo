/**
 * Read-only historical model/effort audit (TA029).
 *
 * Evidence order:
 * 1. LEWO model-invocation provenance files (task-bound);
 * 2. supplied physical executor/correction invocation windows
 *    (Temporal Activity STARTED..COMPLETED exports, if a local read-only
 *    evidence file exists);
 * 3. Codex session_meta + turn_context, attributed to a task ONLY when the
 *    session timestamp falls inside a physical window belonging to that task.
 *
 * Git commit timestamps are NOT task-identity authority. A session after
 * commit(Tn) naturally belongs to T(n+1) because the supervisor starts the
 * next task immediately.
 *
 * Never invokes inference. Never persists prompts, hidden reasoning, or
 * credentials.
 */

import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import type {
  HistoricalModelInvocationAuditRow,
} from "../contracts/model-runtime-profile.js";
import { decodeModelInvocationProvenance } from "../decode/model-runtime-profile.js";
import { assertValidTaskKey } from "../pure/keys.js";

/**
 * Legacy forensic default corpus when `development:models audit` is invoked
 * with no `--task-key`. Durable TA029 provenance audit is NOT limited to
 * this set — any canonical taskKey is valid.
 */
export const HISTORICAL_AUDIT_TASK_KEYS = [
  "t100",
  "t101",
  "t102",
  "t103",
  "t104",
] as const;

const HISTORICAL_AUDIT_TASK_KEY_SET: ReadonlySet<string> = new Set(
  HISTORICAL_AUDIT_TASK_KEYS,
);

/**
 * Resolve the audit task corpus.
 *
 * - no taskKey: legacy T100–T104 forensic default
 * - explicit taskKey: exactly that canonical key (any future valid task)
 */
export function resolveModelAuditWantedTaskKeys(
  taskKey: string | undefined,
): readonly string[] {
  if (taskKey === undefined) {
    return [...HISTORICAL_AUDIT_TASK_KEYS];
  }
  const canonical = taskKey.trim();
  assertValidTaskKey(canonical);
  return [canonical];
}

function isLegacyForensicTaskKey(taskKey: string): boolean {
  return HISTORICAL_AUDIT_TASK_KEY_SET.has(taskKey);
}

export interface HistoricalModelAuditReport {
  readonly schemaVersion: "model-runtime-historical-audit/1";
  readonly tasks: readonly HistoricalModelInvocationAuditRow[];
  readonly evidenceRoots: readonly string[];
  readonly modelInference: "not_invoked";
}

export interface CodexSessionModelEvidence {
  readonly sessionId: string | null;
  readonly timestampMs: number | null;
  readonly cwd: string | null;
  readonly observedModel: string | null;
  readonly observedReasoningEffort: string | null;
  readonly evidenceSource: string;
}

/**
 * Physical model-process window bound to a task. Used to attribute Codex
 * sessions. Must come from LEWO journals/provenance or Temporal Activity
 * windows — never from Git commit proximity.
 */
export interface PhysicalModelInvocationWindow {
  readonly taskKey: string;
  readonly role: "executor" | "reviewer";
  readonly startedMs: number;
  readonly completedMs: number;
  readonly logicalAttempt: number | null;
  readonly renderAttempt: number | null;
  readonly source: string;
}

function parseIsoMs(value: unknown): number | null {
  if (typeof value !== "string") {
    return null;
  }
  const ms = Date.parse(value);
  return Number.isFinite(ms) ? ms : null;
}

function isSafeToken(value: unknown): value is string {
  return (
    typeof value === "string" &&
    value.length > 0 &&
    value.length <= 128 &&
    !value.includes("\0") &&
    !value.includes("/") &&
    !/api[_-]?key/i.test(value)
  );
}

export function extractCodexSessionModelEvidence(
  events: readonly unknown[],
  evidenceSource: string,
): CodexSessionModelEvidence {
  let sessionId: string | null = null;
  let timestampMs: number | null = null;
  let cwd: string | null = null;
  let observedModel: string | null = null;
  let observedReasoningEffort: string | null = null;
  for (const event of events) {
    if (event === null || typeof event !== "object") {
      continue;
    }
    const rec = event as Record<string, unknown>;
    const payload =
      rec.payload !== null && typeof rec.payload === "object"
        ? (rec.payload as Record<string, unknown>)
        : null;
    if (payload === null) {
      continue;
    }
    if (rec.type === "session_meta") {
      if (isSafeToken(payload.session_id)) {
        sessionId = payload.session_id;
      }
      timestampMs = parseIsoMs(payload.timestamp);
      if (typeof payload.cwd === "string" && payload.cwd.length > 0) {
        cwd = payload.cwd;
      }
    }
    if (rec.type === "turn_context") {
      if (isSafeToken(payload.model)) {
        observedModel = payload.model;
      }
      if (isSafeToken(payload.effort)) {
        observedReasoningEffort = payload.effort;
      }
    }
    if (rec.type === "world_state") {
      const state =
        payload.state !== null && typeof payload.state === "object"
          ? (payload.state as Record<string, unknown>)
          : null;
      if (state !== null && isSafeToken(state.model) && observedModel === null) {
        observedModel = state.model;
      }
    }
  }
  return {
    sessionId,
    timestampMs,
    cwd,
    observedModel,
    observedReasoningEffort,
    evidenceSource,
  };
}

export function parseCodexSessionJsonl(text: string, evidenceSource: string): CodexSessionModelEvidence {
  const events: unknown[] = [];
  for (const line of text.split(/\r?\n/)) {
    if (line.trim().length === 0) {
      continue;
    }
    try {
      events.push(JSON.parse(line));
    } catch {
      continue;
    }
  }
  return extractCodexSessionModelEvidence(events, evidenceSource);
}

function listJsonFiles(root: string, suffix: string): string[] {
  const out: string[] = [];
  const walk = (dir: string): void => {
    let entries: fs.Dirent[];
    try {
      entries = fs.readdirSync(dir, { withFileTypes: true });
    } catch {
      return;
    }
    for (const entry of entries) {
      const child = path.join(dir, entry.name);
      if (entry.isDirectory()) {
        walk(child);
        continue;
      }
      if (entry.isFile() && entry.name.endsWith(suffix)) {
        out.push(child);
      }
    }
  };
  walk(root);
  return out.sort((a, b) => a.localeCompare(b));
}

function listCodexSessionFiles(sessionsRoot: string): string[] {
  return listJsonFiles(sessionsRoot, ".jsonl");
}

function sessionFallsInWindow(
  session: CodexSessionModelEvidence,
  window: PhysicalModelInvocationWindow,
): boolean {
  if (session.timestampMs === null) {
    return false;
  }
  return (
    session.timestampMs >= window.startedMs &&
    session.timestampMs <= window.completedMs
  );
}

function unprovenRow(
  taskKey: string,
  role: "executor" | "reviewer",
  evidenceSource: string,
  bindingBasis: string,
): HistoricalModelInvocationAuditRow {
  return {
    taskKey,
    role,
    backend: role === "executor" ? "codex" : "unknown",
    requestedModel: null,
    observedModel: null,
    requestedReasoningEffort: null,
    observedReasoningEffort: null,
    logicalAttempt: null,
    renderAttempt: null,
    evidenceSource,
    bindingBasis,
    modelStatus: "unproven",
    effortStatus: "unproven",
  };
}

function loadWindowsFromPath(filePath: string): PhysicalModelInvocationWindow[] {
  let text: string;
  try {
    text = fs.readFileSync(filePath, "utf8");
  } catch {
    return [];
  }
  let parsed: unknown;
  try {
    parsed = JSON.parse(text);
  } catch {
    return [];
  }
  if (!Array.isArray(parsed)) {
    return [];
  }
  const out: PhysicalModelInvocationWindow[] = [];
  for (const item of parsed) {
    if (item === null || typeof item !== "object") {
      continue;
    }
    const rec = item as Record<string, unknown>;
    if (
      typeof rec.taskKey !== "string" ||
      (rec.role !== "executor" && rec.role !== "reviewer") ||
      typeof rec.startedMs !== "number" ||
      typeof rec.completedMs !== "number" ||
      typeof rec.source !== "string"
    ) {
      continue;
    }
    out.push({
      taskKey: rec.taskKey,
      role: rec.role,
      startedMs: rec.startedMs,
      completedMs: rec.completedMs,
      logicalAttempt:
        typeof rec.logicalAttempt === "number" ? rec.logicalAttempt : null,
      renderAttempt:
        typeof rec.renderAttempt === "number" ? rec.renderAttempt : null,
      source: rec.source,
    });
  }
  return out;
}

function collectProvenanceRows(
  storageRoot: string,
  wanted: readonly string[],
): HistoricalModelInvocationAuditRow[] {
  const rows: HistoricalModelInvocationAuditRow[] = [];
  for (const file of listJsonFiles(storageRoot, ".json")) {
    if (
      !file.includes(`${path.sep}executor-model-invocation${path.sep}`) &&
      !file.includes(`${path.sep}reviewer-model-invocation${path.sep}`)
    ) {
      continue;
    }
    let text: string;
    try {
      text = fs.readFileSync(file, "utf8");
    } catch {
      continue;
    }
    let parsed: unknown;
    try {
      parsed = JSON.parse(text);
    } catch {
      continue;
    }
    try {
      const record = decodeModelInvocationProvenance(parsed);
      if (!wanted.includes(record.taskKey)) {
        continue;
      }
      rows.push({
        taskKey: record.taskKey,
        role: record.role,
        backend: record.backend,
        requestedModel: record.requestedModel,
        observedModel: record.observedModel,
        requestedReasoningEffort: record.requestedReasoningEffort,
        observedReasoningEffort: record.observedReasoningEffort,
        logicalAttempt: record.logicalAttempt,
        renderAttempt: record.renderAttempt,
        evidenceSource: `lewo-provenance:${path.basename(file)}`,
        bindingBasis: "physical-provenance-taskKey",
        modelStatus: record.observedModelStatus,
        effortStatus: record.observedReasoningEffortStatus,
        ...(record.schemaVersion === "model-invocation-provenance/2"
          ? {
              tokenAccounting:
                record.resourceUsage.tokenUsage.status === "trusted"
                  ? ("trusted" as const)
                  : ("unavailable" as const),
              totalTokens:
                record.resourceUsage.tokenUsage.status === "trusted"
                  ? record.resourceUsage.tokenUsage.totalTokens
                  : null,
            }
          : {}),
      });
    } catch {
      continue;
    }
  }
  return rows;
}

export function collectHistoricalModelInvocationAudit(input: {
  readonly env?: NodeJS.ProcessEnv;
  readonly taskKey?: string;
  readonly repositoryRoot?: string;
  readonly codexSessionsRoot?: string;
  readonly storageRoot?: string;
  readonly executionWindows?: readonly PhysicalModelInvocationWindow[];
  readonly windowsPath?: string;
}): HistoricalModelAuditReport {
  const env = input.env ?? process.env;
  const repositoryRoot =
    input.repositoryRoot ?? env.LEWO_REPOSITORY_ROOT?.trim() ?? process.cwd();
  const sessionsRoot =
    input.codexSessionsRoot ?? path.join(os.homedir(), ".codex", "sessions");
  const storageRoot = input.storageRoot ?? env.LEWO_STORAGE_ROOT?.trim();
  const wanted = resolveModelAuditWantedTaskKeys(input.taskKey);

  const windows: PhysicalModelInvocationWindow[] = [
    ...(input.executionWindows ?? []),
  ];
  const windowsPath =
    input.windowsPath ?? env.LEWO_MODEL_AUDIT_WINDOWS_PATH?.trim();
  if (windowsPath !== undefined && windowsPath.length > 0) {
    windows.push(...loadWindowsFromPath(windowsPath));
  }

  const provenanceRows =
    storageRoot !== undefined && storageRoot.length > 0
      ? collectProvenanceRows(storageRoot, wanted)
      : [];

  const sessions: CodexSessionModelEvidence[] = [];
  for (const file of listCodexSessionFiles(sessionsRoot)) {
    let text: string;
    try {
      text = fs.readFileSync(file, "utf8");
    } catch {
      continue;
    }
    const evidence = parseCodexSessionJsonl(
      text,
      `codex-session:${path.basename(file)}`,
    );
    if (evidence.cwd === null || !evidence.cwd.includes("lewo")) {
      continue;
    }
    sessions.push(evidence);
  }

  const rows: HistoricalModelInvocationAuditRow[] = [...provenanceRows];
  const covered = new Set(
    provenanceRows.map((row) => `${row.taskKey}:${row.role}:${row.logicalAttempt}:${row.renderAttempt}`),
  );

  for (const window of windows) {
    // Codex session reconstruction without durable provenance remains
    // restricted to the T100–T104 forensic corpus. Future tasks are
    // provenance-only (never Git/session proximity).
    if (
      !wanted.includes(window.taskKey) ||
      !isLegacyForensicTaskKey(window.taskKey)
    ) {
      continue;
    }
    const matchedSessions = sessions.filter((session) =>
      sessionFallsInWindow(session, window),
    );
    if (matchedSessions.length === 0) {
      const key = `${window.taskKey}:${window.role}:${window.logicalAttempt}:${window.renderAttempt}`;
      if (!covered.has(key)) {
        rows.push({
          ...unprovenRow(
            window.taskKey,
            window.role,
            window.source,
            "physical-window-no-session",
          ),
          logicalAttempt: window.logicalAttempt,
          renderAttempt: window.renderAttempt,
        });
        covered.add(key);
      }
      continue;
    }
    for (const matched of matchedSessions) {
      const key = `${window.taskKey}:${window.role}:${window.logicalAttempt}:${window.renderAttempt}:${matched.evidenceSource}`;
      if (covered.has(key)) {
        continue;
      }
      covered.add(key);
      rows.push({
        taskKey: window.taskKey,
        role: window.role,
        backend: "codex",
        requestedModel: null,
        observedModel: matched.observedModel,
        requestedReasoningEffort: null,
        observedReasoningEffort: matched.observedReasoningEffort,
        logicalAttempt: window.logicalAttempt,
        renderAttempt: window.renderAttempt,
        evidenceSource: `${window.source}+${matched.evidenceSource}`,
        bindingBasis: "physical-execution-window",
        modelStatus: matched.observedModel !== null ? "proven" : "unproven",
        effortStatus:
          matched.observedReasoningEffort !== null ? "proven" : "unproven",
      });
    }
  }

  for (const taskKey of wanted) {
    for (const role of ["executor", "reviewer"] as const) {
      const hasRow = rows.some(
        (row) => row.taskKey === taskKey && row.role === role,
      );
      if (!hasRow) {
        rows.push(
          unprovenRow(
            taskKey,
            role,
            role === "executor"
              ? "no-physical-window-or-provenance"
              : "no-reviewer-physical-window-or-provenance",
            "unproven-no-task-bound-evidence",
          ),
        );
      }
    }
  }

  rows.sort((a, b) => {
    const taskCmp = a.taskKey.localeCompare(b.taskKey);
    if (taskCmp !== 0) {
      return taskCmp;
    }
    if (a.role !== b.role) {
      return a.role === "executor" ? -1 : 1;
    }
    return (a.logicalAttempt ?? 0) - (b.logicalAttempt ?? 0);
  });

  return {
    schemaVersion: "model-runtime-historical-audit/1",
    tasks: rows,
    evidenceRoots: [
      sessionsRoot,
      repositoryRoot,
      ...(storageRoot !== undefined ? [storageRoot] : []),
    ],
    modelInference: "not_invoked",
  };
}
