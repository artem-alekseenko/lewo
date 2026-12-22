import { planDigestHex } from "./development-run-workflow-id.js";

const HEADER_MAX_LENGTH = 100;
const SPEC_PLAN = /^specs\/([0-9]{3,})-([a-z0-9-]+)\/tasks\.md$/;

const TYPE_BY_ACTION = {
  add: "feat",
  allow: "feat",
  enable: "feat",
  implement: "feat",
  introduce: "feat",
  fix: "fix",
  correct: "fix",
  repair: "fix",
  resolve: "fix",
  restore: "fix",
  document: "docs",
  describe: "docs",
  refactor: "refactor",
  simplify: "refactor",
  extract: "refactor",
  optimize: "perf",
  speed: "perf",
  test: "test",
  cover: "test",
  verify: "test",
  revert: "revert",
} as const;

export function campaignCommitTaskId(input: {
  taskKey: string;
  planDigest: string;
  sourcePlanLocator?: string;
}): string {
  const specNumber = SPEC_PLAN.exec(input.sourcePlanLocator ?? "")?.[1];
  const plan = specNumber ?? `PLAN-${planDigestHex(input.planDigest).slice(0, 12).toUpperCase()}`;
  return `LEWO-${plan}-${input.taskKey.toUpperCase()}`;
}

export function standaloneCommitTaskId(runId: string): string {
  return `LEWO-RUN-${runId.slice(-12).toUpperCase()}`;
}

export function campaignCommitHeader(input: {
  taskKey: string;
  planDigest: string;
  sourcePlanLocator: string;
  instruction: string;
}): string {
  const id = campaignCommitTaskId(input);
  const [firstClause = ""] = input.instruction.split(
    /[.!?](?=\s|$)|;\s|\s+\((?=(?:depends|refs|validation):)/u,
    1,
  );
  // Story labels and parenthesized references ("[US1]", "(FR-001)") are plan
  // markup: commitlint accepts only the task ID in parentheses at the end.
  const lead = firstClause
    .replace(/[\p{Cc}\p{Cf}]/gu, " ")
    .replace(/`/g, "")
    .replace(/^\s*(?:\[[^\]]*\]\s*)+/u, "")
    .replace(/\s*\([^()]*\)/gu, "")
    .replace(/\s+/gu, " ")
    .trim();
  const action = lead.match(/^[a-z]+/i)?.[0].toLowerCase() ?? "";
  const writesTests = /^(?:add|write|extend) (?:a |an )?(?:regression |unit |integration )?tests?\b/i.test(lead);
  const actionType = Object.hasOwn(TYPE_BY_ACTION, action)
    ? TYPE_BY_ACTION[action as keyof typeof TYPE_BY_ACTION]
    : "chore";
  const type = writesTests ? "test" : actionType;
  const component = lead.match(/\bbackend\/crates\/([a-z0-9_-]+)|\bweb\/src\/([a-z0-9_-]+)\//)?.slice(1).find(Boolean)
    ?? lead.match(/(?:^|\s)(agent-orchestration|\.agent|\.github|deploy|backend|web|specs)\//)?.[1]
    ?? SPEC_PLAN.exec(input.sourcePlanLocator)?.[2]
    ?? "agent";
  const scope = component
    .replace(/^\./, "")
    .replace(/[_-]+/g, "-")
    .slice(0, 28)
    .replace(/^-|-$/g, "") || "agent";
  const prefix = `${type}(${scope}): `;
  const suffix = ` (${id})`;
  const description = lead
    .replace(/\b(?:agent-orchestration|backend|deploy|scripts|specs|web)\/(?:[\w.-]+\/)*([\w.-]+)/g, "$1")
    .replace(/^\p{Lu}(?=\p{Ll})/u, (first) => first.toLowerCase());
  const maxSubject = HEADER_MAX_LENGTH - prefix.length - suffix.length;
  const clipped = description.length > maxSubject
    ? description.slice(0, maxSubject + 1).replace(/\s+\S*$/, "")
    : description;
  const subject = clipped.slice(0, maxSubject).replace(/[\s.,:;!?\uD800-\uDBFF]+$/, "")
    || "apply accepted task";
  return `${prefix}${subject}${suffix}`;
}

/** Keep the original bytes when replaying a commit Activity scheduled before the rollout. */
export function buildTrustedCommitMessage(input: {
  taskKey: string;
  executionScopeKey: string;
  acceptedRevision: string;
  header?: string;
}): string {
  return [
    input.header ?? `chore(agent): apply ${input.taskKey}`,
    "",
    `LEWO-Task: ${input.taskKey}`,
    `LEWO-Execution-Scope: ${input.executionScopeKey}`,
    `LEWO-Accepted-Tree: ${input.acceptedRevision}`,
    "",
  ].join("\n");
}
