/**
 * Untrusted executor report material carried on execution-draft/2.
 *
 * MAY supply ordinary `.agent` implementation-report content after strict
 * decode/bounds. MUST NOT supply ExecutionScopeKey, TreeRevision,
 * ArtifactBinding digests, implementation source branch, or candidate policy.
 *
 * Command attempts are bounded descriptive history only. They MUST NOT choose
 * final `.agent.commands[]` `required` / trusted `output_ref` / validation
 * pass-fail authority (those come from TA009 ValidationGateEvidence).
 */

export interface ExecutorDraftReportContentV1 {
  schemaVersion: "executor-draft-report-content/1";
  /**
   * Observational initial git state recorded by the implementation agent.
   * TA009 may prefer trusted prepareWorkspace clean-state authority when
   * assembling; this field is never TreeRevision authority.
   */
  initialGitObservation: {
    clean: boolean;
    status_short: string;
    notes: string;
  } | null;
  requirementMapping: readonly ExecutorRequirementMappingEntry[];
  implementationNotes: string;
  /**
   * Commands attempted by the implementation agent (not TA009 validation gates).
   * Validation command results remain TA009-owned.
   */
  commandsAttempted: readonly ExecutorAttemptedCommand[];
  generatedArtifacts: readonly ExecutorGeneratedArtifact[];
  deviations: readonly ExecutorDeviation[];
}

export interface ExecutorRequirementMappingEntry {
  requirement_ref: string;
  satisfaction:
    | "satisfied"
    | "partial"
    | "unsatisfied"
    | "blocked"
    | "not_applicable";
  evidence: string;
  required: boolean;
}

/**
 * Untrusted descriptive command-attempt history.
 * `required` / `output_ref` from the model are never authoritative and are
 * stripped at decode (accepted only to ignore hostile fields).
 *
 * status ↔ exit_code (descriptive only; not validation authority):
 * - passed → exit_code === 0
 * - failed → non-zero integer when known, else null
 * - not_run → exit_code === null
 */
export interface ExecutorAttemptedCommand {
  command: string;
  status: "passed" | "failed" | "not_run";
  exit_code: number | null;
  notes: string;
}

/**
 * Mirrors `.agent` implementation-report `generated_artifacts` items.
 * Must not use the incompatible `{ path, description }` shape.
 */
export interface ExecutorGeneratedArtifact {
  path: string;
  action: "unchanged" | "regenerated" | "not_applicable";
  generator_command?: string;
  notes?: string;
}

export interface ExecutorDeviation {
  description: string;
  justification: string;
  rule_id?: string;
}

export const EMPTY_DRAFT_REPORT_CONTENT: ExecutorDraftReportContentV1 = {
  schemaVersion: "executor-draft-report-content/1",
  initialGitObservation: null,
  requirementMapping: [],
  implementationNotes: "",
  commandsAttempted: [],
  generatedArtifacts: [],
  deviations: [],
};
