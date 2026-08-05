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
