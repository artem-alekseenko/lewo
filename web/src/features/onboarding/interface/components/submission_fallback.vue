<script lang="ts" setup>
/**
 * Guided-baseline submission fallback (T200, FR-SCR-003, FR-SCR-009).
 *
 * Independently supportable of language_profile_submission. Does not register
 * a renderer (T202) or dispatch actions (T204).
 */
import { computed } from "vue";
import {
  exitButtonClass,
  readExitOnboardingAction,
  readLocalizedCopy,
  readSubmitLanguageProfileAction,
  submitButtonClass,
  type ExitOnboardingActionView,
  type LocalizedCopyView,
  type SubmitLanguageProfileActionView,
} from "./semantic_copy";
import { useLocalizedCopy } from "./use_localized_copy";

export type SubmissionFallbackView = {
  readonly componentType: "submission_fallback";
  readonly variant: "default";
  readonly componentId: string;
  readonly body: LocalizedCopyView;
  readonly submitAction: SubmitLanguageProfileActionView;
  readonly exitAction: ExitOnboardingActionView;
};

const props = defineProps<{
  component: unknown;
  locale?: string;
}>();

const emit = defineEmits<{
  submitLanguageProfile: [action: SubmitLanguageProfileActionView];
  exitOnboarding: [action: ExitOnboardingActionView];
}>();

const { visibleCopy } = useLocalizedCopy(() => props.locale);

const view = computed((): SubmissionFallbackView | undefined => {
  const value = props.component;
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    return undefined;
  }
  const record = value as Record<string, unknown>;
  const componentId = record.componentId;
  const body = readLocalizedCopy(record.body);
  const submitAction = readSubmitLanguageProfileAction(record.submitAction);
  const exitAction = readExitOnboardingAction(record.exitAction);
  if (
    record.componentType !== "submission_fallback" ||
    record.variant !== "default" ||
    typeof componentId !== "string" ||
    componentId.length === 0 ||
    body === undefined ||
    submitAction === undefined ||
    exitAction === undefined
  ) {
    return undefined;
  }
  return {
    componentType: "submission_fallback",
    variant: "default",
    componentId,
    body,
    submitAction,
    exitAction,
  };
});

const bodyId = computed(() =>
  view.value === undefined ? undefined : `${view.value.componentId}-body`,
);

const bodyText = computed(() =>
  view.value === undefined ? "" : visibleCopy(view.value.body),
);

const submitLabel = computed(() =>
  view.value === undefined ? "" : visibleCopy(view.value.submitAction.label),
);

const exitLabel = computed(() =>
  view.value === undefined ? "" : visibleCopy(view.value.exitAction.label),
);

const submitClass = computed(() =>
  view.value === undefined
    ? ""
    : submitButtonClass("submission-fallback", view.value.submitAction.emphasis),
);

const exitClass = computed(() =>
  view.value === undefined
    ? ""
    : exitButtonClass("submission-fallback", view.value.exitAction.emphasis),
);

function onSubmit(): void {
  if (view.value === undefined) {
    return;
  }
  emit("submitLanguageProfile", view.value.submitAction);
}

function onExit(): void {
  if (view.value === undefined) {
    return;
  }
  emit("exitOnboarding", view.value.exitAction);
}
</script>

<template>
  <section
    v-if="view"
    class="submission-fallback"
    :aria-labelledby="bodyId"
    :data-component-id="view.componentId"
    :data-component-type="view.componentType"
    :data-variant="view.variant"
  >
    <p
      :id="bodyId"
      class="submission-fallback__body"
      tabindex="-1"
      :data-message-id="view.body.messageId"
    >
      {{ bodyText }}
    </p>
    <div class="submission-fallback__actions">
      <button
        type="button"
        :class="exitClass"
        :data-action-id="view.exitAction.actionId"
        :data-action-type="view.exitAction.actionType"
        :data-message-id="view.exitAction.label.messageId"
        @click="onExit"
      >
        {{ exitLabel }}
      </button>
      <button
        type="button"
        :class="submitClass"
        :data-action-id="view.submitAction.actionId"
        :data-action-type="view.submitAction.actionType"
        :data-message-id="view.submitAction.label.messageId"
        @click="onSubmit"
      >
        {{ submitLabel }}
      </button>
    </div>
  </section>
</template>

<style scoped>
.submission-fallback {
  display: flex;
  flex-direction: column;
  gap: 1rem;
  max-inline-size: 40rem;
  color: oklch(0.25 0.03 260);
}

.submission-fallback__body {
  margin-block: 0;
  font-size: 1rem;
  line-height: 1.5;
}

.submission-fallback__body:focus-visible {
  outline: 0.125rem solid oklch(0.45 0.12 260);
  outline-offset: 0.125rem;
}

.submission-fallback__actions {
  display: flex;
  flex-wrap: wrap;
  gap: 0.75rem;
}

.submission-fallback__submit,
.submission-fallback__exit {
  align-self: start;
  padding-block: 0.5rem;
  padding-inline: 1rem;
  border: 0.125rem solid transparent;
  border-radius: 0.375rem;
  font: inherit;
  cursor: pointer;
}

.submission-fallback__submit:focus-visible,
.submission-fallback__exit:focus-visible {
  outline: 0.125rem solid oklch(0.45 0.12 260);
  outline-offset: 0.125rem;
}

.submission-fallback__submit--primary,
.submission-fallback__exit--primary {
  color: oklch(0.99 0.01 260);
  background-color: oklch(0.38 0.1 260);
}

.submission-fallback__submit--secondary,
.submission-fallback__exit--secondary {
  color: oklch(0.25 0.03 260);
  background-color: oklch(0.94 0.02 260);
  border-color: oklch(0.55 0.05 260);
}

.submission-fallback__submit--quiet,
.submission-fallback__exit--quiet {
  color: oklch(0.32 0.04 260);
  background-color: transparent;
}
</style>
