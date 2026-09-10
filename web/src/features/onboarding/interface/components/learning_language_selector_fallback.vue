<script lang="ts" setup>
import { selectionContainerRequiredAttr } from "../focus";
import { useLanguageSelector } from "./use_language_selector";
import {
  readLearningLanguageSelectorFallback,
  type ConfirmRolePayload,
} from "./language_selector_model";

const BLOCK = "learning-language-selector-fallback";

const props = defineProps<{
  component: unknown;
  catalog: unknown;
  locale?: string;
  controlInvalid?: boolean;
  errorDescribedBy?: string;
}>();

const emit = defineEmits<{
  confirmRole: [payload: ConfirmRolePayload];
}>();

const selector = useLanguageSelector(
  () => props.component,
  () => props.catalog,
  readLearningLanguageSelectorFallback,
  BLOCK,
  () => props.locale,
);

function onConfirm(): void {
  const payload = selector.confirm();
  if (payload !== undefined) {
    emit("confirmRole", payload);
  }
}
</script>

<template>
  <section
    v-if="selector.view"
    class="learning-language-selector-fallback"
    :aria-labelledby="selector.promptId"
    :data-component-id="selector.view.componentId"
    :data-component-type="selector.view.componentType"
    :data-variant="selector.view.variant"
    :data-role="selector.view.role"
    :data-selection-mode="selector.view.selectionMode"
  >
    <h2
      :id="selector.promptId"
      class="learning-language-selector-fallback__prompt"
      tabindex="-1"
      :data-message-id="selector.view.prompt.messageId"
    >
      {{ selector.promptText }}
    </h2>
    <div
      class="learning-language-selector-fallback__options"
      :role="selector.isMultiple ? 'group' : 'radiogroup'"
      :aria-labelledby="selector.promptId"
      :aria-invalid="controlInvalid ? 'true' : undefined"
      :aria-describedby="errorDescribedBy"
      v-bind="{
        ...selector.focusFieldAttrs,
        ...selectionContainerRequiredAttr(selector.isMultiple),
      }"
    >
      <label
        v-for="option in selector.view.options"
        :key="option.optionId"
        class="learning-language-selector-fallback__option"
        :data-option-id="option.optionId"
        :dir="option.direction"
      >
        <input
          :type="selector.isMultiple ? 'checkbox' : 'radio'"
          :name="selector.controlName"
          :value="option.optionId"
          :checked="selector.isSelected(option.optionId)"
          :disabled="selector.optionIsDisabled(option.optionId)"
          @change="selector.toggle(option.optionId)"
        >
        <span
          class="learning-language-selector-fallback__option-name"
          :data-message-id="option.displayName.messageId"
        >{{ selector.visibleOptionLabel(option.optionId)?.name }}</span>
        <span
          v-if="selector.visibleOptionLabel(option.optionId)?.autonym"
          class="learning-language-selector-fallback__option-autonym"
        >{{ selector.visibleOptionLabel(option.optionId)?.autonym }}</span>
      </label>
    </div>
    <button
      type="button"
      :class="selector.confirmClass"
      :disabled="!selector.canConfirm"
      :aria-disabled="!selector.canConfirm"
      :data-action-id="selector.view.confirmAction.actionId"
      :data-action-type="selector.view.confirmAction.actionType"
      :data-message-id="selector.view.confirmAction.label.messageId"
      @click="onConfirm"
    >
      {{ selector.confirmLabel }}
    </button>
  </section>
</template>

<style scoped>
.learning-language-selector-fallback {
  display: flex;
  flex-direction: column;
  gap: 1rem;
  max-inline-size: 40rem;
  color: oklch(0.25 0.03 260);
}

.learning-language-selector-fallback__prompt {
  margin-block: 0;
  font-size: 1.375rem;
  line-height: 1.3;
  font-weight: 600;
}

.learning-language-selector-fallback__prompt:focus-visible {
  outline: 0.125rem solid oklch(0.45 0.12 260);
  outline-offset: 0.125rem;
}

.learning-language-selector-fallback__options {
  display: flex;
  flex-direction: column;
  gap: 0.5rem;
  margin-block: 0;
  padding-block: 0;
  padding-inline: 0;
  border: 0;
}

.learning-language-selector-fallback__option {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  gap: 0.5rem;
  font-size: 1rem;
  line-height: 1.5;
}

.learning-language-selector-fallback__option-name {
  font-weight: 500;
}

.learning-language-selector-fallback__option-autonym {
  color: oklch(0.35 0.03 260);
}

.learning-language-selector-fallback__confirm {
  align-self: start;
  padding-block: 0.5rem;
  padding-inline: 1rem;
  border: 0.125rem solid transparent;
  border-radius: 0.375rem;
  font: inherit;
  cursor: pointer;
}

.learning-language-selector-fallback__confirm:disabled {
  cursor: not-allowed;
  opacity: 0.6;
}

.learning-language-selector-fallback__confirm:focus-visible {
  outline: 0.125rem solid oklch(0.45 0.12 260);
  outline-offset: 0.125rem;
}

.learning-language-selector-fallback__confirm--primary {
  color: oklch(0.99 0.01 260);
  background-color: oklch(0.38 0.1 260);
}

.learning-language-selector-fallback__confirm--secondary {
  color: oklch(0.25 0.03 260);
  background-color: oklch(0.94 0.02 260);
  border-color: oklch(0.55 0.05 260);
}

.learning-language-selector-fallback__confirm--quiet {
  color: oklch(0.32 0.04 260);
  background-color: transparent;
}
</style>
