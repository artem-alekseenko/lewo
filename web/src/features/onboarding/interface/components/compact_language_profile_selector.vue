<script lang="ts" setup>
/**
 * Compact experiment primary selector (T199, FR-EXP-003).
 *
 * Selects native, learning, and target roles on one screen and shows in-place
 * validation. Does not register a renderer (T203). Action dispatch remains T204;
 * form persistence remains T205; normalized domain validation remains T206.
 */
import { computed, nextTick, ref, watch } from "vue";
import { formatMessage, formatTargetCount } from "@/shared/i18n";
import {
  AT_LEAST_ONE_TARGET_INSTRUCTION_FALLBACK,
  AT_LEAST_ONE_TARGET_INSTRUCTION_MESSAGE_ID,
  atLeastOneSelectionInstructionId,
  controlAccessibilityAttrs,
  controlHrefForField,
  fieldAttrsForField,
  focusElement,
  joinDescribedBy,
  languageRoleForField,
} from "../focus";
import {
  advanceButtonClass,
} from "./semantic_copy";
import {
  compactProfileValidationIssues,
  readCompactLanguageProfileSelector,
  selectedIdsInCatalogOrder,
  toggleSelectedOption,
  type CompactAdvancePayload,
  type CompactValidationField,
  type CompactValidationIssue,
  type LanguageOptionView,
} from "./language_selector_model";
import { useLocalizedCopy } from "./use_localized_copy";

const BLOCK = "compact-language-profile-selector";

const props = defineProps<{
  component: unknown;
  catalog: unknown;
  locale?: string;
}>();

const emit = defineEmits<{
  advance: [payload: CompactAdvancePayload];
}>();

const { locale, visibleCopy, optionLabelFor, issueText } = useLocalizedCopy(
  () => props.locale,
);

const view = computed(() =>
  readCompactLanguageProfileSelector(props.component, props.catalog),
);

const nativeOptionId = ref<string | undefined>(undefined);
const learningOptionId = ref<string | undefined>(undefined);
const targetOptionIds = ref<string[]>([]);
const attemptedAdvance = ref(false);
const errorSummary = ref<HTMLElement | null>(null);

watch(
  () => view.value?.componentId,
  () => {
    nativeOptionId.value = undefined;
    learningOptionId.value = undefined;
    targetOptionIds.value = [];
    attemptedAdvance.value = false;
  },
);

const nativeAllowed = computed(
  () => new Set((view.value?.nativeOptions ?? []).map((option) => option.optionId)),
);
const learningAllowed = computed(
  () =>
    new Set((view.value?.learningOptions ?? []).map((option) => option.optionId)),
);
const targetAllowed = computed(
  () => new Set((view.value?.targetOptions ?? []).map((option) => option.optionId)),
);

const orderedTargets = computed(() => {
  const current = view.value;
  if (current === undefined) {
    return [];
  }
  return selectedIdsInCatalogOrder(current.targetOptions, targetOptionIds.value);
});

const issues = computed(() => {
  const current = view.value;
  if (current === undefined) {
    return [];
  }
  return compactProfileValidationIssues({
    nativeOptionId: nativeOptionId.value,
    learningOptionId: learningOptionId.value,
    targetOptionIds: orderedTargets.value,
    nativeOptionIds: nativeAllowed.value,
    learningOptionIds: learningAllowed.value,
    targetOptionIdsAllowed: targetAllowed.value,
    maxTargetLanguages: current.maxTargetLanguages,
  });
});

const visibleIssues = computed(() => {
  const current = issues.value;
  if (attemptedAdvance.value) {
    return current;
  }
  return current.filter((issue) => issue.code === "native_language_is_target");
});

const headingId = computed(() =>
  view.value === undefined ? undefined : `${view.value.componentId}-heading`,
);
const nativePromptId = computed(() =>
  view.value === undefined ? undefined : `${view.value.componentId}-native-prompt`,
);
const learningPromptId = computed(() =>
  view.value === undefined ? undefined : `${view.value.componentId}-learning-prompt`,
);
const targetPromptId = computed(() =>
  view.value === undefined ? undefined : `${view.value.componentId}-target-prompt`,
);
const errorSummaryId = computed(() =>
  view.value === undefined ? undefined : `${view.value.componentId}-errors`,
);

const headingText = computed(() =>
  view.value === undefined ? "" : visibleCopy(view.value.heading),
);
const nativePromptText = computed(() =>
  view.value === undefined ? "" : visibleCopy(view.value.nativeLanguagePrompt),
);
const learningPromptText = computed(() =>
  view.value === undefined ? "" : visibleCopy(view.value.learningLanguagePrompt),
);
const targetPromptText = computed(() =>
  view.value === undefined ? "" : visibleCopy(view.value.targetLanguagesPrompt),
);
const targetCountText = computed(() =>
  formatTargetCount(orderedTargets.value.length, locale.value),
);
const targetRequiredInstructionId = atLeastOneSelectionInstructionId(
  fieldAttrsForField("targetLanguages").id,
);
const targetRequiredInstructionText = computed(() =>
  formatMessage(AT_LEAST_ONE_TARGET_INSTRUCTION_MESSAGE_ID, {
    locale: locale.value,
    fallbackText: AT_LEAST_ONE_TARGET_INSTRUCTION_FALLBACK,
  }),
);
const advanceLabel = computed(() =>
  view.value === undefined ? "" : visibleCopy(view.value.advanceAction.label),
);
const advanceClass = computed(() =>
  view.value === undefined
    ? ""
    : advanceButtonClass(BLOCK, view.value.advanceAction.emphasis),
);

function issuesFor(field: CompactValidationField): CompactValidationIssue[] {
  return visibleIssues.value.filter((issue) => issue.field === field);
}

function fieldErrorId(field: CompactValidationField): string | undefined {
  if (view.value === undefined || issuesFor(field).length === 0) {
    return undefined;
  }
  return `${view.value.componentId}-${field}-error`;
}

function describedBy(field: CompactValidationField): string | undefined {
  const instructionId =
    field === "targetLanguages" ? targetRequiredInstructionId : undefined;
  return joinDescribedBy(instructionId, fieldErrorId(field));
}

function fieldControlAttrs(field: CompactValidationField) {
  const labelledBy =
    field === "nativeLanguage"
      ? nativePromptId.value
      : field === "learningLanguage"
        ? learningPromptId.value
        : targetPromptId.value;
  return {
    ...fieldAttrsForField(field),
    ...controlAccessibilityAttrs({
      labelledBy: labelledBy ?? "",
      required: field !== "targetLanguages",
      invalid: issuesFor(field).length > 0,
      describedBy: describedBy(field),
    }),
  };
}

function optionLabelView(option: LanguageOptionView) {
  return optionLabelFor(option);
}

function selectNative(optionId: string): void {
  if (!nativeAllowed.value.has(optionId)) {
    return;
  }
  nativeOptionId.value = optionId;
}

function selectLearning(optionId: string): void {
  if (!learningAllowed.value.has(optionId)) {
    return;
  }
  learningOptionId.value = optionId;
}

function targetIsDisabled(optionId: string): boolean {
  const current = view.value;
  if (current === undefined) {
    return true;
  }
  if (orderedTargets.value.includes(optionId)) {
    return false;
  }
  return orderedTargets.value.length >= current.maxTargetLanguages;
}

function toggleTarget(optionId: string): void {
  const current = view.value;
  if (current === undefined) {
    return;
  }
  targetOptionIds.value = toggleSelectedOption(
    "multiple_up_to_five",
    orderedTargets.value,
    optionId,
    targetAllowed.value,
    current.maxTargetLanguages,
  );
}

async function onAdvance(): Promise<void> {
  const current = view.value;
  if (current === undefined) {
    return;
  }
  attemptedAdvance.value = true;
  const currentIssues = compactProfileValidationIssues({
    nativeOptionId: nativeOptionId.value,
    learningOptionId: learningOptionId.value,
    targetOptionIds: orderedTargets.value,
    nativeOptionIds: nativeAllowed.value,
    learningOptionIds: learningAllowed.value,
    targetOptionIdsAllowed: targetAllowed.value,
    maxTargetLanguages: current.maxTargetLanguages,
  });
  if (currentIssues.length > 0) {
    await nextTick();
    focusElement(errorSummary.value);
    return;
  }
  const native = nativeOptionId.value;
  const learning = learningOptionId.value;
  if (native === undefined || learning === undefined) {
    return;
  }
  emit("advance", {
    action: current.advanceAction,
    nativeOptionId: native,
    learningOptionId: learning,
    targetOptionIds: orderedTargets.value,
  });
}
</script>

<template>
  <section
    v-if="view"
    class="compact-language-profile-selector"
    :aria-labelledby="headingId"
    :data-component-id="view.componentId"
    :data-component-type="view.componentType"
    :data-variant="view.variant"
  >
    <h2
      :id="headingId"
      class="compact-language-profile-selector__heading"
      tabindex="-1"
      :data-message-id="view.heading.messageId"
    >
      {{ headingText }}
    </h2>
    <div
      v-if="visibleIssues.length > 0"
      :id="errorSummaryId"
      ref="errorSummary"
      class="compact-language-profile-selector__errors"
      role="alert"
      tabindex="-1"
    >
      <p
        v-for="issue in visibleIssues"
        :key="`${issue.field}-${issue.code}`"
        class="compact-language-profile-selector__error"
        :data-issue-code="issue.code"
        :data-issue-field="issue.field"
        :data-language-role="languageRoleForField(issue.field)"
        :data-message-id="issue.messageId"
      >
        <a
          v-if="controlHrefForField(issue.field)"
          class="compact-language-profile-selector__error-link"
          :href="controlHrefForField(issue.field)"
        >{{ issueText(issue) }}</a>
        <template v-else>{{ issueText(issue) }}</template>
      </p>
    </div>
    <div class="compact-language-profile-selector__native">
      <h3
        :id="nativePromptId"
        class="compact-language-profile-selector__prompt"
        :data-message-id="view.nativeLanguagePrompt.messageId"
      >
        {{ nativePromptText }}
      </h3>
      <div
        class="compact-language-profile-selector__options"
        role="radiogroup"
        v-bind="fieldControlAttrs('nativeLanguage')"
      >
        <label
          v-for="option in view.nativeOptions"
          :key="option.optionId"
          class="compact-language-profile-selector__option"
          :data-option-id="option.optionId"
          :dir="option.direction"
        >
          <input
            type="radio"
            :name="`${view.componentId}-native`"
            :value="option.optionId"
            :checked="nativeOptionId === option.optionId"
            @change="selectNative(option.optionId)"
          >
          <span
            class="compact-language-profile-selector__option-name"
            :data-message-id="option.displayName.messageId"
          >{{ optionLabelView(option).name }}</span>
          <span
            v-if="optionLabelView(option).autonym"
            class="compact-language-profile-selector__option-autonym"
          >{{ optionLabelView(option).autonym }}</span>
        </label>
      </div>
      <p
        v-if="fieldErrorId('nativeLanguage')"
        :id="fieldErrorId('nativeLanguage')"
        class="compact-language-profile-selector__field-error"
      >
        <span
          v-for="issue in issuesFor('nativeLanguage')"
          :key="issue.code"
          :data-issue-code="issue.code"
        >{{ issueText(issue) }}</span>
      </p>
    </div>
    <div class="compact-language-profile-selector__learning">
      <h3
        :id="learningPromptId"
        class="compact-language-profile-selector__prompt"
        :data-message-id="view.learningLanguagePrompt.messageId"
      >
        {{ learningPromptText }}
      </h3>
      <div
        class="compact-language-profile-selector__options"
        role="radiogroup"
        v-bind="fieldControlAttrs('learningLanguage')"
      >
        <label
          v-for="option in view.learningOptions"
          :key="option.optionId"
          class="compact-language-profile-selector__option"
          :data-option-id="option.optionId"
          :dir="option.direction"
        >
          <input
            type="radio"
            :name="`${view.componentId}-learning`"
            :value="option.optionId"
            :checked="learningOptionId === option.optionId"
            @change="selectLearning(option.optionId)"
          >
          <span
            class="compact-language-profile-selector__option-name"
            :data-message-id="option.displayName.messageId"
          >{{ optionLabelView(option).name }}</span>
          <span
            v-if="optionLabelView(option).autonym"
            class="compact-language-profile-selector__option-autonym"
          >{{ optionLabelView(option).autonym }}</span>
        </label>
      </div>
      <p
        v-if="fieldErrorId('learningLanguage')"
        :id="fieldErrorId('learningLanguage')"
        class="compact-language-profile-selector__field-error"
      >
        <span
          v-for="issue in issuesFor('learningLanguage')"
          :key="issue.code"
          :data-issue-code="issue.code"
        >{{ issueText(issue) }}</span>
      </p>
    </div>
    <div class="compact-language-profile-selector__targets">
      <h3
        :id="targetPromptId"
        class="compact-language-profile-selector__prompt"
        :data-message-id="view.targetLanguagesPrompt.messageId"
      >
        {{ targetPromptText }}
      </h3>
      <p
        class="compact-language-profile-selector__target-count"
        data-message-id="onboarding.target.count"
      >
        {{ targetCountText }}
      </p>
      <p
        :id="targetRequiredInstructionId"
        class="compact-language-profile-selector__required-instruction"
        :data-message-id="AT_LEAST_ONE_TARGET_INSTRUCTION_MESSAGE_ID"
      >
        {{ targetRequiredInstructionText }}
      </p>
      <div
        class="compact-language-profile-selector__options"
        role="group"
        v-bind="fieldControlAttrs('targetLanguages')"
      >
        <label
          v-for="option in view.targetOptions"
          :key="option.optionId"
          class="compact-language-profile-selector__option"
          :data-option-id="option.optionId"
          :dir="option.direction"
        >
          <input
            type="checkbox"
            :name="`${view.componentId}-target`"
            :value="option.optionId"
            :checked="orderedTargets.includes(option.optionId)"
            :disabled="targetIsDisabled(option.optionId)"
            @change="toggleTarget(option.optionId)"
          >
          <span
            class="compact-language-profile-selector__option-name"
            :data-message-id="option.displayName.messageId"
          >{{ optionLabelView(option).name }}</span>
          <span
            v-if="optionLabelView(option).autonym"
            class="compact-language-profile-selector__option-autonym"
          >{{ optionLabelView(option).autonym }}</span>
        </label>
      </div>
      <p
        v-if="fieldErrorId('targetLanguages')"
        :id="fieldErrorId('targetLanguages')"
        class="compact-language-profile-selector__field-error"
      >
        <span
          v-for="issue in issuesFor('targetLanguages')"
          :key="issue.code"
          :data-issue-code="issue.code"
        >{{ issueText(issue) }}</span>
      </p>
    </div>
    <button
      type="button"
      :class="advanceClass"
      :data-action-id="view.advanceAction.actionId"
      :data-action-type="view.advanceAction.actionType"
      :data-message-id="view.advanceAction.label.messageId"
      @click="onAdvance"
    >
      {{ advanceLabel }}
    </button>
  </section>
</template>

<style scoped>
.compact-language-profile-selector {
  display: flex;
  flex-direction: column;
  gap: 1.5rem;
  max-inline-size: 40rem;
  color: oklch(0.25 0.03 260);
}

.compact-language-profile-selector__heading {
  margin-block: 0;
  font-size: 1.375rem;
  line-height: 1.3;
  font-weight: 600;
}

.compact-language-profile-selector__heading:focus-visible {
  outline: 0.125rem solid oklch(0.45 0.12 260);
  outline-offset: 0.125rem;
}

.compact-language-profile-selector__errors {
  display: flex;
  flex-direction: column;
  gap: 0.5rem;
  margin-block: 0;
  padding-block: 0.75rem;
  padding-inline: 1rem;
  border: 0.125rem solid oklch(0.45 0.14 25);
  border-radius: 0.375rem;
  background-color: oklch(0.97 0.03 25);
}

.compact-language-profile-selector__errors:focus-visible {
  outline: 0.125rem solid oklch(0.45 0.12 260);
  outline-offset: 0.125rem;
}

.compact-language-profile-selector__error,
.compact-language-profile-selector__field-error {
  margin-block: 0;
  font-size: 0.9375rem;
  line-height: 1.4;
  color: oklch(0.38 0.14 25);
}

.compact-language-profile-selector__error-link {
  color: inherit;
  text-decoration: underline;
}

.compact-language-profile-selector__error-link:focus-visible {
  outline: 0.125rem solid oklch(0.45 0.12 260);
  outline-offset: 0.125rem;
}

.compact-language-profile-selector__native,
.compact-language-profile-selector__learning,
.compact-language-profile-selector__targets {
  display: flex;
  flex-direction: column;
  gap: 0.75rem;
  min-inline-size: 0;
}

.compact-language-profile-selector__prompt {
  margin-block: 0;
  font-size: 1.125rem;
  line-height: 1.3;
  font-weight: 600;
}

.compact-language-profile-selector__target-count {
  margin-block: 0;
  font-size: 0.9375rem;
  line-height: 1.4;
}

.compact-language-profile-selector__required-instruction {
  margin-block: 0;
  font-size: 0.9375rem;
  line-height: 1.4;
}

.compact-language-profile-selector__options {
  display: flex;
  flex-direction: column;
  gap: 0.5rem;
  margin-block: 0;
  padding-block: 0;
  padding-inline: 0;
  border: 0;
}

.compact-language-profile-selector__option {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  gap: 0.5rem;
  font-size: 1rem;
  line-height: 1.5;
}

.compact-language-profile-selector__option-name {
  font-weight: 500;
}

.compact-language-profile-selector__option-autonym {
  color: oklch(0.35 0.03 260);
}

.compact-language-profile-selector__advance {
  align-self: start;
  padding-block: 0.5rem;
  padding-inline: 1rem;
  border: 0.125rem solid transparent;
  border-radius: 0.375rem;
  font: inherit;
  cursor: pointer;
}

.compact-language-profile-selector__advance:focus-visible {
  outline: 0.125rem solid oklch(0.45 0.12 260);
  outline-offset: 0.125rem;
}

.compact-language-profile-selector__advance--primary {
  color: oklch(0.99 0.01 260);
  background-color: oklch(0.38 0.1 260);
}

.compact-language-profile-selector__advance--secondary {
  color: oklch(0.25 0.03 260);
  background-color: oklch(0.94 0.02 260);
  border-color: oklch(0.55 0.05 260);
}

.compact-language-profile-selector__advance--quiet {
  color: oklch(0.32 0.04 260);
  background-color: transparent;
}
</style>
