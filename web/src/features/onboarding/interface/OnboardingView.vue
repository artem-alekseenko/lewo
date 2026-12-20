<script lang="ts" setup>
/**
 * Top-level onboarding view (T215, T217).
 *
 * Composes T208 resolve, T202 renderer registry, T205 form state, T204 actions,
 * and T211 submit through the T214 controller (FR-SCR-001..009, plan UI).
 * After the guided baseline path, T217 supplies required-control DOM evidence
 * so the controller can compose T212 event emitters and the T213 exposure gate
 * for experiment-capable documents (FR-EXP-007/009/010, RISK-007).
 * Compatibility fallback renders an explicit local fallback and continues into
 * that limited local screen only after the Continue control is activated.
 * `safe_fallback_rendered` is acknowledged only after that continuation and
 * mounted, visible, accessibility-tree, and operable evidence exist
 * (FR-EXP-009 `local_fallback_operable`). Repeated Continue activation is
 * ignored while acknowledgement is in flight so at most one fallback event
 * is posted.
 * Does not import a router or global state library (T216 boots this view).
 */
import {
  computed,
  nextTick,
  onMounted,
  onUnmounted,
  ref,
  shallowRef,
  watch,
  type Component,
} from "vue";
import type { AuthTokenProvider } from "@/app/auth/auth_token_provider";
import { formatLocalizedCopy } from "@/shared/i18n";
import type {
  OnboardingController,
  OnboardingControllerPhase,
  OnboardingControllerSnapshot,
} from "../application/onboarding_controller";
import type { RequiredControlRef } from "../application/exposure_gate";
import ValidationSummary from "./components/validation_summary.vue";
import {
  optionLabel,
  readLanguageCatalog,
  type CompactAdvancePayload,
  type ConfirmRolePayload,
} from "./components/language_selector_model";
import { providePresentationLocale } from "./presentation_locale";
import { useDocumentPresentation } from "./rtl";
import {
  errorIdForIssue,
  errorSummaryFocusKey,
  firstInvalidRequiredSectionIndex,
  joinDescribedBy,
  useOnboardingFocus,
  validationIssuesForSection,
  validationIssuesFromSubmitResult,
} from "./focus";
import type {
  AdvanceActionView,
  ExitOnboardingActionView,
  GoBackActionView,
  SubmitLanguageProfileActionView,
} from "./components/semantic_copy";
import { createGuidedOnboardingController } from "./compose_guided_onboarding";
import type {
  RenderedSection,
  ScreenComponentType,
} from "./renderer/registry";
import "./styles/onboarding.css";

const CATALOG_COMPONENT_TYPES = new Set<ScreenComponentType>([
  "language_role_selector",
  "native_language_selector_fallback",
  "learning_language_selector_fallback",
  "target_language_selector_fallback",
  "guided_language_profile_selection_fallback",
  "compact_language_profile_selector",
]);

const CONFIRMATION_COMPONENT_TYPES = new Set<ScreenComponentType>([
  "language_profile_confirmation",
]);

const DOCUMENT_PHASES = new Set<OnboardingControllerPhase>([
  "rendering",
  "editing",
  "submitting",
]);

const PHASE_COPY: {
  readonly [Phase in OnboardingControllerPhase]: {
    readonly messageId: string;
    readonly fallbackText: string;
  };
} = {
  resolving: {
    messageId: "onboarding.status.resolving",
    fallbackText: "Loading onboarding.",
  },
  rendering: {
    messageId: "onboarding.status.rendering",
    fallbackText: "Preparing onboarding.",
  },
  editing: {
    messageId: "onboarding.status.editing",
    fallbackText: "Complete your language profile.",
  },
  submitting: {
    messageId: "onboarding.status.submitting",
    fallbackText: "Saving language profile.",
  },
  completed: {
    messageId: "onboarding.status.completed",
    fallbackText: "Language profile saved.",
  },
  compatibility_fallback: {
    messageId: "onboarding.status.compatibility_fallback",
    fallbackText: "This screen cannot be shown safely.",
  },
  authentication_paused: {
    messageId: "onboarding.status.authentication_paused",
    fallbackText: "Sign-in is required to continue.",
  },
  reconnect_required: {
    messageId: "onboarding.status.reconnect_required",
    fallbackText: "Connection lost. Try again.",
  },
  terminal_failure: {
    messageId: "onboarding.status.terminal_failure",
    fallbackText: "Onboarding could not continue.",
  },
};

const props = defineProps<{
  controller?: OnboardingController;
  authTokenProvider?: AuthTokenProvider;
  fetch?: typeof fetch;
  origin?: string;
}>();

/** T043: the application shell switches to vocabulary after completion. */
const emit = defineEmits<{ completed: [] }>();

const composition = props.controller ? undefined : createGuidedOnboardingController({
    ...(props.authTokenProvider === undefined
      ? {}
      : { authTokenProvider: props.authTokenProvider }),
    ...(props.fetch === undefined ? {} : { fetch: props.fetch }),
    ...(props.origin === undefined ? {} : { origin: props.origin }),
  });
const controller = props.controller ?? composition!.controller;

const snapshot = shallowRef<OnboardingControllerSnapshot>(
  controller.getSnapshot(),
);

const viewRoot = ref<HTMLElement | null>(null);
const requiredSectionHost = ref<HTMLElement | null>(null);
const safeFallbackHost = ref<HTMLElement | null>(null);
const fallbackAcknowledgePending = ref(false);
const fallbackContinueDisabled = ref(false);

const stop = controller.subscribe(() => {
  snapshot.value = controller.getSnapshot();
});

onMounted(() => {
  void controller.start();
});

onUnmounted(() => { stop(); void composition?.accountGuard.markPrincipalUncertain(); });

watch(
  () => snapshot.value.phase,
  (phase) => {
    if (phase === "completed") {
      emit("completed");
    }
  },
);

function requiredInteractiveControls(
  host: HTMLElement | null,
): RequiredControlRef[] {
  if (host === null) {
    return [];
  }
  const controls: RequiredControlRef[] = [];
  for (const node of host.querySelectorAll("[data-action-type]")) {
    if (node instanceof HTMLElement) {
      controls.push(node);
    }
  }
  return controls;
}

watch(
  () => snapshot.value.phase,
  async (phase) => {
    if (phase !== "compatibility_fallback") {
      fallbackAcknowledgePending.value = false;
      fallbackContinueDisabled.value = false;
    }
    if (phase !== "rendering") {
      return;
    }
    let host: HTMLElement | null = null;
    let controls: RequiredControlRef[] = [];
    for (let attempt = 0; attempt < 5; attempt += 1) {
      await nextTick();
      host = requiredSectionHost.value;
      controls = requiredInteractiveControls(host);
      if (host !== null && controls.length > 0) {
        break;
      }
    }
    await controller.acknowledgeRendered({
      host,
      requiredControls: controls,
    });
  },
  { flush: "post", immediate: true },
);

const catalog = computed(() =>
  readLanguageCatalog(snapshot.value.document?.catalog),
);

const visibleRequired = computed((): RenderedSection | undefined => {
  const plan = snapshot.value.renderPlan;
  if (plan === undefined || plan.kind !== "render") {
    return undefined;
  }
  return plan.required[snapshot.value.visibleRequiredSectionIndex];
});

const visibleOptional = computed((): readonly RenderedSection[] => {
  const plan = snapshot.value.renderPlan;
  if (plan === undefined || plan.kind !== "render") {
    return [];
  }
  return plan.optional.filter(
    (section): section is RenderedSection => section.kind === "render",
  );
});

const showsDocument = computed(() => DOCUMENT_PHASES.has(snapshot.value.phase));

const documentPresentation = useDocumentPresentation(
  () => snapshot.value.document,
);

const documentLocale = providePresentationLocale(() => snapshot.value.document);

const phaseCopy = computed(() => {
  const copy = PHASE_COPY[snapshot.value.phase];
  return {
    ...copy,
    text: formatLocalizedCopy(copy, documentLocale.value),
  };
});

const validationIssues = computed(() =>
  validationIssuesFromSubmitResult(snapshot.value.submitResult),
);

watch(
  () => errorSummaryFocusKey(snapshot.value.submitResult),
  (key) => {
    if (key === undefined) {
      return;
    }
    const plan = snapshot.value.renderPlan;
    if (plan === undefined || plan.kind !== "render") {
      return;
    }
    const index = firstInvalidRequiredSectionIndex(
      plan.required,
      validationIssues.value,
    );
    if (index !== undefined) {
      controller.revealRequiredSection(index);
    }
  },
  { flush: "sync" },
);

const visibleValidationIssues = computed(() =>
  validationIssuesForSection(visibleRequired.value, validationIssues.value),
);

const validationComponent = computed(() => {
  const issues = visibleValidationIssues.value;
  if (issues.length === 0) {
    return undefined;
  }
  return {
    componentType: "validation_summary",
    variant: "default",
    componentId: "onboarding-validation",
    heading: {
      messageId: "onboarding.validation.heading",
      fallbackText: "Fix the following.",
    },
    issues: issues.map((issue) => ({
      code: issue.code,
      field: issue.field,
      messageId: issue.messageId,
      ...(issue.arguments === undefined ? {} : { arguments: issue.arguments }),
    })),
  };
});

useOnboardingFocus({
  root: viewRoot,
  stepKey: () =>
    showsDocument.value && visibleRequired.value !== undefined
      ? `${visibleRequired.value.sectionId}:${snapshot.value.visibleRequiredSectionIndex}`
      : undefined,
  errorSummaryFocusKey: () =>
    errorSummaryFocusKey(snapshot.value.submitResult),
});

const nativeLanguageDisplay = computed(() =>
  displayForOptionId(snapshot.value.form.nativeLanguageOptionId),
);

const learningLanguageDisplay = computed(() =>
  displayForOptionId(snapshot.value.form.learningLanguageOptionId),
);

const targetLanguagesDisplay = computed(() =>
  snapshot.value.form.targetLanguageOptionIds.map((optionId) =>
    displayForOptionId(optionId),
  ),
);

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/**
 * Guided selectors confirm a role but do not carry an advance control.
 * After a successful confirm_role, native navigation reuses a document-issued
 * allowlisted advance action (FR-SCR-003/004).
 *
 * Guided-selection fallback hosts native, learning, and target on one required
 * section. Advancing after the first nested confirm would leave remaining
 * required selections unreachable (T239 / AC-US5-001). Stay on that section
 * until the language set is complete, then reuse the same document-issued
 * advance.
 */
function documentActionOfType(
  value: unknown,
  actionType: string,
): Record<string, unknown> | undefined {
  if (Array.isArray(value)) {
    for (const item of value) {
      const found = documentActionOfType(item, actionType);
      if (found !== undefined) {
        return found;
      }
    }
    return undefined;
  }
  if (!isRecord(value)) {
    return undefined;
  }
  if (
    value.actionType === actionType &&
    typeof value.actionId === "string" &&
    value.actionId.length > 0
  ) {
    return value;
  }
  for (const nested of Object.values(value)) {
    const found = documentActionOfType(nested, actionType);
    if (found !== undefined) {
      return found;
    }
  }
  return undefined;
}

function displayForOptionId(optionId: string | undefined): string {
  if (optionId === undefined) {
    return "";
  }
  const option = catalog.value?.languages.find(
    (item) => item.optionId === optionId,
  );
  return option === undefined
    ? optionId
    : optionLabel(option, documentLocale.value).name;
}

function vueRenderer(value: unknown): Component | undefined {
  if (typeof value === "function") {
    return value as Component;
  }
  if (typeof value === "object" && value !== null) {
    return value as Component;
  }
  return undefined;
}

function sectionBindings(section: RenderedSection): Record<string, unknown> {
  const bindings: Record<string, unknown> = {
    component: section.component,
    locale: documentLocale.value,
  };
  if (CATALOG_COMPONENT_TYPES.has(section.componentType)) {
    bindings.catalog = snapshot.value.document?.catalog;
  }
  if (CONFIRMATION_COMPONENT_TYPES.has(section.componentType)) {
    bindings.nativeLanguageDisplay = nativeLanguageDisplay.value;
    bindings.learningLanguageDisplay = learningLanguageDisplay.value;
    bindings.targetLanguagesDisplay = targetLanguagesDisplay.value;
  }
  if (
    section.componentType === "language_role_selector" ||
    section.componentType === "native_language_selector_fallback" ||
    section.componentType === "learning_language_selector_fallback" ||
    section.componentType === "target_language_selector_fallback"
  ) {
    const hostedIssues = validationIssuesForSection(
      section,
      validationIssues.value,
    );
    if (hostedIssues.length > 0) {
      bindings.controlInvalid = true;
      bindings.errorDescribedBy = joinDescribedBy(
        ...hostedIssues.map((issue) =>
          errorIdForIssue(issue.field, issue.code),
        ),
      );
    }
  }
  return bindings;
}

async function dispatchCandidate(candidate: unknown): Promise<void> {
  await controller.dispatchAction(candidate);
}

async function onAdvance(
  payload: AdvanceActionView | CompactAdvancePayload,
): Promise<void> {
  await dispatchCandidate(payload);
}

async function onGoBack(action: GoBackActionView): Promise<void> {
  await dispatchCandidate(action);
}

function guidedFallbackLanguageSetIncomplete(): boolean {
  if (
    visibleRequired.value?.componentType !==
    "guided_language_profile_selection_fallback"
  ) {
    return false;
  }
  const form = snapshot.value.form;
  return (
    form.nativeLanguageOptionId === undefined ||
    form.learningLanguageOptionId === undefined ||
    form.targetLanguageOptionIds.length === 0
  );
}

async function onConfirmRole(payload: ConfirmRolePayload): Promise<void> {
  const result = await controller.dispatchAction(payload);
  if (result.kind !== "dispatched") {
    return;
  }
  if (guidedFallbackLanguageSetIncomplete()) {
    return;
  }
  const advance = documentActionOfType(snapshot.value.document, "advance");
  if (advance !== undefined) {
    await controller.dispatchAction(advance);
  }
}

async function onSubmitLanguageProfile(
  action: SubmitLanguageProfileActionView,
): Promise<void> {
  await dispatchCandidate(action);
}

async function onExitOnboarding(
  action: ExitOnboardingActionView,
): Promise<void> {
  await dispatchCandidate(action);
}

function onResumeAfterAuthentication(): void {
  void controller.resumeAfterAuthentication();
}

function onRetryReconnect(): void {
  void controller.retryReconnect();
}

async function onContinueSafeFallback(): Promise<void> {
  if (fallbackAcknowledgePending.value || fallbackContinueDisabled.value) {
    return;
  }
  fallbackAcknowledgePending.value = true;
  try {
    await controller.continueSafeLocalFallback();
    await nextTick();
    const host = safeFallbackHost.value;
    const controls = requiredInteractiveControls(host);
    const acknowledged = controller.acknowledgeRendered({
      host,
      requiredControls: controls,
    });
    fallbackContinueDisabled.value = true;
    await acknowledged;
  } finally {
    fallbackAcknowledgePending.value = false;
    fallbackContinueDisabled.value = false;
  }
}
</script>

<template>
  <div
    ref="viewRoot"
    class="onboarding-view"
    :lang="documentPresentation.lang"
    :dir="documentPresentation.dir"
    :data-phase="snapshot.phase"
    :aria-busy="snapshot.phase === 'resolving' || snapshot.phase === 'submitting'"
  >
    <p
      class="onboarding-view__status"
      role="status"
      aria-live="polite"
      :data-message-id="phaseCopy.messageId"
      :data-fallback-reason="snapshot.failure?.reason"
    >
      {{ phaseCopy.text }}
    </p>

    <div
      v-if="showsDocument && visibleRequired"
      class="onboarding-view__document"
    >
      <div
        v-for="section in visibleOptional"
        :key="`optional-${section.sectionId}`"
        class="onboarding-view__optional"
        :data-section-id="section.sectionId"
        :data-section-source="section.source"
      >
        <component
          :is="vueRenderer(section.renderer)"
          v-bind="sectionBindings(section)"
        />
      </div>
      <ValidationSummary
        v-if="validationComponent"
        :component="validationComponent"
        :locale="documentLocale"
      />
      <div
        ref="requiredSectionHost"
        class="onboarding-view__required"
        :data-section-id="visibleRequired.sectionId"
        :data-section-source="visibleRequired.source"
        :data-component-type="visibleRequired.componentType"
      >
        <component
          :is="vueRenderer(visibleRequired.renderer)"
          v-bind="sectionBindings(visibleRequired)"
          @advance="onAdvance"
          @go-back="onGoBack"
          @confirm-role="onConfirmRole"
          @submit-language-profile="onSubmitLanguageProfile"
          @exit-onboarding="onExitOnboarding"
        />
      </div>
    </div>

    <div
      v-if="snapshot.phase === 'compatibility_fallback'"
      ref="safeFallbackHost"
      class="onboarding-view__safe-fallback"
      :class="{
        'onboarding-view__safe-fallback--continued': snapshot.safeFallbackContinued,
      }"
      data-fallback-kind="safe_local_fallback"
      :data-fallback-continued="snapshot.safeFallbackContinued ? 'true' : undefined"
    >
      <p class="onboarding-view__safe-fallback-body">
        {{
          snapshot.safeFallbackContinued
            ? "Limited local onboarding is active."
            : "Onboarding will continue with a limited local screen."
        }}
      </p>
      <p
        v-if="snapshot.safeFallbackContinued"
        class="onboarding-view__limited-local"
        data-fallback-screen="limited_local"
      >
        This local fallback is the active onboarding screen.
      </p>
      <button
        type="button"
        class="onboarding-view__safe-fallback-control"
        data-action="continue-safe-local-fallback"
        data-action-type="safe_local_fallback"
        :disabled="fallbackContinueDisabled"
        :aria-busy="fallbackAcknowledgePending ? 'true' : undefined"
        :aria-pressed="snapshot.safeFallbackContinued ? 'true' : 'false'"
        @click="onContinueSafeFallback"
      >
        Continue
      </button>
    </div>

    <div
      v-if="snapshot.phase === 'authentication_paused'"
      class="onboarding-view__recovery"
    >
      <button
        type="button"
        class="onboarding-view__resume"
        data-action="resume-after-authentication"
        @click="onResumeAfterAuthentication"
      >
        Continue after sign-in
      </button>
    </div>
    <div
      v-if="snapshot.phase === 'reconnect_required'"
      class="onboarding-view__recovery"
    >
      <button
        type="button"
        class="onboarding-view__retry"
        data-action="retry-reconnect"
        @click="onRetryReconnect"
      >
        Try again
      </button>
    </div>
  </div>
</template>

<style scoped>
.onboarding-view {
  display: flex;
  flex-direction: column;
  gap: 1.5rem;
  box-sizing: border-box;
  max-inline-size: 40rem;
  color: oklch(0.25 0.03 260);
}

.onboarding-view__status {
  margin-block: 0;
  font-size: 1rem;
  line-height: 1.5;
}

.onboarding-view__document,
.onboarding-view__optional,
.onboarding-view__required,
.onboarding-view__recovery,
.onboarding-view__safe-fallback {
  display: flex;
  flex-direction: column;
  gap: 1.5rem;
}

.onboarding-view__safe-fallback-body {
  margin-block: 0;
  font-size: 1rem;
  line-height: 1.5;
}

.onboarding-view__limited-local {
  margin-block: 0;
  font-size: 1rem;
  line-height: 1.5;
}

.onboarding-view__resume,
.onboarding-view__retry,
.onboarding-view__safe-fallback-control {
  align-self: start;
  padding-block: 0.5rem;
  padding-inline: 1rem;
  border: 0.125rem solid transparent;
  border-radius: 0.375rem;
  color: oklch(0.99 0.01 260);
  background-color: oklch(0.38 0.1 260);
  font: inherit;
  cursor: pointer;
}

.onboarding-view__resume:focus-visible,
.onboarding-view__retry:focus-visible,
.onboarding-view__safe-fallback-control:focus-visible {
  outline: 0.125rem solid oklch(0.45 0.12 260);
  outline-offset: 0.125rem;
}

.onboarding-view__safe-fallback-control:disabled {
  cursor: not-allowed;
  color: oklch(0.99 0.01 260);
  background-color: oklch(0.45 0.04 260);
}
</style>
