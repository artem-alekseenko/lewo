/**
 * Shared TA019 trusted plan + baseline bind for adopt and adopt-preflight.
 *
 * Do not duplicate baseline parsing/binding — both development:adopt and
 * development:preflight (adopt mode) call this boundary.
 */

import type { TrustedPlanSnapshot } from "../plan/types.js";
import type { TrustedDevelopmentCompletionBaselineV1 } from "../contracts/development-completion-baseline.js";
import { bindTrustedPlanWithRegistry } from "../plan/bind.js";
import { ORDINARY_CHECKS_VERIFICATION_AUTHORITY } from "../plan/verification-authority.js";
import {
  readPlanBlobAtRevision,
  resolveExactPlanSourceRevision,
} from "../plan/git-plan-source.js";
import { assertValidSourcePlanLocator } from "../plan/locator.js";
import {
  assertBaselineCheckboxConsistency,
  bindTrustedDevelopmentCompletionBaseline,
  parseDevelopmentCompletionBaselineSource,
} from "../pure/development-completion-baseline.js";
import { ConfigRepositoryRegistry } from "../workspace/repository-registry.js";

export interface BindAdoptedCampaignRequest {
  readonly repositoryKey: string;
  readonly planSourceRevision: string;
  readonly sourcePlanLocator: string;
  readonly baselineSourceLocator: string;
  readonly repositoryRoot: string;
}

export interface BoundAdoptedCampaign {
  readonly plan: TrustedPlanSnapshot;
  readonly completionBaseline: TrustedDevelopmentCompletionBaselineV1;
  readonly planSourceRevision: string;
}

/**
 * Bind TrustedPlanSnapshot + TrustedDevelopmentCompletionBaselineV1 from the
 * same exact planSourceRevision (TA019 adopt semantics).
 */
export function bindAdoptedCampaignAuthority(
  request: BindAdoptedCampaignRequest,
): BoundAdoptedCampaign {
  assertValidSourcePlanLocator(request.baselineSourceLocator);

  const registry = new ConfigRepositoryRegistry({
    repositoryKey: request.repositoryKey,
    repositoryRoot: request.repositoryRoot,
  });

  const plan = bindTrustedPlanWithRegistry(
    {
      repositoryKey: request.repositoryKey,
      planSourceRevision: request.planSourceRevision,
      sourcePlanLocator: request.sourcePlanLocator,
      verificationAuthority: ORDINARY_CHECKS_VERIFICATION_AUTHORITY,
    },
    registry,
  );

  const planSourceRevision = resolveExactPlanSourceRevision(
    request.repositoryRoot,
    request.planSourceRevision,
  );
  if (planSourceRevision !== plan.planSourceRevision) {
    throw new Error("adopt planSourceRevision binding mismatch");
  }

  const baselineJson = readPlanBlobAtRevision({
    repositoryRoot: request.repositoryRoot,
    planSourceRevision,
    sourcePlanLocator: request.baselineSourceLocator,
  });
  let parsedJson: unknown;
  try {
    parsedJson = JSON.parse(baselineJson) as unknown;
  } catch {
    throw new Error("baseline source is not valid JSON");
  }
  const source = parseDevelopmentCompletionBaselineSource(parsedJson);
  const completionBaseline = bindTrustedDevelopmentCompletionBaseline({
    plan,
    baselineSourceLocator: request.baselineSourceLocator,
    source,
  });

  // Diagnostic only — checkbox is never baseline authority.
  const planMarkdown = readPlanBlobAtRevision({
    repositoryRoot: request.repositoryRoot,
    planSourceRevision,
    sourcePlanLocator: request.sourcePlanLocator,
  });
  assertBaselineCheckboxConsistency({ markdown: planMarkdown, source });

  return { plan, completionBaseline, planSourceRevision };
}
