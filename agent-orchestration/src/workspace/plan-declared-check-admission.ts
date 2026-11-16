/**
 * Admit every frozen task declaration in a bound plan before a model starts.
 *
 * The versioned check manifest is the Git task definition at
 * `planSourceRevision`. Working-tree plan text is not consulted. Unknown,
 * non-executable, or scope-omitted mandatory checks fail closed and name the
 * task. Scope obligations come from a bounded `(scope: path)` declaration
 * evaluated by the existing gate resolver. A directory scope includes
 * checks that descendants of that prefix can select. A web path with a
 * file suffix is a directory unless the same frozen revision proves it is
 * a regular blob. This is not a new catalog.
 */

import { readPlanBlobAtRevision } from "../plan/git-plan-source.js";
import { parseSpeckitTasksMarkdown } from "../plan/parse-speckit.js";
import type { CanonicalTaskDefinitionV1 } from "../plan/types.js";
import {
  collectPlanDeclaredCheckFailures,
  type FrozenScopeRepository,
  type PlanDeclaredCheckFailure,
} from "./task-named-commands-authority.js";

export class PlanDeclaredCheckAdmissionError extends Error {
  readonly failures: readonly PlanDeclaredCheckFailure[];

  constructor(failures: readonly PlanDeclaredCheckFailure[]) {
    super(formatPlanDeclaredCheckAdmission(failures));
    this.name = "PlanDeclaredCheckAdmissionError";
    this.failures = failures;
  }
}

export function formatPlanDeclaredCheckAdmission(
  failures: readonly PlanDeclaredCheckFailure[],
): string {
  const detail = failures
    .map(
      (failure) =>
        `${failure.sourceTaskId} (${failure.taskKey}): ${failure.notes}`,
    )
    .join("; ");
  return `plan declared-check admission failed before model start: ${detail}`;
}

/**
 * Reject when any frozen task definition declares a mandatory check the
 * existing resolver cannot execute, or omits a fixed check its bounded
 * scope requires.
 */
export function assertPlanDeclaredChecksAdmit(input: {
  repositoryKey: string;
  definitions: readonly CanonicalTaskDefinitionV1[];
  verificationAuthority: string;
  frozenScopeRepository?: FrozenScopeRepository;
}): void {
  const failures = collectPlanDeclaredCheckFailures(input);
  if (failures.length > 0) {
    throw new PlanDeclaredCheckAdmissionError(failures);
  }
}

/**
 * Read the bound plan blob and reject when any task declares a mandatory
 * check the existing resolver cannot execute. Working-tree bytes are ignored.
 */
export function admitBoundPlanDeclaredChecks(input: {
  repositoryKey: string;
  repositoryRoot: string;
  planSourceRevision: string;
  sourcePlanLocator: string;
  verificationAuthority: string;
}): void {
  const markdown = readPlanBlobAtRevision({
    repositoryRoot: input.repositoryRoot,
    planSourceRevision: input.planSourceRevision,
    sourcePlanLocator: input.sourcePlanLocator,
  });
  const parsed = parseSpeckitTasksMarkdown(markdown);
  assertPlanDeclaredChecksAdmit({
    repositoryKey: input.repositoryKey,
    definitions: parsed.tasks.map((task) => task.canonical),
    verificationAuthority: input.verificationAuthority,
    frozenScopeRepository: {
      repositoryRoot: input.repositoryRoot,
      planSourceRevision: input.planSourceRevision,
    },
  });
}
