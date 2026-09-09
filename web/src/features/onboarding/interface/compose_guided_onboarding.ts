/**
 * Guided-baseline onboarding composition (T215).
 *
 * Wires T193 auth DI, T189 authenticated API, T207 OperationId lifecycle, T208
 * resolve, T211 submit, T205 form state, T202 guided renderer registry, and the
 * T214 controller. Experiment assignment, timing anchors, event emitters, and
 * the exposure gate remain T217. Compact registry registration remains available
 * from T203 but is not selected for this guided path (FR-SCR-001..009, plan UI).
 *
 * This module does not import Vue runtime UI, a router, or a global state library.
 */

import { createAppDependencies } from "@/app/di";
import type { AuthTokenProvider } from "@/app/auth/auth_token_provider";
import { AuthenticatedApiClient } from "@/shared/contracts/api_client";
import {
  createOnboardingController,
  type OnboardingController,
} from "../application/onboarding_controller";
import {
  createOperationIdLifecycle,
  type OperationIdEntropy,
} from "../application/operation_id";
import { createScreenResolveClient } from "../application/resolve_screen";
import { createSubmitProfileMutation } from "../application/submit_profile_mutation";
import {
  createLanguageProfileForm,
  type LanguageProfileForm,
} from "../domain/language_profile_form";
import { createGuidedRendererRegistry } from "./renderer";

export type GuidedOnboardingCompositionOptions = {
  readonly authTokenProvider?: AuthTokenProvider;
  readonly fetch?: typeof fetch;
  readonly origin?: string;
  readonly form?: LanguageProfileForm;
  readonly entropy?: OperationIdEntropy;
};

export type GuidedOnboardingComposition = {
  readonly controller: OnboardingController;
  readonly form: LanguageProfileForm;
};

/**
 * Compose the guided-baseline controller. Omitted auth selects T193 production
 * composition (RV-SEC-010). Tests MUST pass a provider or a prebuilt controller.
 */
export function createGuidedOnboardingController(
  options: GuidedOnboardingCompositionOptions = {},
): GuidedOnboardingComposition {
  const authTokenProvider =
    options.authTokenProvider ?? createAppDependencies().authTokenProvider;
  const api = new AuthenticatedApiClient({
    auth: authTokenProvider,
    ...(options.fetch === undefined ? {} : { fetch: options.fetch }),
    ...(options.origin === undefined ? {} : { origin: options.origin }),
  });
  const operationIds = createOperationIdLifecycle(
    options.entropy === undefined ? {} : { entropy: options.entropy },
  );
  const form = options.form ?? createLanguageProfileForm();
  const registry = createGuidedRendererRegistry();
  const controller = createOnboardingController({
    resolve: createScreenResolveClient(api),
    submit: createSubmitProfileMutation(api, operationIds),
    operationIds,
    form,
    registry,
  });
  return { controller, form };
}
