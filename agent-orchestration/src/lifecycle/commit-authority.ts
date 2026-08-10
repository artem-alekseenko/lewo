/**
 * Derive retention commit-hold authority from canonical TA011/TA012 histories.
 *
 * Never accept caller-supplied `commitAuthorityRequired` as production authority.
 * Reuses decodeRunTaskResult / decodeCommitTaskResult / decodeCommitTaskInput.
 *
 * Evidence is a discriminated transition — never overload boolean `false` to mean
 * both "no evidence in this observation" and "canonical commit satisfied".
 */

import { decodeCommitTaskInput, decodeCommitTaskResult } from "../decode/commit.js";
import { decodeRunTaskResult } from "../decode/results.js";
import type { ScopeMappingResult } from "./scope-mapping.js";
import { extractWorkflowExecutionStartedPayload } from "./scope-mapping.js";

export type WorkflowTerminalKind =
  | "completed"
  | "failed"
  | "canceled"
  | "terminated"
  | "timed_out"
  | "continued_as_new"
  | "open";

export type WorkflowTerminalExtraction =
  | {
      ok: true;
      kind: "completed";
      result: unknown;
    }
  | {
      ok: true;
      kind: Exclude<WorkflowTerminalKind, "completed" | "open">;
    }
  | { ok: true; kind: "open" }
  | { ok: false; reason: string };

/**
 * Discriminated commit-authority evidence for one scope in one Temporal corpus
 * observation. Ledger semantics:
 *   none                         → preserve previous commit-hold state
 *   ready_for_commit_requires_hold → hold = true
 *   commit_in_progress_or_failed → hold = true
 *   canonical_commit_satisfied   → hold = false
 */
export type CommitAuthorityEvidence =
  | "none"
  | "ready_for_commit_requires_hold"
  | "commit_in_progress_or_failed"
  | "canonical_commit_satisfied";

export function commitAuthorityEvidenceRequiresHold(
  evidence: CommitAuthorityEvidence,
): boolean {
  return (
    evidence === "ready_for_commit_requires_hold" ||
    evidence === "commit_in_progress_or_failed"
  );
}

/** Apply one observation's evidence onto a prior durable hold bit. */
export function applyCommitAuthorityEvidence(
  previousHold: boolean,
  evidence: CommitAuthorityEvidence,
): boolean {
  switch (evidence) {
    case "none":
      return previousHold;
    case "ready_for_commit_requires_hold":
    case "commit_in_progress_or_failed":
      return true;
    case "canonical_commit_satisfied":
      return false;
  }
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
 * Extract Workflow terminal from Event History using Temporal attribute shapes.
 * Does not invent results. Open histories (no terminal event) ⇒ kind=open.
 */
export function extractWorkflowTerminal(
  historyJson: string,
): WorkflowTerminalExtraction {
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
    const e = ev as Record<string, unknown>;

    const completed = e.workflowExecutionCompletedEventAttributes as
      | { result?: { payloads?: { data?: string }[] } }
      | undefined;
    if (completed) {
      const payloads = completed.result?.payloads;
      if (!Array.isArray(payloads) || payloads.length === 0) {
        return {
          ok: false,
          reason: "WorkflowExecutionCompleted missing result payloads",
        };
      }
      const first = payloads[0];
      if (!first || typeof first.data !== "string") {
        return {
          ok: false,
          reason: "WorkflowExecutionCompleted result payload data missing",
        };
      }
      const decoded = tryDecodePayloadData(first.data);
      if (decoded === null || decoded === undefined) {
        return {
          ok: false,
          reason: "WorkflowExecutionCompleted result payload decode failed",
        };
      }
      const result =
        Array.isArray(decoded) && decoded.length === 1 ? decoded[0] : decoded;
      return { ok: true, kind: "completed", result };
    }

    if (e.workflowExecutionFailedEventAttributes) {
      return { ok: true, kind: "failed" };
    }
    if (e.workflowExecutionCanceledEventAttributes) {
      return { ok: true, kind: "canceled" };
    }
    if (e.workflowExecutionTerminatedEventAttributes) {
      return { ok: true, kind: "terminated" };
    }
    if (e.workflowExecutionTimedOutEventAttributes) {
      return { ok: true, kind: "timed_out" };
    }
    if (e.workflowExecutionContinuedAsNewEventAttributes) {
      return { ok: true, kind: "continued_as_new" };
    }
  }

  return { ok: true, kind: "open" };
}

export interface MappedExecutionWithHistory {
  readonly mapping: ScopeMappingResult;
  readonly historyJson: string;
}

export type CommitAuthorityDerivation =
  | {
      ok: true;
      /** scopeKey → discriminated commit-authority evidence */
      byScope: ReadonlyMap<string, CommitAuthorityEvidence>;
    }
  | { ok: false; reason: string };

interface ReadyHold {
  readonly scopeKey: string;
  readonly sourceWorkflowId: string;
  readonly sourceRunId: string;
  readonly requestCorrelationId: string;
  readonly executionScopeKey: string;
  satisfied: boolean;
}

function setEvidence(
  byScope: Map<string, CommitAuthorityEvidence>,
  scopeKey: string,
  next: CommitAuthorityEvidence,
): void {
  const prev = byScope.get(scopeKey) ?? "none";
  if (next === "none") {
    if (!byScope.has(scopeKey)) byScope.set(scopeKey, "none");
    return;
  }
  if (
    next === "ready_for_commit_requires_hold" ||
    next === "commit_in_progress_or_failed"
  ) {
    // Hold-requiring evidence wins over none/satisfied until holds recompute.
    byScope.set(scopeKey, next);
    return;
  }
  // canonical_commit_satisfied — only set when not already hold-requiring;
  // final recompute from holds may still clear after matching success.
  if (
    prev === "none" ||
    prev === "canonical_commit_satisfied" ||
    !byScope.has(scopeKey)
  ) {
    byScope.set(scopeKey, "canonical_commit_satisfied");
  }
}

/**
 * Derive per-source-scope commit-authority evidence from real RunTask/CommitTask
 * histories.
 *
 * Scope semantics:
 * - RunTask did not terminate ReadyForCommit ⇒ none (no invented hold)
 * - ReadyForCommit + no matching CommitTask success ⇒ ready_for_commit_requires_hold
 * - matching CommitTask open / failed / cancelled ⇒ commit_in_progress_or_failed
 * - matching CommitTask canonically committed ⇒ canonical_commit_satisfied
 * - CommitTask-only (RunTask history expired) with canonical committed result ⇒
 *   canonical_commit_satisfied (ledger may clear when source identity matches)
 * - CommitTask that cannot be matched to current ReadyForCommit or proven as
 *   canonical committed ⇒ never emit canonical_commit_satisfied
 * - ambiguous / malformed ⇒ fail closed
 */
export function deriveCommitAuthorityFromHistories(
  entries: readonly MappedExecutionWithHistory[],
): CommitAuthorityDerivation {
  const holds: ReadyHold[] = [];
  const byScope = new Map<string, CommitAuthorityEvidence>();

  for (const entry of entries) {
    const m = entry.mapping;
    if (!m.ok) {
      return { ok: false, reason: m.reason };
    }
    if (!byScope.has(m.scopeKey)) {
      byScope.set(m.scopeKey, "none");
    }

    if (m.workflowType === "RunTaskWorkflow") {
      if (m.status === "open") {
        // Open RunTask: ordinary open retention; no ReadyForCommit yet.
        continue;
      }
      const terminal = extractWorkflowTerminal(entry.historyJson);
      if (!terminal.ok) {
        return {
          ok: false,
          reason: `RunTask terminal extraction failed for ${m.temporalWorkflowId}/${m.runId}: ${terminal.reason}`,
        };
      }
      if (terminal.kind !== "completed") {
        // Non-ReadyForCommit terminal (failed/cancelled/…) ⇒ no invented hold.
        continue;
      }
      let decoded;
      try {
        decoded = decodeRunTaskResult(terminal.result);
      } catch (e) {
        return {
          ok: false,
          reason: `RunTask terminal decode failed for ${m.temporalWorkflowId}/${m.runId}: ${
            e instanceof Error ? e.message : String(e)
          }`,
        };
      }
      if (decoded.outcome !== "ready_for_commit") {
        continue;
      }
      if (decoded.executionScopeKey !== m.scopeKey) {
        return {
          ok: false,
          reason: `ReadyForCommit executionScopeKey mismatch for ${m.temporalWorkflowId}/${m.runId}`,
        };
      }
      if (decoded.requestCorrelationId !== m.requestCorrelationId) {
        return {
          ok: false,
          reason: `ReadyForCommit requestCorrelationId mismatch for ${m.temporalWorkflowId}/${m.runId}`,
        };
      }
      holds.push({
        scopeKey: m.scopeKey,
        sourceWorkflowId: m.scopeWorkflowId,
        sourceRunId: m.sourceFirstExecutionRunId,
        requestCorrelationId: m.requestCorrelationId,
        executionScopeKey: m.scopeKey,
        satisfied: false,
      });
      setEvidence(byScope, m.scopeKey, "ready_for_commit_requires_hold");
    }
  }

  for (const entry of entries) {
    const m = entry.mapping;
    if (!m.ok || m.workflowType !== "CommitTaskWorkflow") continue;

    const started = extractWorkflowExecutionStartedPayload(entry.historyJson);
    if (!started.ok || started.workflowType !== "CommitTaskWorkflow") {
      return {
        ok: false,
        reason: `CommitTask started payload unreadable for ${m.temporalWorkflowId}/${m.runId}`,
      };
    }
    let commitInput;
    try {
      commitInput = decodeCommitTaskInput(started.input);
    } catch (e) {
      return {
        ok: false,
        reason: `CommitTask input decode failed for ${m.temporalWorkflowId}/${m.runId}: ${
          e instanceof Error ? e.message : String(e)
        }`,
      };
    }

    const ready = commitInput.readyForCommit;
    if (ready.executionScopeKey !== m.scopeKey) {
      return {
        ok: false,
        reason: `CommitTask scope binding mismatch for ${m.temporalWorkflowId}/${m.runId}`,
      };
    }
    if (
      commitInput.sourceWorkflowId !== m.scopeWorkflowId ||
      commitInput.sourceFirstExecutionRunId !== m.sourceFirstExecutionRunId ||
      ready.requestCorrelationId !== m.requestCorrelationId
    ) {
      return {
        ok: false,
        reason: `CommitTask mapping source identity mismatch for ${m.temporalWorkflowId}/${m.runId}`,
      };
    }

    // Find holds this CommitTask could satisfy from current RunTask corpus.
    const matchingHolds = holds.filter(
      (h) =>
        h.scopeKey === m.scopeKey &&
        h.sourceWorkflowId === commitInput.sourceWorkflowId &&
        h.sourceRunId === commitInput.sourceFirstExecutionRunId &&
        h.requestCorrelationId === ready.requestCorrelationId &&
        h.executionScopeKey === ready.executionScopeKey,
    );

    if (m.status === "open") {
      setEvidence(byScope, m.scopeKey, "commit_in_progress_or_failed");
      continue;
    }

    const terminal = extractWorkflowTerminal(entry.historyJson);
    if (!terminal.ok) {
      return {
        ok: false,
        reason: `CommitTask terminal extraction failed for ${m.temporalWorkflowId}/${m.runId}: ${terminal.reason}`,
      };
    }
    if (terminal.kind !== "completed") {
      // failed/cancelled/unknown ⇒ retain / fail closed (keep hold).
      setEvidence(byScope, m.scopeKey, "commit_in_progress_or_failed");
      continue;
    }

    let commitResult;
    try {
      commitResult = decodeCommitTaskResult(terminal.result);
    } catch (e) {
      return {
        ok: false,
        reason: `malformed/unrelated CommitTask result for ${m.temporalWorkflowId}/${m.runId}: ${
          e instanceof Error ? e.message : String(e)
        }`,
      };
    }

    if (commitResult.outcome !== "committed") {
      setEvidence(byScope, m.scopeKey, "commit_in_progress_or_failed");
      continue;
    }

    // Canonical success must bind exact source identity (TA012).
    if (
      commitResult.sourceWorkflowId !== commitInput.sourceWorkflowId ||
      commitResult.sourceFirstExecutionRunId !==
        commitInput.sourceFirstExecutionRunId ||
      commitResult.executionScopeKey !== ready.executionScopeKey ||
      commitResult.requestCorrelationId !== ready.requestCorrelationId
    ) {
      return {
        ok: false,
        reason: `CommitTask success identity mismatch for ${m.temporalWorkflowId}/${m.runId}`,
      };
    }

    if (matchingHolds.length > 0) {
      for (const h of matchingHolds) {
        h.satisfied = true;
      }
    } else {
      // Commit-only corpus (RunTask Event History already expired): a closed
      // successful CommitTask with full TA012 bindings may satisfy a durable
      // ledger hold. Do NOT invent a synthetic ReadyForCommit. Do NOT clear
      // when CommitTask cannot prove canonical committed identity (handled above).
      setEvidence(byScope, m.scopeKey, "canonical_commit_satisfied");
    }
  }

  // Recompute from ReadyForCommit holds in the current corpus.
  for (const h of holds) {
    if (!h.satisfied) {
      const prev = byScope.get(h.scopeKey);
      // Prefer commit_in_progress_or_failed when a matching CommitTask is
      // open/failed — both require hold, but the evidence is more specific.
      if (prev !== "commit_in_progress_or_failed") {
        byScope.set(h.scopeKey, "ready_for_commit_requires_hold");
      }
    }
  }
  for (const h of holds) {
    if (!h.satisfied) continue;
    const peers = holds.filter((x) => x.scopeKey === h.scopeKey);
    if (peers.every((x) => x.satisfied)) {
      byScope.set(h.scopeKey, "canonical_commit_satisfied");
    }
  }

  return { ok: true, byScope };
}

/**
 * Apply derived commit evidence onto successful ScopeMappingResult values.
 * `none` and `canonical_commit_satisfied` ⇒ commitAuthorityRequired=false for
 * Temporal protected-scope lists; durable ledger apply uses the evidence enum.
 */
export function applyCommitAuthorityToMappings(
  mappings: readonly ScopeMappingResult[],
  byScope: ReadonlyMap<string, CommitAuthorityEvidence>,
): ScopeMappingResult[] {
  return mappings.map((m) => {
    if (!m.ok) return m;
    const evidence = byScope.get(m.scopeKey) ?? "none";
    return {
      ...m,
      commitAuthorityRequired: commitAuthorityEvidenceRequiresHold(evidence),
      commitAuthorityEvidence: evidence,
    };
  });
}
