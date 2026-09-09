/**
 * Renderer registry index (T202, T203).
 *
 * FR-SCR-004: only closed-union ScreenComponentType values are registered.
 * FR-EXP-003: compact selector is the experiment primary that selects all roles
 * on one screen; it is registered separately from guided-baseline types.
 * Plan UI / ADR-0006: Vue Composition API only — no router or global state
 * library.
 */
import type { Component } from "vue";
import CompactLanguageProfileSelector from "../components/compact_language_profile_selector.vue";
import GuidedLanguageProfileSelectionFallback from "../components/guided_language_profile_selection_fallback.vue";
import LanguageProfileConfirmation from "../components/language_profile_confirmation.vue";
import LanguageProfileSubmission from "../components/language_profile_submission.vue";
import LanguageRoleSelector from "../components/language_role_selector.vue";
import LearningLanguageSelectorFallback from "../components/learning_language_selector_fallback.vue";
import NativeLanguageSelectorFallback from "../components/native_language_selector_fallback.vue";
import ProfileSummaryFallback from "../components/profile_summary_fallback.vue";
import ProgressIndicator from "../components/progress_indicator.vue";
import RoleExplanation from "../components/role_explanation.vue";
import SubmissionFallback from "../components/submission_fallback.vue";
import TargetLanguageSelectorFallback from "../components/target_language_selector_fallback.vue";
import TextNoticeFallback from "../components/text_notice_fallback.vue";
import ValidationSummary from "../components/validation_summary.vue";
import {
  createRendererRegistry,
  type RendererRegistry,
  type ScreenComponentType,
} from "./registry";

export * from "./registry";

/**
 * Guided-baseline component types from T196, T197, T198, T200, and T201.
 * Excludes `compact_language_profile_selector`, which T203 registers separately.
 */
export const GUIDED_BASELINE_COMPONENT_TYPES = [
  "role_explanation",
  "language_role_selector",
  "guided_language_profile_selection_fallback",
  "language_profile_confirmation",
  "language_profile_submission",
  "text_notice_fallback",
  "native_language_selector_fallback",
  "learning_language_selector_fallback",
  "target_language_selector_fallback",
  "profile_summary_fallback",
  "submission_fallback",
  "progress_indicator",
  "validation_summary",
] as const satisfies readonly ScreenComponentType[];

export type GuidedBaselineComponentType =
  (typeof GUIDED_BASELINE_COMPONENT_TYPES)[number];

const GUIDED_BASELINE_RENDERERS: {
  readonly [Type in GuidedBaselineComponentType]: Component;
} = {
  role_explanation: RoleExplanation,
  language_role_selector: LanguageRoleSelector,
  guided_language_profile_selection_fallback:
    GuidedLanguageProfileSelectionFallback,
  language_profile_confirmation: LanguageProfileConfirmation,
  language_profile_submission: LanguageProfileSubmission,
  text_notice_fallback: TextNoticeFallback,
  native_language_selector_fallback: NativeLanguageSelectorFallback,
  learning_language_selector_fallback: LearningLanguageSelectorFallback,
  target_language_selector_fallback: TargetLanguageSelectorFallback,
  profile_summary_fallback: ProfileSummaryFallback,
  submission_fallback: SubmissionFallback,
  progress_indicator: ProgressIndicator,
  validation_summary: ValidationSummary,
};

export function registerGuidedBaselineComponents(
  registry: RendererRegistry,
): void {
  for (const componentType of GUIDED_BASELINE_COMPONENT_TYPES) {
    registry.register(componentType, GUIDED_BASELINE_RENDERERS[componentType]);
  }
}

export function createGuidedRendererRegistry(): RendererRegistry {
  const registry = createRendererRegistry();
  registerGuidedBaselineComponents(registry);
  return registry;
}

export const COMPACT_SELECTOR_COMPONENT_TYPE =
  "compact_language_profile_selector" as const satisfies ScreenComponentType;

export function registerCompactSelectorComponent(
  registry: RendererRegistry,
): void {
  registry.register(
    COMPACT_SELECTOR_COMPONENT_TYPE,
    CompactLanguageProfileSelector,
  );
}

/**
 * Compact-capable index (T203): guided-baseline renderers plus the compact
 * experiment primary so compact documents can still use declared guided
 * fallbacks (FR-EXP-003, FR-SCR-004/009).
 */
export function createCompactRendererRegistry(): RendererRegistry {
  const registry = createGuidedRendererRegistry();
  registerCompactSelectorComponent(registry);
  return registry;
}
