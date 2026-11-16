/**
 * Bind a Git-backed Speckit plan into a compact TrustedPlanSnapshot (TA015).
 */

import { assertValidRepositoryKey } from "../pure/keys.js";
import { DecodeError } from "../decode/errors.js";
import { ConfigRepositoryRegistry } from "../workspace/repository-registry.js";
import { digestTaskDefinitionV1, digestTrustedPlanSnapshotBody } from "./canonicalize.js";
import { failPlan } from "./errors.js";
import { readPlanBlobAtRevision, resolveExactPlanSourceRevision } from "./git-plan-source.js";
import { assertValidSourcePlanLocator } from "./locator.js";
import { parseSpeckitTasksMarkdown } from "./parse-speckit.js";
import { assertPlanDeclaredChecksAdmit } from "../workspace/plan-declared-check-admission.js";
import {
  isOrdinaryChecksVerificationAuthority,
  type OrdinaryChecksVerificationAuthority,
} from "./verification-authority.js";
import type {
  BindTrustedPlanRequest,
  TrustedPlanSnapshot,
  TrustedPlanTask,
} from "./types.js";

export interface BindTrustedPlanDeps {
  /**
   * Trusted repositoryKey → absolute repository root.
   * Prefer {@link ConfigRepositoryRegistry}.
   */
  readonly resolveRepositoryRoot: (repositoryKey: string) => string;
}

/**
 * Bind trusted plan authority from an exact Git revision.
 *
 * After bind, working-tree / branch mutations MUST NOT change the snapshot;
 * definition resolution always re-reads the frozen planSourceRevision.
 */
export function bindTrustedPlan(
  request: BindTrustedPlanRequest,
  deps: BindTrustedPlanDeps,
): TrustedPlanSnapshot {
  if (request === null || typeof request !== "object") {
    failPlan("invalid_bind_request", "bind request must be an object");
  }
  try {
    assertValidRepositoryKey(request.repositoryKey);
  } catch (error) {
    if (error instanceof DecodeError) {
      failPlan("invalid_bind_request", "repositoryKey failed KEY_PATTERN");
    }
    throw error;
  }
  assertValidSourcePlanLocator(request.sourcePlanLocator);

  let repositoryRoot: string;
  try {
    repositoryRoot = deps.resolveRepositoryRoot(request.repositoryKey);
  } catch {
    failPlan(
      "repository_key_mismatch",
      "repositoryKey is unknown or mismatched",
    );
  }

  const planSourceRevision = resolveExactPlanSourceRevision(
    repositoryRoot,
    request.planSourceRevision,
  );

  const markdown = readPlanBlobAtRevision({
    repositoryRoot,
    planSourceRevision,
    sourcePlanLocator: request.sourcePlanLocator,
  });

  const parsed = parseSpeckitTasksMarkdown(markdown);
  // Ordinary-checks campaigns admit every frozen task declaration before a
  // model can start. Legacy binds omit verificationAuthority and keep the
  // previous plan, including campaigns that already froze that snapshot.
  let verificationAuthority: OrdinaryChecksVerificationAuthority | undefined;
  if (request.verificationAuthority !== undefined) {
    if (!isOrdinaryChecksVerificationAuthority(request.verificationAuthority)) {
      failPlan("invalid_bind_request", "unsupported verification authority");
    }
    verificationAuthority = request.verificationAuthority;
    assertPlanDeclaredChecksAdmit({
      repositoryKey: request.repositoryKey,
      definitions: parsed.tasks.map((task) => task.canonical),
      verificationAuthority,
      frozenScopeRepository: {
        repositoryRoot,
        planSourceRevision,
      },
    });
  }
  const tasks: TrustedPlanTask[] = parsed.tasks.map((task) => ({
    taskKey: task.taskKey,
    definitionDigest: digestTaskDefinitionV1(task.canonical),
    dependsOn: [...task.dependsOn],
    ordinal: task.ordinal,
    phaseKey: task.phaseKey,
  }));

  const { planDigest } = digestTrustedPlanSnapshotBody({
    sourceRepositoryKey: request.repositoryKey,
    planSourceRevision,
    sourcePlanLocator: request.sourcePlanLocator,
    tasks,
    ...(verificationAuthority !== undefined ? { verificationAuthority } : {}),
  });

  return {
    planDigest,
    sourceRepositoryKey: request.repositoryKey,
    planSourceRevision,
    sourcePlanLocator: request.sourcePlanLocator,
    tasks,
    ...(verificationAuthority !== undefined ? { verificationAuthority } : {}),
  };
}

/** Convenience: bind using a ConfigRepositoryRegistry. */
export function bindTrustedPlanWithRegistry(
  request: BindTrustedPlanRequest,
  registry: ConfigRepositoryRegistry,
): TrustedPlanSnapshot {
  return bindTrustedPlan(request, {
    resolveRepositoryRoot: (key) => registry.resolve(key),
  });
}
