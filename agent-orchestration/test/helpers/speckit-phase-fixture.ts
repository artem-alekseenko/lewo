/**
 * Test-only Speckit phase heading so bind/parse fixtures match TA028
 * fail-closed source-plan membership without changing product task grammar.
 */

export const TEST_PHASE_HEADING = "## Phase 1: Test";

export function ensureTestPhaseHeading(markdown: string): string {
  if (/(?:^|\n)## Phase /.test(markdown)) {
    return markdown;
  }
  if (markdown.startsWith("# Tasks")) {
    return markdown.replace("# Tasks", `# Tasks\n\n${TEST_PHASE_HEADING}`);
  }
  return `${TEST_PHASE_HEADING}\n\n${markdown}`;
}
