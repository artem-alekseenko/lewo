/**
 * Trusted deterministic commit message — never from LLM/report/CLI.
 */
export function buildTrustedCommitMessage(input: {
  taskKey: string;
  executionScopeKey: string;
  acceptedRevision: string;
}): string {
  return [
    `chore(agent): apply ${input.taskKey}`,
    "",
    `LEWO-Task: ${input.taskKey}`,
    `LEWO-Execution-Scope: ${input.executionScopeKey}`,
    `LEWO-Accepted-Tree: ${input.acceptedRevision}`,
    "",
  ].join("\n");
}
