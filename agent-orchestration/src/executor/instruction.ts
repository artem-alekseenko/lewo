import type { RunExecutorInput } from "../contracts/executor.js";
import type { TrustedTaskExecutionAuthority } from "../plan/execution-authority.js";
import { executorOutcomeLeafName } from "./outcome.js";

/**
 * Controlled executor instruction. Contains only task/policy identity —
 * never secrets, env dumps, trusted workspace paths, or ArtifactBinding authority.
 *
 * Production protocol: executor-agent-outcome/2 requires structured reportContent
 * for draft_ready so TA009 assembly receives provider-neutral provenance.
 *
 * Campaign path (TA016): when `frozenDefinitionCanonicalUtf8` is provided, the
 * instruction includes an authoritative frozen-definition section. Legacy path
 * without it remains byte-compatible with pre-TA016 instructions.
 */
export function buildExecutorInstruction(
  input: RunExecutorInput,
  options?: {
    frozenDefinitionCanonicalUtf8?: string;
    taskDefinitionAuthority?: TrustedTaskExecutionAuthority;
  },
): string {
  const outcomeLeaf = executorOutcomeLeafName({
    logicalImplementationAttempt: input.logicalImplementationAttempt,
    renderAttempt: input.renderAttempt,
  });
  const base = [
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
    "8. You do NOT decide trusted workspace identity, ExecutionScopeKey, WorkspaceRef, TreeRevision, ArtifactBinding/digest, validation source branch, final required-gate selection, trusted validation output_ref, or candidate policy equality.",
    "",
    "When finished, write exactly one JSON file at this relative path (worktree root leaf only):",
    `  ${outcomeLeaf}`,
    "",
    "Production protocol schemaVersion: executor-agent-outcome/2",
    "",
    "For outcome draft_ready, emit exactly this shape (reportContent is REQUIRED):",
    "{",
    '  "schemaVersion": "executor-agent-outcome/2",',
    '  "outcome": "draft_ready",',
    '  "summary": "<short summary of what you did>",',
    '  "draftMarkdown": "<implementation draft / report markdown>",',
    '  "externalBlockCodes": [],',
    '  "reportContent": {',
    '    "schemaVersion": "executor-draft-report-content/1",',
    '    "initialGitObservation": null,',
    '    "requirementMapping": [],',
    '    "implementationNotes": "<notes>",',
    '    "commandsAttempted": [',
    "      {",
    '        "command": "<exact command string that passed>",',
    '        "status": "passed",',
    '        "exit_code": 0,',
    '        "notes": "<descriptive history only>"',
    "      },",
    "      {",
    '        "command": "<exact command string that failed>",',
    '        "status": "failed",',
    '        "exit_code": 1,',
    '        "notes": "<descriptive history only>"',
    "      },",
    "      {",
    '        "command": "<exact command string not run>",',
    '        "status": "not_run",',
    '        "exit_code": null,',
    '        "notes": "<descriptive history only>"',
    "      }",
    "    ],",
    '    "generatedArtifacts": [],',
    '    "deviations": []',
    "  }",
    "}",
    "",
    "reportContent is untrusted descriptive material only. You MAY populate:",
    "- requirementMapping",
    "- implementationNotes",
    "- commandsAttempted (descriptive history)",
    "- generatedArtifacts descriptions",
    "- deviations",
    "",
    "commandsAttempted canonical fields are only: command, status, exit_code, notes.",
    "commandsAttempted status ↔ exit_code consistency (descriptive history only):",
    '- status "passed" → exit_code MUST be 0',
    '- status "failed" → exit_code MUST be the actual non-zero integer when known; use null when no numeric exit code is known (do not invent 0)',
    '- status "not_run" → exit_code MUST be null',
    "Do NOT emit commandsAttempted.required or commandsAttempted.output_ref — those are not trusted and are not part of the canonical v2 command-attempt shape.",
    "",
    "For outcome blocked (external blocker before a usable draft), emit:",
    "{",
    '  "schemaVersion": "executor-agent-outcome/2",',
    '  "outcome": "blocked",',
    '  "summary": "<why blocked>",',
    '  "draftMarkdown": "",',
    '  "externalBlockCodes": ["environment_unavailable" | "external_prerequisite" | "normative_conflict"]',
    "}",
    "Do not invent reportContent for blocked outcomes.",
    "",
    `Rules for ${outcomeLeaf}:`,
    '- Use outcome "blocked" ONLY for true external blockers with non-empty canonical sorted externalBlockCodes.',
    '- Use outcome "draft_ready" when you produced an implementation draft (externalBlockCodes must be [], reportContent required).',
    "- Do not invent TreeRevision, WorkspaceRef, ExecutionScopeKey, ArtifactBinding, validation source, trusted output_ref, or candidate policy fields.",
    "- Do not embed secrets, tokens, credentials, or environment variable dumps.",
    "- Do not write any other `.lewo-executor*` control path.",
  ].join("\n");

  const authority =
    options?.taskDefinitionAuthority ?? input.taskDefinitionAuthority;
  const frozen = options?.frozenDefinitionCanonicalUtf8;
  if (authority === undefined || frozen === undefined) {
    return base;
  }

  return [
    base,
    "",
    "=== TRUSTED FROZEN TASK DEFINITION ===",
    `Plan digest: ${authority.planDigest}`,
    `Plan source revision: ${authority.planSourceRevision}`,
    `Source plan locator: ${authority.sourcePlanLocator}`,
    `Task key: ${authority.taskKey}`,
    `Definition digest: ${authority.definitionDigest}`,
    "",
    "This frozen definition is the authoritative assigned task.",
    "A mutable/current tasks.md entry with the same taskKey MUST NOT replace or",
    "override this definition.",
    "",
    frozen,
    "=== END TRUSTED FROZEN TASK DEFINITION ===",
  ].join("\n");
}
