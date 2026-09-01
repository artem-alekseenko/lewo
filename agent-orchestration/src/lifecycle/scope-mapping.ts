/**
 * Workflow Execution → ExecutionScopeKey mapping for retention (TA013.3).
 *
 * ExecutionScopeKey = base32(sha256(namespace + "\\0" + workflowId + "\\0" + requestCorrelationId))
 *
 * Authority comes from the WorkflowExecutionStarted input payload only.
 * RunTaskWorkflow maps to its own RunTask scope.
 * CommitTaskWorkflow maps to the SOURCE RunTask ExecutionScopeKey — never a
 * CommitTask-local filesystem scope derived from the commit WorkflowId.
 */

import { decodeCommitTaskInput } from "../decode/commit.js";
import { decodeRunTaskWorkflowInput } from "../decode/input.js";
import { assertCommitWorkflowIdMatchesSourceRun } from "../pure/commit-workflow-id.js";
import { deriveExecutionScopeKey } from "../pure/execution-scope.js";
import {
  assertRunTaskWorkflowIdMatches,
  assertWorkflowIdMatchesKeys,
  WORKFLOW_ID_PREFIX,
} from "../pure/workflow-id.js";
import { DEVELOPMENT_RUN_TASK_WORKFLOW_ID_PREFIX } from "../pure/development-run-task-workflow-id.js";

export interface TemporalExecutionMappingInput {
  readonly namespace: string;
  readonly workflowId: string;
  readonly runId: string;
  readonly status: "open" | "closed";
  readonly historyJson: string;
  readonly closedAtUtc?: string | null;
  /**
   * @deprecated Not production authority. Ignored — derive via
   * deriveCommitAuthorityFromHistories() from TA011/TA012 Event History.
   */
  readonly commitAuthorityRequired?: boolean;
  /** Optional explicit type; otherwise read from WorkflowExecutionStarted. */
  readonly workflowType?: string;
}

export type ScopeMappingResult =
  | {
      ok: true;
      scopeKey: string;
      requestCorrelationId: string;
      workflowId: string;
      /** Temporal execution runId of THIS Workflow Execution (not source identity). */
      runId: string;
      /**
       * Canonical SOURCE first-execution run id.
       * - RunTaskWorkflow: Temporal firstExecutionRunId (=== runId; no ContinueAsNew)
       * - CommitTaskWorkflow: CommitTaskInput.sourceFirstExecutionRunId
       *   (NEVER the CommitTask execution's own runId)
       */
      sourceFirstExecutionRunId: string;
      status: "open" | "closed";
      closedAtUtc: string | null;
      commitAuthorityRequired: boolean;
      /**
       * Discriminated commit evidence when known; otherwise absent/none until
       * deriveCommitAuthorityFromHistories + applyCommitAuthorityToMappings.
       */
      commitAuthorityEvidence?:
        | "none"
        | "ready_for_commit_requires_hold"
        | "commit_in_progress_or_failed"
        | "canonical_commit_satisfied";
      workflowType: "RunTaskWorkflow" | "CommitTaskWorkflow";
      /** Temporal workflowId used only for identity checks — not for Commit scope. */
      temporalWorkflowId: string;
      /** WorkflowId fed into ExecutionScopeKey (RunTask id for both types). */
      scopeWorkflowId: string;
    }
  | { ok: false; reason: string };

export type WorkflowStartedPayload =
  | {
      ok: true;
      workflowType: "RunTaskWorkflow" | "CommitTaskWorkflow";
      input: unknown;
      /**
       * Temporal WorkflowExecutionStarted.firstExecutionRunId when present.
       * Authoritative chain-stable first-execution identity.
       */
      firstExecutionRunId: string | null;
    }
  | { ok: false; reason: string };

/**
 * Extract exactly the WorkflowExecutionStarted input contract (first payload).
 * Does NOT scan the rest of the history for requestCorrelationId.
 */
export function extractWorkflowExecutionStartedPayload(
  historyJson: string,
): WorkflowStartedPayload {
  let parsed: unknown;
  try {
    parsed = JSON.parse(historyJson);
  } catch {
    return { ok: false, reason: "history JSON parse failed" };
  }
  const events =
    parsed &&
    typeof parsed === "object" &&
    Array.isArray((parsed as { events?: unknown }).events)
      ? ((parsed as { events: unknown[] }).events)
      : null;
  if (!events) {
    return { ok: false, reason: "history missing events array" };
  }

  for (const ev of events) {
    if (!ev || typeof ev !== "object") continue;
    const started = (
      ev as {
        workflowExecutionStartedEventAttributes?: {
          workflowType?: { name?: string } | string;
          input?: { payloads?: { data?: string }[] };
        };
        eventType?: string;
      }
    ).workflowExecutionStartedEventAttributes;
    if (!started) continue;

    const typeRaw = started.workflowType;
    const typeName =
      typeof typeRaw === "string"
        ? typeRaw
        : typeRaw && typeof typeRaw === "object" && typeof typeRaw.name === "string"
          ? typeRaw.name
          : null;
    if (typeName !== "RunTaskWorkflow" && typeName !== "CommitTaskWorkflow") {
      return {
        ok: false,
        reason: `unsupported or unknown Workflow type for retention mapping: ${typeName ?? "<missing>"}`,
      };
    }

    const payloads = started.input?.payloads;
    if (!Array.isArray(payloads) || payloads.length === 0) {
      return {
        ok: false,
        reason: "WorkflowExecutionStarted missing input payloads",
      };
    }
    const first = payloads[0];
    if (!first || typeof first.data !== "string") {
      return {
        ok: false,
        reason: "WorkflowExecutionStarted input payload data missing",
      };
    }
    const decoded = tryDecodePayloadData(first.data);
    if (decoded === null || decoded === undefined) {
      return {
        ok: false,
        reason: "WorkflowExecutionStarted input payload decode failed",
      };
    }
    // Workflow args are typically a single object payload (not an args array).
    const input = Array.isArray(decoded) && decoded.length === 1 ? decoded[0] : decoded;
    const firstExecutionRaw = (started as { firstExecutionRunId?: unknown })
      .firstExecutionRunId;
    const firstExecutionRunId =
      typeof firstExecutionRaw === "string" && firstExecutionRaw.length > 0
        ? firstExecutionRaw
        : null;
    return {
      ok: true,
      workflowType: typeName,
      input,
      firstExecutionRunId,
    };
  }

  return {
    ok: false,
    reason: "WorkflowExecutionStarted event not found",
  };
}

function tryDecodePayloadData(data: string): unknown {
  try {
    const buf = Buffer.from(data, "base64");
    const text = buf.toString("utf8");
    try {
      return JSON.parse(text);
    } catch {
      const i = text.indexOf("{");
      if (i >= 0) {
        try {
          return JSON.parse(text.slice(i));
        } catch {
          return null;
        }
      }
      return null;
    }
  } catch {
    return null;
  }
}

/**
 * Parse standalone `lewo:v1:<repositoryKey>:<taskKey>` or campaign
 * `lewo:development-task:v1:<repositoryKey>:<planDigestHex>:<taskKey>`.
 */
export function parseRunTaskWorkflowId(
  workflowId: string,
): { repositoryKey: string; taskKey: string; planDigestHex?: string } | null {
  if (workflowId.startsWith(DEVELOPMENT_RUN_TASK_WORKFLOW_ID_PREFIX)) {
    const rest = workflowId.slice(DEVELOPMENT_RUN_TASK_WORKFLOW_ID_PREFIX.length);
    const firstSep = rest.indexOf(":");
    if (firstSep <= 0) return null;
    const repositoryKey = rest.slice(0, firstSep);
    const afterRepo = rest.slice(firstSep + 1);
    const secondSep = afterRepo.indexOf(":");
    if (secondSep !== 64) return null;
    const planDigestHex = afterRepo.slice(0, 64);
    const taskKey = afterRepo.slice(65);
    if (!/^[0-9a-f]{64}$/.test(planDigestHex)) return null;
    if (!repositoryKey || !taskKey) return null;
    return { repositoryKey, taskKey, planDigestHex };
  }
  if (!workflowId.startsWith(WORKFLOW_ID_PREFIX)) return null;
  const rest = workflowId.slice(WORKFLOW_ID_PREFIX.length);
  const i = rest.indexOf(":");
  if (i <= 0 || i === rest.length - 1) return null;
  return {
    repositoryKey: rest.slice(0, i),
    taskKey: rest.slice(i + 1),
  };
}

export function mapExecutionToScopeKey(
  input: TemporalExecutionMappingInput,
): ScopeMappingResult {
  if (!input.namespace || !input.workflowId) {
    return { ok: false, reason: "namespace/workflowId required" };
  }

  const started = extractWorkflowExecutionStartedPayload(input.historyJson);
  if (!started.ok) {
    return {
      ok: false,
      reason: `mapping failed for ${input.workflowId}/${input.runId}: ${started.reason}`,
    };
  }

  if (
    input.workflowType &&
    input.workflowType !== started.workflowType
  ) {
    return {
      ok: false,
      reason: `workflowType mismatch for ${input.workflowId}: listed=${input.workflowType} history=${started.workflowType}`,
    };
  }

  try {
    if (started.workflowType === "RunTaskWorkflow") {
      return mapRunTaskExecution(
        input,
        started.input,
        started.firstExecutionRunId,
      );
    }
    return mapCommitTaskExecution(input, started.input);
  } catch (e) {
    return {
      ok: false,
      reason: `mapping failed for ${input.workflowId}/${input.runId}: ${
        e instanceof Error ? e.message : String(e)
      }`,
    };
  }
}

/**
 * RunTaskWorkflow MUST NOT ContinueAsNew (TA011/TA012). Therefore the Temporal
 * execution runId equals firstExecutionRunId. When history carries an explicit
 * firstExecutionRunId, it MUST equal the listed runId or mapping fails closed.
 */
export const RUN_TASK_NO_CONTINUE_AS_NEW_INVARIANT =
  "RunTaskWorkflow must not ContinueAsNew; runId === firstExecutionRunId" as const;

function resolveRunTaskSourceFirstExecutionRunId(input: {
  runId: string;
  historyFirstExecutionRunId: string | null;
}): { ok: true; sourceFirstExecutionRunId: string } | { ok: false; reason: string } {
  if (
    input.historyFirstExecutionRunId &&
    input.historyFirstExecutionRunId !== input.runId
  ) {
    return {
      ok: false,
      reason: `${RUN_TASK_NO_CONTINUE_AS_NEW_INVARIANT}; history firstExecutionRunId=${input.historyFirstExecutionRunId} runId=${input.runId}`,
    };
  }
  return {
    ok: true,
    sourceFirstExecutionRunId:
      input.historyFirstExecutionRunId ?? input.runId,
  };
}

function mapRunTaskExecution(
  input: TemporalExecutionMappingInput,
  rawInput: unknown,
  historyFirstExecutionRunId: string | null,
): ScopeMappingResult {
  const decoded = decodeRunTaskWorkflowInput(rawInput);
  try {
    assertRunTaskWorkflowIdMatches({
      workflowId: input.workflowId,
      repositoryKey: decoded.repositoryKey,
      taskKey: decoded.taskKey,
      ...(decoded.taskDefinitionAuthority !== undefined
        ? { taskDefinitionAuthority: decoded.taskDefinitionAuthority }
        : {}),
    });
  } catch (e) {
    return {
      ok: false,
      reason: `RunTask workflowId inconsistent with input keys: ${
        e instanceof Error ? e.message : String(e)
      }`,
    };
  }
  const sourceId = resolveRunTaskSourceFirstExecutionRunId({
    runId: input.runId,
    historyFirstExecutionRunId,
  });
  if (!sourceId.ok) {
    return sourceId;
  }
  let scopeKey: string;
  try {
    scopeKey = deriveExecutionScopeKey({
      namespace: input.namespace,
      workflowId: input.workflowId,
      requestCorrelationId: decoded.requestCorrelationId,
    });
  } catch (e) {
    return {
      ok: false,
      reason: `ExecutionScopeKey derivation failed: ${
        e instanceof Error ? e.message : String(e)
      }`,
    };
  }
  return {
    ok: true,
    scopeKey,
    requestCorrelationId: decoded.requestCorrelationId,
    workflowId: input.workflowId,
    runId: input.runId,
    sourceFirstExecutionRunId: sourceId.sourceFirstExecutionRunId,
    status: input.status,
    closedAtUtc: input.closedAtUtc ?? null,
    // Placeholder — production must overwrite via deriveCommitAuthorityFromHistories.
    commitAuthorityRequired: false,
    commitAuthorityEvidence: "none",
    workflowType: "RunTaskWorkflow",
    temporalWorkflowId: input.workflowId,
    scopeWorkflowId: input.workflowId,
  };
}

function mapCommitTaskExecution(
  input: TemporalExecutionMappingInput,
  rawInput: unknown,
): ScopeMappingResult {
  const decoded = decodeCommitTaskInput(rawInput);
  const ready = decoded.readyForCommit;

  try {
    assertCommitWorkflowIdMatchesSourceRun(
      input.workflowId,
      decoded.sourceFirstExecutionRunId,
    );
  } catch (e) {
    return {
      ok: false,
      reason: `CommitTask workflowId inconsistent with sourceFirstExecutionRunId: ${
        e instanceof Error ? e.message : String(e)
      }`,
    };
  }

  const parsedSource = parseRunTaskWorkflowId(decoded.sourceWorkflowId);
  if (!parsedSource) {
    return {
      ok: false,
      reason: "CommitTask sourceWorkflowId is not a canonical RunTask workflowId",
    };
  }
  if (parsedSource.taskKey !== ready.taskKey) {
    return {
      ok: false,
      reason: "CommitTask sourceWorkflowId inconsistent with readyForCommit.taskKey",
    };
  }
  if (parsedSource.planDigestHex === undefined) {
    try {
      assertWorkflowIdMatchesKeys(
        decoded.sourceWorkflowId,
        parsedSource.repositoryKey,
        ready.taskKey,
      );
    } catch (e) {
      return {
        ok: false,
        reason: `CommitTask sourceWorkflowId inconsistent with readyForCommit.taskKey: ${
          e instanceof Error ? e.message : String(e)
        }`,
      };
    }
  } else if (
    decoded.sourceWorkflowId !==
    `${DEVELOPMENT_RUN_TASK_WORKFLOW_ID_PREFIX}${parsedSource.repositoryKey}:${parsedSource.planDigestHex}:${ready.taskKey}`
  ) {
    return {
      ok: false,
      reason: "CommitTask sourceWorkflowId campaign form mismatch",
    };
  }

  let expectedSourceScope: string;
  try {
    expectedSourceScope = deriveExecutionScopeKey({
      namespace: input.namespace,
      workflowId: decoded.sourceWorkflowId,
      requestCorrelationId: ready.requestCorrelationId,
    });
  } catch (e) {
    return {
      ok: false,
      reason: `source ExecutionScopeKey derivation failed: ${
        e instanceof Error ? e.message : String(e)
      }`,
    };
  }

  if (expectedSourceScope !== ready.executionScopeKey) {
    return {
      ok: false,
      reason:
        "readyForCommit.executionScopeKey does not match derived SOURCE RunTask scope",
    };
  }

  // Prove that deriving from the CommitTask Temporal workflowId would differ
  // (and must NOT be used). Soft check — if somehow equal, still use source.
  let commitLocalScope: string | null = null;
  try {
    commitLocalScope = deriveExecutionScopeKey({
      namespace: input.namespace,
      workflowId: input.workflowId,
      requestCorrelationId: ready.requestCorrelationId,
    });
  } catch {
    commitLocalScope = null;
  }
  if (commitLocalScope === expectedSourceScope) {
    return {
      ok: false,
      reason:
        "ambiguous: CommitTask-local scope equals source scope (identity collision)",
    };
  }

  return {
    ok: true,
    scopeKey: expectedSourceScope,
    requestCorrelationId: ready.requestCorrelationId,
    workflowId: decoded.sourceWorkflowId,
    // CommitTask Temporal execution runId — NOT source identity.
    runId: input.runId,
    // Exact SOURCE first-execution identity from CommitTaskInput (TA012).
    sourceFirstExecutionRunId: decoded.sourceFirstExecutionRunId,
    status: input.status,
    closedAtUtc: input.closedAtUtc ?? null,
    // Placeholder — production must overwrite via deriveCommitAuthorityFromHistories.
    commitAuthorityRequired: false,
    commitAuthorityEvidence: "none",
    workflowType: "CommitTaskWorkflow",
    temporalWorkflowId: input.workflowId,
    scopeWorkflowId: decoded.sourceWorkflowId,
  };
}

export type ProtectedScopeBuildResult =
  | {
      ok: true;
      openScopes: string[];
      closedScopes: {
        scopeKey: string;
        closedAtUtc: string;
        commitAuthorityRequired?: boolean;
      }[];
    }
  | { ok: false; reason: string };

/**
 * Build protected-scopes lists from mapped executions.
 *
 * Aggregation is per SOURCE ExecutionScopeKey (conservative):
 *   - if ANY relevant execution is open ⇒ scope is open/protected
 *   - otherwise closedFenceAt = MAX(all authoritative closedAtUtc values)
 *
 * RunTaskWorkflow + CommitTaskWorkflow mapping to the same ExecutionScopeKey
 * is expected — not an ambiguity. Fail closed only on contradictory source
 * identity/collision (same temporal identity claiming different scopes, or
 * malformed closedAt).
 *
 * Missing mapping ⇒ fail closed.
 */
export function buildProtectedScopesFromMappings(
  mappings: readonly ScopeMappingResult[],
): ProtectedScopeBuildResult {
  const open = new Map<string, string>(); // scopeKey -> first open identity
  const closed = new Map<
    string,
    {
      closedAtUtc: string;
      commitAuthorityRequired: boolean;
      /** scopeWorkflowId identity that owns this source scope */
      scopeWorkflowId: string;
      sources: Set<string>;
    }
  >();
  /** Detect contradictory claims: temporal id → scopeKey */
  const temporalToScope = new Map<string, string>();

  for (const m of mappings) {
    if (!m.ok) {
      return { ok: false, reason: m.reason };
    }
    const source = `${m.temporalWorkflowId}/${m.runId}`;
    const prevScope = temporalToScope.get(source);
    if (prevScope && prevScope !== m.scopeKey) {
      return {
        ok: false,
        reason: `contradictory source identity/collision for ${source}`,
      };
    }
    temporalToScope.set(source, m.scopeKey);

    if (m.status === "open") {
      const prev = open.get(m.scopeKey);
      if (prev && prev !== source) {
        // Multiple open executions for one source scope are allowed
        // (e.g. open RunTask + open CommitTask) — keep first marker.
        open.set(m.scopeKey, prev);
      } else {
        open.set(m.scopeKey, source);
      }
      continue;
    }
    if (!m.closedAtUtc) {
      return {
        ok: false,
        reason: `closed execution ${source} missing closedAtUtc`,
      };
    }
    const closedMs = Date.parse(m.closedAtUtc);
    if (!Number.isFinite(closedMs)) {
      return {
        ok: false,
        reason: `closed execution ${source} malformed closedAtUtc`,
      };
    }
    const prev = closed.get(m.scopeKey);
    if (prev) {
      if (prev.scopeWorkflowId !== m.scopeWorkflowId) {
        return {
          ok: false,
          reason: `contradictory source identity/collision for scope ${m.scopeKey}`,
        };
      }
      // Retention clock starts from the LATEST relevant close, not the earliest.
      const newer =
        closedMs > Date.parse(prev.closedAtUtc)
          ? m.closedAtUtc
          : prev.closedAtUtc;
      prev.sources.add(source);
      closed.set(m.scopeKey, {
        closedAtUtc: newer,
        commitAuthorityRequired:
          prev.commitAuthorityRequired || m.commitAuthorityRequired,
        scopeWorkflowId: prev.scopeWorkflowId,
        sources: prev.sources,
      });
      continue;
    }
    closed.set(m.scopeKey, {
      closedAtUtc: m.closedAtUtc,
      commitAuthorityRequired: m.commitAuthorityRequired,
      scopeWorkflowId: m.scopeWorkflowId,
      sources: new Set([source]),
    });
  }

  // Open wins: scopes with any open execution are protected as open.
  // closedFenceAt is still recorded only for scopes with no open member.
  const closedScopes = [...closed.entries()]
    .filter(([scopeKey]) => !open.has(scopeKey))
    .map(([scopeKey, v]) => ({
      scopeKey,
      closedAtUtc: v.closedAtUtc,
      ...(v.commitAuthorityRequired ? { commitAuthorityRequired: true } : {}),
    }))
    .sort((a, b) =>
      a.scopeKey < b.scopeKey ? -1 : a.scopeKey > b.scopeKey ? 1 : 0,
    );

  return {
    ok: true,
    openScopes: [...open.keys()].sort(),
    closedScopes,
  };
}
