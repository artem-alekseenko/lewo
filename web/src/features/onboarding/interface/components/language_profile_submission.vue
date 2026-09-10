<script lang="ts" setup>
/**
 * Guided-baseline submission primary (T200, FR-SCR-003).
 *
 * Client owns layout and native submit/exit controls. Does not persist the
 * profile (T205/T211), register a renderer (T202), or dispatch actions (T204).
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

export type LanguageProfileSubmissionView = {
  readonly componentType: "language_profile_submission";
  readonly variant: "default";
  readonly componentId: string;
  readonly heading: LocalizedCopyView;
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

const view = computed((): LanguageProfileSubmissionView | undefined => {
  const value = props.component;
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    return undefined;
  }
  const record = value as Record<string, unknown>;
  const componentId = record.componentId;
  const heading = readLocalizedCopy(record.heading);
  const body = readLocalizedCopy(record.body);
  const submitAction = readSubmitLanguageProfileAction(record.submitAction);
  const exitAction = readExitOnboardingAction(record.exitAction);
  if (
    record.componentType !== "language_profile_submission" ||
    record.variant !== "default" ||
    typeof componentId !== "string" ||
    componentId.length === 0 ||
    heading === undefined ||
    body === undefined ||
    submitAction === undefined ||
    exitAction === undefined
  ) {
    return undefined;
  }
  return {
    componentType: "language_profile_submission",
    variant: "default",
    componentId,
    heading,
    body,
    submitAction,
    exitAction,
  };
});

const headingId = computed(() =>
  view.value === undefined ? undefined : `${view.value.componentId}-heading`,
);

const headingText = computed(() =>
  view.value === undefined ? "" : visibleCopy(view.value.heading),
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
    : submitButtonClass(
        "language-profile-submission",
        view.value.submitAction.emphasis,
      ),
);

const exitClass = computed(() =>
  view.value === undefined
    ? ""
    : exitButtonClass(
        "language-profile-submission",
        view.value.exitAction.emphasis,
      ),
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
    class="language-profile-submission"
    :aria-labelledby="headingId"
    :data-component-id="view.componentId"
    :data-component-type="view.componentType"
    :data-variant="view.variant"
  >
    <h2
      :id="headingId"
      class="language-profile-submission__heading"
      tabindex="-1"
      :data-message-id="view.heading.messageId"
    >
      {{ headingText }}
    </h2>
    <p
      class="language-profile-submission__body"
      :data-message-id="view.body.messageId"
    >
      {{ bodyText }}
    </p>
    <div class="language-profile-submission__actions">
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
.language-profile-submission {
  display: flex;
  flex-direction: column;
  gap: 1rem;
  max-inline-size: 40rem;
  color: oklch(0.25 0.03 260);
}

.language-profile-submission__heading {
  margin-block: 0;
  font-size: 1.375rem;
  line-height: 1.3;
  font-weight: 600;
}

.language-profile-submission__heading:focus-visible {
  outline: 0.125rem solid oklch(0.45 0.12 260);
  outline-offset: 0.125rem;
}

.language-profile-submission__body {
  margin-block: 0;
  font-size: 1rem;
  line-height: 1.5;
}

.language-profile-submission__actions {
  display: flex;
  flex-wrap: wrap;
  gap: 0.75rem;
}

.language-profile-submission__submit,
.language-profile-submission__exit {
  align-self: start;
  padding-block: 0.5rem;
  padding-inline: 1rem;
  border: 0.125rem solid transparent;
  border-radius: 0.375rem;
  font: inherit;
  cursor: pointer;
}

.language-profile-submission__submit:focus-visible,
.language-profile-submission__exit:focus-visible {
  outline: 0.125rem solid oklch(0.45 0.12 260);
  outline-offset: 0.125rem;
}

.language-profile-submission__submit--primary,
.language-profile-submission__exit--primary {
  color: oklch(0.99 0.01 260);
  background-color: oklch(0.38 0.1 260);
}

.language-profile-submission__submit--secondary,
.language-profile-submission__exit--secondary {
  color: oklch(0.25 0.03 260);
  background-color: oklch(0.94 0.02 260);
  border-color: oklch(0.55 0.05 260);
}

.language-profile-submission__submit--quiet,
.language-profile-submission__exit--quiet {
  color: oklch(0.32 0.04 260);
  background-color: transparent;
}
</style>
