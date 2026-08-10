/**
 * Authenticated Temporal Event History corpus acquisition for production
 * replay gates (TA013.3).
 *
 * Production authority: Temporal admin/operator mTLS via injectable CLI.
 * Tests inject a fake TemporalAdminCli — never silently skip enumeration.
 *
 * Closed executions MUST carry Temporal-observed closedAtUtc. Never invent
 * placeholder timestamps; never age retention from local mtime or gate time.
 *
 * Enumeration MUST prove completeness. A finite `--limit` alone is never proof
 * that there are only N executions. Cap-reached without a terminal page token
 * (or strict under-cap for the bounded CLI path) ⇒ enumeration_incomplete.
 */

import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { assertEventHistorySafe } from "../replay/event-history-safety.js";
import { assertNotSymlink } from "./retention.js";

export interface TemporalExecutionRef {
  readonly workflowId: string;
  readonly runId: string;
  readonly workflowType: string;
  readonly status: "open" | "closed";
  /**
   * Temporal-observed close time (ISO-8601 / RFC3339). Required for closed
   * executions used in protected-scope generation. Always null for open.
   */
  readonly closedAtUtc: string | null;
}

/** Default hard cap when pinned Temporal CLI cannot expose page tokens. */
export const DEFAULT_ENUMERATION_HARD_CAP = 100_000;

/** Preferred page size when paginating via injectable page fetchers / tests. */
export const DEFAULT_ENUMERATION_PAGE_SIZE = 1_000;

export interface EnumerationEvidence {
  readonly complete: boolean;
  readonly pagesFetched: number;
  readonly executionsEnumerated: number;
  readonly hardCap: number;
  readonly mode: "paginated" | "bounded_hard_cap";
  readonly reason?: string;
}

export interface EnumeratedExecutions {
  readonly executions: readonly TemporalExecutionRef[];
  readonly evidence: EnumerationEvidence;
}

export interface EnumerationPage {
  readonly executions: readonly TemporalExecutionRef[];
  /** Null/absent on the authoritative terminal page. Empty string is malformed. */
  readonly nextPageToken: string | null;
}

export interface TemporalAdminCli {
  listOpenExecutions(namespace: string): EnumeratedExecutions;
  listClosedRetainedExecutions(namespace: string): EnumeratedExecutions;
  fetchHistory(
    namespace: string,
    workflowId: string,
    runId: string,
  ): string;
  /** Authoritative describe for close time when list JSON omits it. */
  describeExecution?(
    namespace: string,
    workflowId: string,
    runId: string,
  ): { closedAtUtc: string | null; status: "open" | "closed" };
}

export type CorpusAcquisitionResult =
  | {
      ok: true;
      executions: readonly TemporalExecutionRef[];
      writtenFiles: readonly string[];
      bootstrapEmpty: boolean;
      enumeration: {
        open: EnumerationEvidence;
        closed: EnumerationEvidence;
      };
    }
  | { ok: false; reason: string };

const LEWO_WORKFLOW_TYPES = new Set([
  "RunTaskWorkflow",
  "CommitTaskWorkflow",
]);

export function isLewoWorkflowType(workflowType: string): boolean {
  return LEWO_WORKFLOW_TYPES.has(workflowType);
}

function executionKey(e: TemporalExecutionRef): string {
  return `${e.workflowId}/${e.runId}`;
}

/**
 * Exhaustive page-token enumeration contract.
 *
 * list page → validate → continuation → next page → … → terminal page.
 * Never interpret "received N rows" alone as proof of completeness.
 */
export function enumerateExhaustively(input: {
  fetchPage: (pageToken: string | null) => EnumerationPage;
  hardCap: number;
  /** When true, duplicate workflowId/runId keeps the first sighting. */
  dedupeItems?: boolean;
}): EnumeratedExecutions {
  const hardCap = input.hardCap;
  if (!Number.isInteger(hardCap) || hardCap <= 0) {
    return {
      executions: [],
      evidence: {
        complete: false,
        pagesFetched: 0,
        executionsEnumerated: 0,
        hardCap,
        mode: "paginated",
        reason: "enumeration_incomplete: invalid hardCap",
      },
    };
  }

  const out: TemporalExecutionRef[] = [];
  const seenKeys = new Set<string>();
  const seenTokens = new Set<string>();
  let pagesFetched = 0;
  let pageToken: string | null = null;

  for (;;) {
    let page: EnumerationPage;
    try {
      page = input.fetchPage(pageToken);
    } catch (e) {
      return {
        executions: [],
        evidence: {
          complete: false,
          pagesFetched,
          executionsEnumerated: out.length,
          hardCap,
          mode: "paginated",
          reason: `enumeration_incomplete: page fetch failure: ${
            e instanceof Error ? e.message : String(e)
          }`,
        },
      };
    }

    pagesFetched += 1;
    if (!page || !Array.isArray(page.executions)) {
      return {
        executions: [],
        evidence: {
          complete: false,
          pagesFetched,
          executionsEnumerated: out.length,
          hardCap,
          mode: "paginated",
          reason: "enumeration_incomplete: malformed page",
        },
      };
    }

    // Empty string continuation is never a valid token.
    if (page.nextPageToken === "") {
      return {
        executions: [],
        evidence: {
          complete: false,
          pagesFetched,
          executionsEnumerated: out.length,
          hardCap,
          mode: "paginated",
          reason: "enumeration_incomplete: malformed continuation token",
        },
      };
    }

    for (const exec of page.executions) {
      if (!exec || typeof exec !== "object") {
        return {
          executions: [],
          evidence: {
            complete: false,
            pagesFetched,
            executionsEnumerated: out.length,
            hardCap,
            mode: "paginated",
            reason: "enumeration_incomplete: malformed execution row",
          },
        };
      }
      const key = executionKey(exec);
      if (seenKeys.has(key)) {
        if (input.dedupeItems === false) {
          return {
            executions: [],
            evidence: {
              complete: false,
              pagesFetched,
              executionsEnumerated: out.length,
              hardCap,
              mode: "paginated",
              reason: `enumeration_incomplete: duplicate execution ${key}`,
            },
          };
        }
        continue;
      }
      seenKeys.add(key);
      out.push(exec);
      if (out.length > hardCap) {
        return {
          executions: [],
          evidence: {
            complete: false,
            pagesFetched,
            executionsEnumerated: out.length,
            hardCap,
            mode: "paginated",
            reason:
              "enumeration_incomplete: hard cap exceeded without completeness proof",
          },
        };
      }
    }

    if (page.nextPageToken == null) {
      // Authoritative terminal page (including zero-result bootstrap).
      return {
        executions: out,
        evidence: {
          complete: true,
          pagesFetched,
          executionsEnumerated: out.length,
          hardCap,
          mode: "paginated",
        },
      };
    }

    if (seenTokens.has(page.nextPageToken)) {
      return {
        executions: [],
        evidence: {
          complete: false,
          pagesFetched,
          executionsEnumerated: out.length,
          hardCap,
          mode: "paginated",
          reason: "enumeration_incomplete: duplicate page token",
        },
      };
    }
    seenTokens.add(page.nextPageToken);

    if (out.length >= hardCap) {
      return {
        executions: [],
        evidence: {
          complete: false,
          pagesFetched,
          executionsEnumerated: out.length,
          hardCap,
          mode: "paginated",
          reason:
            "enumeration_incomplete: hard cap reached without completeness proof",
        },
      };
    }

    pageToken = page.nextPageToken;
  }
}

/**
 * Fail-closed bounded alternative when the pinned CLI cannot expose page tokens.
 * Completeness authority is the RAW row count under `--limit hardCap`.
 * Evaluate `rawRows.length >= hardCap => incomplete` BEFORE dedupe.
 * Receiving exactly hardCap raw rows is NEVER proof of completeness — even when
 * dedupe would shrink the set below the cap.
 */
export function finalizeBoundedEnumeration(
  executions: readonly TemporalExecutionRef[],
  hardCap: number,
): EnumeratedExecutions {
  if (!Number.isInteger(hardCap) || hardCap <= 0) {
    return {
      executions: [],
      evidence: {
        complete: false,
        pagesFetched: 0,
        executionsEnumerated: 0,
        hardCap,
        mode: "bounded_hard_cap",
        reason: "enumeration_incomplete: invalid hardCap",
      },
    };
  }
  // RAW cap check BEFORE dedupe / duplicate validation.
  if (executions.length >= hardCap) {
    return {
      executions: [],
      evidence: {
        complete: false,
        pagesFetched: 1,
        executionsEnumerated: executions.length,
        hardCap,
        mode: "bounded_hard_cap",
        reason:
          "enumeration_incomplete: hard cap reached without completeness proof",
      },
    };
  }
  const seen = new Set<string>();
  const deduped: TemporalExecutionRef[] = [];
  for (const e of executions) {
    const key = executionKey(e);
    if (seen.has(key)) continue;
    seen.add(key);
    deduped.push(e);
  }
  return {
    executions: deduped,
    evidence: {
      complete: true,
      pagesFetched: 1,
      executionsEnumerated: deduped.length,
      hardCap,
      mode: "bounded_hard_cap",
    },
  };
}

/**
 * Extract the raw executions array from Temporal CLI list JSON WITHOUT
 * dropping/validating rows. Used so the hard-cap completeness check sees the
 * true returned row count before malformed-row rejection.
 */
export function extractRawWorkflowListRows(stdout: string): unknown[] {
  const trimmed = stdout.trim();
  if (!trimmed) return [];
  let parsed: unknown;
  try {
    parsed = JSON.parse(trimmed);
  } catch {
    throw new Error("workflow list JSON parse failed");
  }
  if (Array.isArray(parsed)) return parsed;
  if (
    parsed &&
    typeof parsed === "object" &&
    Array.isArray((parsed as { executions?: unknown }).executions)
  ) {
    return (parsed as { executions: unknown[] }).executions;
  }
  throw new Error("workflow list missing executions array");
}

/**
 * Conservative protected corpus: all open LEWO executions + all retained
 * closed LEWO executions still inside namespace retention.
 */
export function selectProtectedCorpus(
  open: readonly TemporalExecutionRef[],
  closedRetained: readonly TemporalExecutionRef[],
): TemporalExecutionRef[] {
  const map = new Map<string, TemporalExecutionRef>();
  for (const e of [...open, ...closedRetained]) {
    if (!isLewoWorkflowType(e.workflowType)) continue;
    map.set(executionKey(e), e);
  }
  return [...map.values()].sort((a, b) =>
    executionKey(a) < executionKey(b)
      ? -1
      : executionKey(a) > executionKey(b)
        ? 1
        : 0,
  );
}

export function historyFileName(execution: TemporalExecutionRef): string {
  const safeWf = execution.workflowId.replace(/[^A-Za-z0-9._-]+/g, "_");
  const safeRun = execution.runId.replace(/[^A-Za-z0-9._-]+/g, "_");
  return `live-${execution.workflowType}-${safeWf}-${safeRun}.history.json`;
}

/**
 * Parse Temporal close time from list/describe JSON fields.
 * Returns null when absent; throws never — callers fail closed.
 */
export function parseTemporalCloseTime(value: unknown): string | null {
  if (value == null) return null;
  if (typeof value === "string") {
    const trimmed = value.trim();
    if (!trimmed) return null;
    const ms = Date.parse(trimmed);
    if (!Number.isFinite(ms)) return null;
    return new Date(ms).toISOString();
  }
  if (typeof value === "object") {
    const o = value as Record<string, unknown>;
    // protobuf Timestamp JSON: { seconds, nanos } or google.protobuf style
    if (typeof o.seconds === "number" || typeof o.seconds === "string") {
      const sec = Number(o.seconds);
      if (!Number.isFinite(sec)) return null;
      const nanos = typeof o.nanos === "number" ? o.nanos : 0;
      return new Date(sec * 1000 + Math.floor(nanos / 1e6)).toISOString();
    }
    if (typeof o.time === "string") return parseTemporalCloseTime(o.time);
  }
  return null;
}

/**
 * Extract closedAtUtc from a workflow list/describe row.
 */
export function extractClosedAtFromExecutionRow(
  row: Record<string, unknown>,
): string | null {
  const candidates = [
    row.closeTime,
    row.closedAt,
    row.closedAtUtc,
    row.closeTimeUtc,
    (row.workflowExecutionInfo as Record<string, unknown> | undefined)?.closeTime,
    (row.workflowExecutionInfo as Record<string, unknown> | undefined)?.closeTime,
    (row.executionInfo as Record<string, unknown> | undefined)?.closeTime,
  ];
  for (const c of candidates) {
    const parsed = parseTemporalCloseTime(c);
    if (parsed) return parsed;
  }
  return null;
}

/**
 * Structured task-queue describe poller presence.
 * Empty Pollers / pollers arrays ⇒ unavailable. Malformed ⇒ unavailable.
 * Plaintext "poller" substring alone is NOT authority.
 */
export function taskQueueHasMatchingPoller(describeOutput: string): {
  ok: true;
  present: boolean;
  pollerCount: number;
} | { ok: false; reason: string } {
  const trimmed = describeOutput.trim();
  if (!trimmed) {
    return { ok: false, reason: "empty task-queue describe output" };
  }

  // Prefer JSON object/array forms from --output json.
  let parsed: unknown = null;
  try {
    parsed = JSON.parse(trimmed);
  } catch {
    // Some CLI versions emit a JSON object after a text header — try last `{…}`.
    const brace = trimmed.indexOf("{");
    if (brace >= 0) {
      try {
        parsed = JSON.parse(trimmed.slice(brace));
      } catch {
        parsed = null;
      }
    }
  }

  if (parsed && typeof parsed === "object") {
    const pollers = collectPollerArrays(parsed);
    if (pollers === null) {
      return { ok: false, reason: "task-queue describe missing pollers field" };
    }
    const count = pollers.length;
    return { ok: true, present: count > 0, pollerCount: count };
  }

  // Structured text form: "Pollers: []" / "Pollers: [...]"
  const pollersLine = trimmed.match(/Pollers?\s*:\s*(\[[\s\S]*?\])/i);
  if (pollersLine) {
    try {
      const arr = JSON.parse(pollersLine[1]!);
      if (!Array.isArray(arr)) {
        return { ok: false, reason: "Pollers value is not an array" };
      }
      return { ok: true, present: arr.length > 0, pollerCount: arr.length };
    } catch {
      return { ok: false, reason: "Pollers array parse failed" };
    }
  }

  return {
    ok: false,
    reason: "unrecognized task-queue describe format (no structured pollers)",
  };
}

function collectPollerArrays(value: unknown): unknown[] | null {
  if (!value || typeof value !== "object") return null;
  const o = value as Record<string, unknown>;
  for (const key of ["pollers", "Pollers", "pollerInfos", "pollerInfo"]) {
    if (key in o) {
      const v = o[key];
      if (Array.isArray(v)) return v;
      return null;
    }
  }
  // Nested taskQueueStatus / describeTaskQueueResponse shapes
  for (const nestKey of [
    "taskQueueStatus",
    "desc",
    "pollersInfo",
    "data",
  ]) {
    if (nestKey in o) {
      const nested = collectPollerArrays(o[nestKey]);
      if (nested !== null) return nested;
    }
  }
  return null;
}

/**
 * Enumerate + fetch into a root-protected temporary directory.
 * Fail closed on incomplete/ambiguous enumeration or fetch/validation errors.
 * Zero histories is only OK when Temporal authoritatively returned empty sets.
 * acquireLiveCorpus succeeds ONLY when enumeration evidence is complete.
 */
export function acquireLiveCorpus(input: {
  admin: TemporalAdminCli;
  namespace: string;
  destDir: string;
  mode?: number;
}): CorpusAcquisitionResult {
  let openEnum: EnumeratedExecutions;
  let closedEnum: EnumeratedExecutions;
  try {
    openEnum = input.admin.listOpenExecutions(input.namespace);
    closedEnum = input.admin.listClosedRetainedExecutions(input.namespace);
  } catch (e) {
    return {
      ok: false,
      reason: `Temporal enumeration failed: ${e instanceof Error ? e.message : String(e)}`,
    };
  }
  if (
    !openEnum ||
    !closedEnum ||
    !Array.isArray(openEnum.executions) ||
    !Array.isArray(closedEnum.executions) ||
    !openEnum.evidence ||
    !closedEnum.evidence
  ) {
    return { ok: false, reason: "Temporal enumeration returned non-array" };
  }
  if (!openEnum.evidence.complete) {
    return {
      ok: false,
      reason:
        openEnum.evidence.reason ??
        "enumeration_incomplete: open executions not authoritatively complete",
    };
  }
  if (!closedEnum.evidence.complete) {
    return {
      ok: false,
      reason:
        closedEnum.evidence.reason ??
        "enumeration_incomplete: closed executions not authoritatively complete",
    };
  }

  const open = openEnum.executions;
  const closed = closedEnum.executions;

  // Enforce close-time contract before writing histories.
  for (const e of open) {
    if (e.closedAtUtc != null) {
      return {
        ok: false,
        reason: `open execution ${e.workflowId}/${e.runId} must not carry closedAtUtc`,
      };
    }
  }
  for (const e of closed) {
    if (!e.closedAtUtc || !Number.isFinite(Date.parse(e.closedAtUtc))) {
      return {
        ok: false,
        reason: `closed execution ${e.workflowId}/${e.runId} missing/malformed Temporal closedAtUtc`,
      };
    }
  }

  const selected = selectProtectedCorpus(open, closed);
  fs.mkdirSync(input.destDir, { recursive: true, mode: input.mode ?? 0o700 });
  const written: string[] = [];

  for (const exec of selected) {
    let raw: string;
    try {
      raw = input.admin.fetchHistory(
        input.namespace,
        exec.workflowId,
        exec.runId,
      );
    } catch (e) {
      return {
        ok: false,
        reason: `fetch history failed for ${exec.workflowId}/${exec.runId}: ${
          e instanceof Error ? e.message : String(e)
        }`,
      };
    }
    if (!raw || typeof raw !== "string") {
      return {
        ok: false,
        reason: `empty/ambiguous history for ${exec.workflowId}/${exec.runId}`,
      };
    }
    try {
      assertEventHistorySafe(raw);
    } catch (e) {
      return {
        ok: false,
        reason: `unsafe live history ${exec.workflowId}/${exec.runId}: ${
          e instanceof Error ? e.message : String(e)
        }`,
      };
    }
    const name = historyFileName(exec);
    const abs = path.join(input.destDir, name);
    fs.writeFileSync(abs, raw, { mode: 0o600 });
    written.push(name);
  }

  return {
    ok: true,
    executions: selected,
    writtenFiles: written.sort(),
    bootstrapEmpty: selected.length === 0,
    enumeration: {
      open: openEnum.evidence,
      closed: closedEnum.evidence,
    },
  };
}

export function removeLiveCorpusDir(dir: string): void {
  if (!dir || !fs.existsSync(dir)) return;
  assertNotSymlink(dir);
  fs.rmSync(dir, { recursive: true, force: false });
}

function resolveEnumerationHardCap(): number {
  const raw = process.env.LEWO_TEMPORAL_ENUMERATION_HARD_CAP;
  if (raw == null || raw === "") return DEFAULT_ENUMERATION_HARD_CAP;
  const n = Number(raw);
  if (!Number.isInteger(n) || n <= 0) return DEFAULT_ENUMERATION_HARD_CAP;
  return n;
}

/**
 * Production Temporal admin CLI via `docker compose … admin-tools` (mTLS).
 * Override with LEWO_TEMPORAL_ADMIN_CLI for tests / alternate wrappers.
 *
 * Pinned Temporal CLI 1.31.x exposes --limit / --page-size but NOT a reliable
 * continuation/page-token flag. Production therefore uses the fail-closed
 * bounded hard-cap contract: complete iff returned rows < hardCap.
 */
export function createComposeTemporalAdminCli(input: {
  composeFile: string;
  composeProject: string;
  address?: string;
  tlsArgs?: string[];
  hardCap?: number;
  /** Injectable runner for deterministic tests. */
  run?: (argv: string[]) => { status: number; stdout: string; stderr: string };
}): TemporalAdminCli {
  const address = input.address ?? "temporal:7233";
  const hardCap = input.hardCap ?? resolveEnumerationHardCap();
  const tlsArgs = input.tlsArgs ?? [
    "--tls-ca-path",
    "/run/lewo-tls/ca.pem",
    "--tls-cert-path",
    "/run/lewo-tls/clients/admin/cert.pem",
    "--tls-key-path",
    "/run/lewo-tls/clients/admin/key.pem",
    "--tls-server-name",
    "temporal-frontend",
  ];

  const run =
    input.run ??
    ((argv: string[]) => {
      const r = spawnSync(argv[0]!, argv.slice(1), { encoding: "utf8" });
      return {
        status: r.status ?? 2,
        stdout: r.stdout ?? "",
        stderr: r.stderr ?? "",
      };
    });

  const base = (): string[] => {
    if (process.env.LEWO_TEMPORAL_ADMIN_CLI) {
      return [process.env.LEWO_TEMPORAL_ADMIN_CLI];
    }
    const envFile =
      process.env.LEWO_TEMPORAL_RUNTIME_IMAGES_ENV ??
      "/var/lib/lewo-agent-orchestration/temporal/runtime-images.env";
    // Always bind Compose image authority explicitly — never depend on PWD/.env.
    return [
      "docker",
      "compose",
      "--env-file",
      envFile,
      "-f",
      input.composeFile,
      "-p",
      input.composeProject,
      "--profile",
      "admin",
      "run",
      "--rm",
      "--entrypoint",
      "temporal",
      "admin-tools",
    ];
  };

  const invoke = (args: string[]): string => {
    const argv = [...base(), ...args, "--address", address, ...tlsArgs];
    if (!process.env.LEWO_TEMPORAL_ADMIN_CLI) {
      const envFile = argv[argv.indexOf("--env-file") + 1];
      if (!envFile || (!fs.existsSync(envFile) && !input.run)) {
        throw new Error(`runtime-images.env missing: ${envFile ?? "<empty>"}`);
      }
    }
    const r = run(argv);
    if (r.status !== 0) {
      throw new Error(
        `temporal admin CLI failed (rc=${r.status}): ${r.stderr || r.stdout}`,
      );
    }
    return r.stdout;
  };

  const describeCloseTime = (
    namespace: string,
    workflowId: string,
    runId: string,
  ): string => {
    const stdout = invoke([
      "workflow",
      "describe",
      "--namespace",
      namespace,
      "--workflow-id",
      workflowId,
      "--run-id",
      runId,
      "--output",
      "json",
    ]);
    let parsed: unknown;
    try {
      parsed = JSON.parse(stdout.trim());
    } catch {
      throw new Error(
        `workflow describe JSON parse failed for ${workflowId}/${runId}`,
      );
    }
    if (!parsed || typeof parsed !== "object") {
      throw new Error(`ambiguous workflow describe for ${workflowId}/${runId}`);
    }
    const closedAt = extractClosedAtFromExecutionRow(
      parsed as Record<string, unknown>,
    );
    if (!closedAt) {
      throw new Error(
        `workflow describe missing close time for ${workflowId}/${runId}`,
      );
    }
    return closedAt;
  };

  const parseListRow = (
    row: unknown,
    status: "open" | "closed",
    namespace: string,
  ): TemporalExecutionRef => {
    if (!row || typeof row !== "object") {
      throw new Error("ambiguous workflow list row");
    }
    const r = row as Record<string, unknown>;
    const workflowId =
      (typeof r.workflowId === "string" && r.workflowId) ||
      (typeof r.execution === "object" &&
      r.execution &&
      typeof (r.execution as { workflowId?: string }).workflowId === "string"
        ? (r.execution as { workflowId: string }).workflowId
        : null);
    const runId =
      (typeof r.runId === "string" && r.runId) ||
      (typeof r.execution === "object" &&
      r.execution &&
      typeof (r.execution as { runId?: string }).runId === "string"
        ? (r.execution as { runId: string }).runId
        : null);
    const workflowType =
      (typeof r.type === "string" && r.type) ||
      (typeof r.workflowType === "string" && r.workflowType) ||
      (typeof r.type === "object" &&
      r.type &&
      typeof (r.type as { name?: string }).name === "string"
        ? (r.type as { name: string }).name
        : null);
    if (!workflowId || !runId || !workflowType) {
      throw new Error("ambiguous workflow list fields");
    }
    let closedAtUtc: string | null = null;
    if (status === "closed") {
      closedAtUtc = extractClosedAtFromExecutionRow(r);
      if (!closedAtUtc) {
        // Authoritative describe when list omits trustworthy close time.
        closedAtUtc = describeCloseTime(namespace, workflowId, runId);
      }
      if (!closedAtUtc || !Number.isFinite(Date.parse(closedAtUtc))) {
        throw new Error(
          `closed execution ${workflowId}/${runId} missing Temporal close time`,
        );
      }
    }
    return {
      workflowId,
      runId,
      workflowType,
      status,
      closedAtUtc,
    };
  };

  const listBounded = (
    namespace: string,
    query: string,
    status: "open" | "closed",
  ): EnumeratedExecutions => {
    const stdout = invoke([
      "workflow",
      "list",
      "--namespace",
      namespace,
      "--query",
      query,
      "--limit",
      String(hardCap),
      "--page-size",
      String(Math.min(DEFAULT_ENUMERATION_PAGE_SIZE, hardCap)),
      "--output",
      "json",
    ]);
    // RAW row count under --limit hardCap — BEFORE malformed-row drops/dedupe.
    const rawRows = extractRawWorkflowListRows(stdout);
    if (rawRows.length >= hardCap) {
      return {
        executions: [],
        evidence: {
          complete: false,
          pagesFetched: 1,
          executionsEnumerated: rawRows.length,
          hardCap,
          mode: "bounded_hard_cap",
          reason:
            "enumeration_incomplete: hard cap reached without completeness proof",
        },
      };
    }
    const parsed = rawRows.map((row) => parseListRow(row, status, namespace));
    return finalizeBoundedEnumeration(parsed, hardCap);
  };

  return {
    listOpenExecutions(namespace: string) {
      // Pinned Temporal CLI 1.31.x: open/closed are query filters, not --open/--closed.
      return listBounded(namespace, 'ExecutionStatus="Running"', "open");
    },
    listClosedRetainedExecutions(namespace: string) {
      return listBounded(namespace, 'ExecutionStatus!="Running"', "closed");
    },
    fetchHistory(namespace: string, workflowId: string, runId: string) {
      return invoke([
        "workflow",
        "show",
        "--namespace",
        namespace,
        "--workflow-id",
        workflowId,
        "--run-id",
        runId,
        "--output",
        "json",
      ]);
    },
    describeExecution(namespace, workflowId, runId) {
      const closedAtUtc = describeCloseTime(namespace, workflowId, runId);
      return { closedAtUtc, status: "closed" };
    },
  };
}

/** In-memory fake for deterministic integration tests. */
export function createFakeTemporalAdminCli(input: {
  open?: TemporalExecutionRef[];
  closed?: TemporalExecutionRef[];
  /** Multi-page open enumeration (preferred exhaustive contract tests). */
  openPages?: EnumerationPage[];
  closedPages?: EnumerationPage[];
  histories?: Record<string, string>;
  failList?: boolean | string;
  failFetchIds?: readonly string[];
  hardCap?: number;
  /** Force bounded incomplete when arrays are used (length treated as >= cap). */
  forceIncomplete?: boolean;
}): TemporalAdminCli {
  const hardCap = input.hardCap ?? DEFAULT_ENUMERATION_HARD_CAP;
  const key = (wf: string, run: string) => `${wf}/${run}`;
  const normalize = (
    e: TemporalExecutionRef,
    status: "open" | "closed",
  ): TemporalExecutionRef => ({
    workflowId: e.workflowId,
    runId: e.runId,
    workflowType: e.workflowType,
    status,
    closedAtUtc: status === "open" ? null : (e.closedAtUtc ?? null),
  });

  const fromPages = (
    pages: EnumerationPage[] | undefined,
    flat: TemporalExecutionRef[] | undefined,
    status: "open" | "closed",
  ): EnumeratedExecutions => {
    if (input.failList) {
      throw new Error(
        typeof input.failList === "string" ? input.failList : "list failed",
      );
    }
    if (pages) {
      let idx = 0;
      return enumerateExhaustively({
        hardCap,
        fetchPage(token) {
          if (idx >= pages.length) {
            throw new Error("page fetch beyond supplied pages");
          }
          if (idx === 0 && token !== null) {
            throw new Error("first page must use null token");
          }
          if (idx > 0) {
            const prev = pages[idx - 1]!;
            if (prev.nextPageToken !== token) {
              throw new Error("continuation token mismatch");
            }
          }
          const page = pages[idx++]!;
          return {
            executions: page.executions.map((e) => normalize(e, status)),
            nextPageToken: page.nextPageToken,
          };
        },
      });
    }
    const list = (flat ?? []).map((e) => normalize(e, status));
    if (input.forceIncomplete) {
      return {
        executions: [],
        evidence: {
          complete: false,
          pagesFetched: 1,
          executionsEnumerated: list.length,
          hardCap: list.length > 0 ? list.length : hardCap,
          mode: "bounded_hard_cap",
          reason:
            "enumeration_incomplete: hard cap reached without completeness proof",
        },
      };
    }
    return finalizeBoundedEnumeration(list, hardCap);
  };

  return {
    listOpenExecutions() {
      return fromPages(input.openPages, input.open, "open");
    },
    listClosedRetainedExecutions() {
      return fromPages(input.closedPages, input.closed, "closed");
    },
    fetchHistory(_ns, workflowId, runId) {
      const k = key(workflowId, runId);
      if (input.failFetchIds?.includes(k)) {
        throw new Error(`fetch failed for ${k}`);
      }
      const h = input.histories?.[k];
      if (h === undefined) {
        throw new Error(`no history fixture for ${k}`);
      }
      return h;
    },
  };
}
