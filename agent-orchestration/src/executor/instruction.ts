import type { RunExecutorInput } from "../contracts/executor.js";
import { executorOutcomeLeafName } from "./outcome.js";

/**
 * Controlled executor instruction. Contains only task/policy identity —
 * never secrets, env dumps, trusted workspace paths, or ArtifactBinding authority.
 */
export function buildExecutorInstruction(input: RunExecutorInput): string {
  const outcomeLeaf = executorOutcomeLeafName({
    logicalImplementationAttempt: input.logicalImplementationAttempt,
    renderAttempt: input.renderAttempt,
  });
  return [
    "You are the coding-agent executor for one authorized repository task.",
    "",
    `Assigned taskKey: ${input.taskKey}`,
    `Agent policy version: ${input.agentPolicyVersion}`,
    `Logical implementation attempt: ${input.logicalImplementationAttempt}`,
    `Executor render attempt: ${input.renderAttempt}`,
    "",
    "Requirements:",
    "1. Implement ONLY the assigned taskKey. Do not start neighboring tasks.",
    "2. Before editing, read the repository `.agent/` policies (core, implementation, security, testing) and the normative refs named by the task.",
    "3. Record initial git state (`git status --short`) before edits.",
    "4. Make the minimal coherent diff that satisfies the task acceptance criteria.",
    "5. Run the required validation commands for this task (including `git diff --check` when textual changes exist).",
    "6. NEVER create a git commit. NEVER push. NEVER perform reviewer duties.",
    "7. Stop after the assigned task. Do not continue to the next task.",
    "8. You do NOT decide trusted workspace identity, ExecutionScopeKey, TreeRevision, or ArtifactBinding values.",
    "",
    "When finished, write exactly one JSON file at this relative path (worktree root leaf only):",
    `  ${outcomeLeaf}`,
    "",
    "Schema (exact fields):",
    "{",
    '  "schemaVersion": "executor-agent-outcome/1",',
    '  "outcome": "draft_ready" | "blocked",',
    '  "summary": "<short summary of what you did or why blocked>",',
    '  "draftMarkdown": "<implementation draft / report markdown; required for draft_ready; empty string for blocked>",',
    '  "externalBlockCodes": ["environment_unavailable" | "external_prerequisite" | "normative_conflict"]',
    "}",
    "",
    `Rules for ${outcomeLeaf}:`,
    '- Use outcome "blocked" ONLY for true external blockers with non-empty canonical sorted externalBlockCodes.',
    '- Use outcome "draft_ready" when you produced an implementation draft (externalBlockCodes must be []).',
    "- Do not invent TreeRevision, WorkspaceRef, ExecutionScopeKey, or ArtifactBinding fields.",
    "- Do not embed secrets, tokens, credentials, or environment variable dumps.",
    "- Do not write any other `.lewo-executor*` control path.",
  ].join("\n");
}
