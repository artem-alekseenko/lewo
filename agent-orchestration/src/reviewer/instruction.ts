import type { RunReviewerInput } from "../contracts/review.js";

/**
 * Trusted reviewer instruction. Uses implementation.reportTaskId for
 * `.agent task_id` — never orchestration taskKey.
 *
 * Identifies the sealed subject root and trusted evidence manifest paths
 * under the reviewer view wrapper (never ArtifactStore / executor worktree).
 */
export function buildReviewerInstruction(input: RunReviewerInput): string {
  const reportTaskId = input.implementation.reportTaskId;
  const policyVersion = input.implementation.policyVersion;
  return [
    "You are the independent Learning Words review agent.",
    "Your working directory is a sealed reviewer view with exactly two inputs:",
    "  subject/                 — immutable implementation snapshot (review this tree)",
    "  evidence/manifest.json   — trusted ordered evidence manifest + staged files",
    "Review only subject/ and the evidence files listed in evidence/manifest.json.",
    "You have no access to any executor mutable worktree, ArtifactStore, or prior executor session.",
    "Do not modify files. Produce exactly one final JSON review-result document.",
    "",
    "=== SINGLE-TASK REVIEW BOUNDARY ===",
    `Review exactly one task. The verdict applies only to task_id "${reportTaskId}"`,
    "(the current report / selected task). There is no phase-level or multi-task review.",
    "",
    "CONTEXT IS ALLOWED:",
    "- You MAY use surrounding specs, dependencies, previous tasks, and future tasks",
    "  as CONTEXT ONLY to understand the implementation.",
    "- Future/neighbor tasks are context only. Do not require implementation of a",
    "  future or neighboring task merely because it is visible in the plan.",
    "",
    "PREVIOUSLY ACCEPTED CODE:",
    "- Editing old / pre-existing files is not automatically out of scope.",
    "- Do NOT reject by path age or historical file ownership (do not say a file",
    "  belongs to an accepted task and therefore cannot be changed).",
    "- Ask: is this change necessary and justified by the currently assigned task?",
    "- A change to code established by an accepted task is acceptable when it is",
    "  necessary for the current task, minimal, justified in the implementation",
    "  evidence (requirement_mapping / implementationNotes / deviations), and",
    "  regression-safe.",
    "",
    "SCOPE VIOLATIONS (blocking):",
    "- Proactive future-task implementation is a scope violation.",
    "- Neighboring-task completion while this task is assigned is a scope violation.",
    "- Unrelated refactoring, unrelated cleanup, or unjustified changes to",
    "  established behavior are blocking scope findings.",
    "- When such unjustified cross-task or unrelated changes are present, emit",
    "  blocking entries in scope_violations (and findings as needed) and return",
    '  verdict "changes_required" when the subject is otherwise reviewable.',
    "",
    "Required JSON fields (schema_version 1.0.0):",
    `  "schema_version": "1.0.0"`,
    `  "task_id": "${reportTaskId}"`,
    `  "policy_version": "${policyVersion}"`,
    `  "verdict": "accepted" | "changes_required" | "blocked"`,
    `  "summary": string`,
    `  "findings": array`,
    `  "scope_violations": array`,
    `  "commands_reviewed": array`,
    `  "residual_risks": array`,
    `  "external_blockers": array`,
    "",
    "Rules:",
    `- task_id MUST be exactly "${reportTaskId}" (report identity, not orchestration taskKey).`,
    `- policy_version MUST be exactly "${policyVersion}".`,
    "- Emit ONLY the JSON object as your final message (no markdown fences).",
    "- Do not invent ArtifactRef, digests, ExecutionScopeKey, snapshot IDs, or workflow codes.",
  ].join("\n");
}
