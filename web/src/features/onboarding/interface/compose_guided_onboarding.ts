/**
 * Guided-baseline onboarding composition (T215, T217).
 *
 * Wires T193 auth DI, T189 authenticated API, T207 OperationId lifecycle, T208
 * resolve, T211 submit, T205 form state, the T203 compact-capable renderer
 * registry (guided baseline plus compact selector), the T214 controller, T212
 * event emitters, and the T213 exposure gate. FR-EXP-002/003 require reporting
 * both guided and compact so the backend can select mutually supported
 * components and variants.
 *
 * Guided-without-assignment documents still omit events and exposure. Assigned
 * experiment-capable documents (guided or compact) compose emitters and the
 * exposure gate (FR-EXP-007/009/010, RISK-007).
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
import { createOnboardingEventClient } from "../application/events";
import {
  createOperationIdLifecycle,
  type OperationIdEntropy,
} from "../application/operation_id";
import {
  DEFAULT_WEB_APPLICATION_VERSION,
  createScreenResolveClient,
} from "../application/resolve_screen";
import { createSubmitProfileMutation } from "../application/submit_profile_mutation";
import {
  createLanguageProfileForm,
  type LanguageProfileForm,
} from "../domain/language_profile_form";
import { createCompactRendererRegistry } from "./renderer";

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
 * Compose the experiment-capable controller. Guided documents keep the T215
 * baseline path; compact-assigned documents are mutually supported (FR-EXP-002).
 * Omitted auth selects T193 production composition (RV-SEC-010). Tests MUST
 * pass a provider or a prebuilt controller.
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
  const registry = createCompactRendererRegistry();
  const events = createOnboardingEventClient(api);
  const controller = createOnboardingController({
    resolve: createScreenResolveClient(api),
    submit: createSubmitProfileMutation(api, operationIds),
    operationIds,
    form,
    registry,
    events,
    eventApi: api,
    applicationVersion: DEFAULT_WEB_APPLICATION_VERSION,
  });
  return { controller, form };
}
