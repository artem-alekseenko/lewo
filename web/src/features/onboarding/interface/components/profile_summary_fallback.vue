<script lang="ts" setup>
/**
 * Guided-baseline confirmation fallback (T200, FR-SCR-003, FR-SCR-009).
 *
 * Independently supportable of language_profile_confirmation. Does not register
 * a renderer (T202) or dispatch actions (T204).
 */
import { computed } from "vue";
import {
  backButtonClass,
  confirmButtonClass,
  readAdvanceAction,
  readGoBackAction,
  readLocalizedCopy,
  type AdvanceActionView,
  type GoBackActionView,
  type LocalizedCopyView,
} from "./semantic_copy";
import { useLocalizedCopy } from "./use_localized_copy";

export type ProfileSummaryFallbackView = {
  readonly componentType: "profile_summary_fallback";
  readonly variant: "default";
  readonly componentId: string;
  readonly heading: LocalizedCopyView;
  readonly confirmAction: AdvanceActionView;
  readonly backAction: GoBackActionView;
};

const props = defineProps<{
  component: unknown;
  locale?: string;
}>();

const emit = defineEmits<{
  advance: [action: AdvanceActionView];
  goBack: [action: GoBackActionView];
}>();

const { visibleCopy } = useLocalizedCopy(() => props.locale);

const view = computed((): ProfileSummaryFallbackView | undefined => {
  const value = props.component;
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    return undefined;
  }
  const record = value as Record<string, unknown>;
  const componentId = record.componentId;
  const heading = readLocalizedCopy(record.heading);
  const confirmAction = readAdvanceAction(record.confirmAction);
  const backAction = readGoBackAction(record.backAction);
  if (
    record.componentType !== "profile_summary_fallback" ||
    record.variant !== "default" ||
    typeof componentId !== "string" ||
    componentId.length === 0 ||
    heading === undefined ||
    confirmAction === undefined ||
    backAction === undefined
  ) {
    return undefined;
  }
  return {
    componentType: "profile_summary_fallback",
    variant: "default",
    componentId,
    heading,
    confirmAction,
    backAction,
  };
});

const headingId = computed(() =>
  view.value === undefined ? undefined : `${view.value.componentId}-heading`,
);

const headingText = computed(() =>
  view.value === undefined ? "" : visibleCopy(view.value.heading),
);

const confirmLabel = computed(() =>
  view.value === undefined ? "" : visibleCopy(view.value.confirmAction.label),
);

const backLabel = computed(() =>
  view.value === undefined ? "" : visibleCopy(view.value.backAction.label),
);

const confirmClass = computed(() =>
  view.value === undefined
    ? ""
    : confirmButtonClass(
        "profile-summary-fallback",
        view.value.confirmAction.emphasis,
      ),
);

const backClass = computed(() =>
  view.value === undefined
    ? ""
    : backButtonClass(
        "profile-summary-fallback",
        view.value.backAction.emphasis,
      ),
);

function onConfirm(): void {
  if (view.value === undefined) {
    return;
  }
  emit("advance", view.value.confirmAction);
}

function onGoBack(): void {
  if (view.value === undefined) {
    return;
  }
  emit("goBack", view.value.backAction);
}
</script>

<template>
  <section
    v-if="view"
    class="profile-summary-fallback"
    :aria-labelledby="headingId"
    :data-component-id="view.componentId"
    :data-component-type="view.componentType"
    :data-variant="view.variant"
  >
    <h2
      :id="headingId"
      class="profile-summary-fallback__heading"
      tabindex="-1"
      :data-message-id="view.heading.messageId"
    >
      {{ headingText }}
    </h2>
    <div class="profile-summary-fallback__actions">
      <button
        type="button"
        :class="backClass"
        :data-action-id="view.backAction.actionId"
        :data-action-type="view.backAction.actionType"
        :data-message-id="view.backAction.label.messageId"
        @click="onGoBack"
      >
        {{ backLabel }}
      </button>
      <button
        type="button"
        :class="confirmClass"
        :data-action-id="view.confirmAction.actionId"
        :data-action-type="view.confirmAction.actionType"
        :data-message-id="view.confirmAction.label.messageId"
        @click="onConfirm"
      >
        {{ confirmLabel }}
      </button>
    </div>
  </section>
</template>

<style scoped>
.profile-summary-fallback {
  display: flex;
  flex-direction: column;
  gap: 1rem;
  max-inline-size: 40rem;
  color: oklch(0.25 0.03 260);
}

.profile-summary-fallback__heading {
  margin-block: 0;
  font-size: 1.375rem;
  line-height: 1.3;
  font-weight: 600;
}

.profile-summary-fallback__heading:focus-visible {
  outline: 0.125rem solid oklch(0.45 0.12 260);
  outline-offset: 0.125rem;
}

.profile-summary-fallback__actions {
  display: flex;
  flex-wrap: wrap;
  gap: 0.75rem;
}

.profile-summary-fallback__confirm,
.profile-summary-fallback__back {
  align-self: start;
  padding-block: 0.5rem;
  padding-inline: 1rem;
  border: 0.125rem solid transparent;
  border-radius: 0.375rem;
  font: inherit;
  cursor: pointer;
}

.profile-summary-fallback__confirm:focus-visible,
.profile-summary-fallback__back:focus-visible {
  outline: 0.125rem solid oklch(0.45 0.12 260);
  outline-offset: 0.125rem;
}

.profile-summary-fallback__confirm--primary,
.profile-summary-fallback__back--primary {
  color: oklch(0.99 0.01 260);
  background-color: oklch(0.38 0.1 260);
}

.profile-summary-fallback__confirm--secondary,
.profile-summary-fallback__back--secondary {
  color: oklch(0.25 0.03 260);
  background-color: oklch(0.94 0.02 260);
  border-color: oklch(0.55 0.05 260);
}

.profile-summary-fallback__confirm--quiet,
.profile-summary-fallback__back--quiet {
  color: oklch(0.32 0.04 260);
  background-color: transparent;
}
</style>
