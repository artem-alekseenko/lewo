<script lang="ts" setup>
/**
 * Guided-baseline confirmation primary (T200, FR-SCR-003).
 *
 * Client owns layout and optional selected-language display. Selected values
 * are not ScreenDocument fields (form domain remains T205). Does not register
 * a renderer (T202) or dispatch actions (T204).
 */
import { computed } from "vue";
import { formatTargetCount } from "@/shared/i18n";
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

export type LanguageProfileConfirmationView = {
  readonly componentType: "language_profile_confirmation";
  readonly variant: "default";
  readonly componentId: string;
  readonly heading: LocalizedCopyView;
  readonly nativeLanguageLabel: LocalizedCopyView;
  readonly learningLanguageLabel: LocalizedCopyView;
  readonly targetLanguagesLabel: LocalizedCopyView;
  readonly confirmAction: AdvanceActionView;
  readonly backAction: GoBackActionView;
};

const props = defineProps<{
  component: unknown;
  nativeLanguageDisplay?: string;
  learningLanguageDisplay?: string;
  targetLanguagesDisplay?: readonly string[];
  locale?: string;
}>();

const emit = defineEmits<{
  advance: [action: AdvanceActionView];
  goBack: [action: GoBackActionView];
}>();

const { locale, visibleCopy } = useLocalizedCopy(() => props.locale);

const view = computed((): LanguageProfileConfirmationView | undefined => {
  const value = props.component;
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    return undefined;
  }
  const record = value as Record<string, unknown>;
  const componentId = record.componentId;
  const heading = readLocalizedCopy(record.heading);
  const nativeLanguageLabel = readLocalizedCopy(record.nativeLanguageLabel);
  const learningLanguageLabel = readLocalizedCopy(record.learningLanguageLabel);
  const targetLanguagesLabel = readLocalizedCopy(record.targetLanguagesLabel);
  const confirmAction = readAdvanceAction(record.confirmAction);
  const backAction = readGoBackAction(record.backAction);
  if (
    record.componentType !== "language_profile_confirmation" ||
    record.variant !== "default" ||
    typeof componentId !== "string" ||
    componentId.length === 0 ||
    heading === undefined ||
    nativeLanguageLabel === undefined ||
    learningLanguageLabel === undefined ||
    targetLanguagesLabel === undefined ||
    confirmAction === undefined ||
    backAction === undefined
  ) {
    return undefined;
  }
  return {
    componentType: "language_profile_confirmation",
    variant: "default",
    componentId,
    heading,
    nativeLanguageLabel,
    learningLanguageLabel,
    targetLanguagesLabel,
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

const nativeLabel = computed(() =>
  view.value === undefined ? "" : visibleCopy(view.value.nativeLanguageLabel),
);

const learningLabel = computed(() =>
  view.value === undefined ? "" : visibleCopy(view.value.learningLanguageLabel),
);

const targetsLabel = computed(() =>
  view.value === undefined ? "" : visibleCopy(view.value.targetLanguagesLabel),
);

const nativeDisplay = computed(() =>
  visibleDisplayValue(props.nativeLanguageDisplay),
);

const learningDisplay = computed(() =>
  visibleDisplayValue(props.learningLanguageDisplay),
);

const targetDisplays = computed(() =>
  (props.targetLanguagesDisplay ?? []).map(visibleDisplayValue).filter(
    (item) => item.length > 0,
  ),
);

const targetCountText = computed(() =>
  formatTargetCount(targetDisplays.value.length, locale.value),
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
        "language-profile-confirmation",
        view.value.confirmAction.emphasis,
      ),
);

const backClass = computed(() =>
  view.value === undefined
    ? ""
    : backButtonClass(
        "language-profile-confirmation",
        view.value.backAction.emphasis,
      ),
);

function visibleDisplayValue(value: string | undefined): string {
  if (value === undefined || value.length === 0) {
    return "";
  }
  return value.normalize("NFC");
}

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
    class="language-profile-confirmation"
    :aria-labelledby="headingId"
    :data-component-id="view.componentId"
    :data-component-type="view.componentType"
    :data-variant="view.variant"
  >
    <h2
      :id="headingId"
      class="language-profile-confirmation__heading"
      tabindex="-1"
      :data-message-id="view.heading.messageId"
    >
      {{ headingText }}
    </h2>
    <dl class="language-profile-confirmation__summary">
      <div class="language-profile-confirmation__row">
        <dt
          class="language-profile-confirmation__term"
          :data-message-id="view.nativeLanguageLabel.messageId"
        >
          {{ nativeLabel }}
        </dt>
        <dd
          class="language-profile-confirmation__value"
          dir="auto"
        >
          {{ nativeDisplay }}
        </dd>
      </div>
      <div class="language-profile-confirmation__row">
        <dt
          class="language-profile-confirmation__term"
          :data-message-id="view.learningLanguageLabel.messageId"
        >
          {{ learningLabel }}
        </dt>
        <dd
          class="language-profile-confirmation__value"
          dir="auto"
        >
          {{ learningDisplay }}
        </dd>
      </div>
      <div class="language-profile-confirmation__row">
        <dt
          class="language-profile-confirmation__term"
          :data-message-id="view.targetLanguagesLabel.messageId"
        >
          {{ targetsLabel }}
        </dt>
        <dd class="language-profile-confirmation__value">
          <p
            class="language-profile-confirmation__target-count"
            data-message-id="onboarding.target.count"
          >
            {{ targetCountText }}
          </p>
          <ul
            v-if="targetDisplays.length > 0"
            class="language-profile-confirmation__targets"
          >
            <li
              v-for="(item, index) in targetDisplays"
              :key="`${index}-${item}`"
              class="language-profile-confirmation__target"
              dir="auto"
            >
              {{ item }}
            </li>
          </ul>
        </dd>
      </div>
    </dl>
    <div class="language-profile-confirmation__actions">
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
.language-profile-confirmation {
  display: flex;
  flex-direction: column;
  gap: 1rem;
  max-inline-size: 40rem;
  color: oklch(0.25 0.03 260);
}

.language-profile-confirmation__heading {
  margin-block: 0;
  font-size: 1.375rem;
  line-height: 1.3;
  font-weight: 600;
}

.language-profile-confirmation__heading:focus-visible {
  outline: 0.125rem solid oklch(0.45 0.12 260);
  outline-offset: 0.125rem;
}

.language-profile-confirmation__summary {
  display: flex;
  flex-direction: column;
  gap: 0.75rem;
  margin-block: 0;
}

.language-profile-confirmation__row {
  display: flex;
  flex-direction: column;
  gap: 0.25rem;
}

.language-profile-confirmation__term {
  margin-block: 0;
  font-size: 0.9375rem;
  line-height: 1.4;
  font-weight: 600;
}

.language-profile-confirmation__value {
  margin-inline: 0;
  margin-block: 0;
  font-size: 1rem;
  line-height: 1.5;
  min-block-size: 1.5em;
}

.language-profile-confirmation__targets {
  display: flex;
  flex-direction: column;
  gap: 0.25rem;
  margin-block: 0;
  padding-inline-start: 1.25rem;
}

.language-profile-confirmation__target {
  margin-block: 0;
}

.language-profile-confirmation__target-count {
  margin-block: 0;
  font-size: 1rem;
  line-height: 1.5;
}

.language-profile-confirmation__actions {
  display: flex;
  flex-wrap: wrap;
  gap: 0.75rem;
}

.language-profile-confirmation__confirm,
.language-profile-confirmation__back {
  align-self: start;
  padding-block: 0.5rem;
  padding-inline: 1rem;
  border: 0.125rem solid transparent;
  border-radius: 0.375rem;
  font: inherit;
  cursor: pointer;
}

.language-profile-confirmation__confirm:focus-visible,
.language-profile-confirmation__back:focus-visible {
  outline: 0.125rem solid oklch(0.45 0.12 260);
  outline-offset: 0.125rem;
}

.language-profile-confirmation__confirm--primary,
.language-profile-confirmation__back--primary {
  color: oklch(0.99 0.01 260);
  background-color: oklch(0.38 0.1 260);
}

.language-profile-confirmation__confirm--secondary,
.language-profile-confirmation__back--secondary {
  color: oklch(0.25 0.03 260);
  background-color: oklch(0.94 0.02 260);
  border-color: oklch(0.55 0.05 260);
}

.language-profile-confirmation__confirm--quiet,
.language-profile-confirmation__back--quiet {
  color: oklch(0.32 0.04 260);
  background-color: transparent;
}
</style>
