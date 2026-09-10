<script lang="ts" setup>
/**
 * Compact required-section declared fallback (T198, FR-SCR-009).
 *
 * Composes independently supportable native/learning/target baseline selectors
 * from T197. Does not register a renderer (T202) or implement compact primary
 * (T199). Action dispatch remains T204; form persistence remains T205.
 */
import { computed } from "vue";
import NativeLanguageSelectorFallback from "./native_language_selector_fallback.vue";
import LearningLanguageSelectorFallback from "./learning_language_selector_fallback.vue";
import TargetLanguageSelectorFallback from "./target_language_selector_fallback.vue";
import {
  readGuidedLanguageProfileSelectionFallback,
  type ConfirmRolePayload,
} from "./language_selector_model";

const props = defineProps<{
  component: unknown;
  catalog: unknown;
  locale?: string;
}>();

const emit = defineEmits<{
  confirmRole: [payload: ConfirmRolePayload];
}>();

const view = computed(() =>
  readGuidedLanguageProfileSelectionFallback(props.component, props.catalog),
);

function onConfirmRole(payload: ConfirmRolePayload): void {
  emit("confirmRole", payload);
}
</script>

<template>
  <div
    v-if="view"
    class="guided-language-profile-selection-fallback"
    role="group"
    :data-component-id="view.componentId"
    :data-component-type="view.componentType"
    :data-variant="view.variant"
  >
    <div class="guided-language-profile-selection-fallback__native">
      <NativeLanguageSelectorFallback
        :component="view.nativeLanguageSelector"
        :catalog="catalog"
        :locale="locale"
        @confirm-role="onConfirmRole"
      />
    </div>
    <div class="guided-language-profile-selection-fallback__learning">
      <LearningLanguageSelectorFallback
        :component="view.learningLanguageSelector"
        :catalog="catalog"
        :locale="locale"
        @confirm-role="onConfirmRole"
      />
    </div>
    <div class="guided-language-profile-selection-fallback__target">
      <TargetLanguageSelectorFallback
        :component="view.targetLanguagesSelector"
        :catalog="catalog"
        :locale="locale"
        @confirm-role="onConfirmRole"
      />
    </div>
  </div>
</template>

<style scoped>
.guided-language-profile-selection-fallback {
  display: flex;
  flex-direction: column;
  gap: 1.5rem;
  max-inline-size: 40rem;
  color: oklch(0.25 0.03 260);
}

.guided-language-profile-selection-fallback__native,
.guided-language-profile-selection-fallback__learning,
.guided-language-profile-selection-fallback__target {
  display: flex;
  flex-direction: column;
  min-inline-size: 0;
}
</style>
