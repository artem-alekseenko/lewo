<script lang="ts" setup>
/**
 * Known optional progress indicator (T201, FR-SCR-003, KnownOptionalScreenSection).
 *
 * Client owns layout, accessible name/value, and reduced-motion fill. Step
 * counts use T236 presentation-locale plural/number catalogs. Does not
 * register a renderer (T202).
 */
import { computed } from "vue";
import { formatProgressLabel } from "@/shared/i18n";
import { usePresentationLocale } from "../presentation_locale";
import {
  readLocalizedCopy,
  type LocalizedCopyView,
} from "./semantic_copy";

export type ProgressIndicatorView = {
  readonly componentType: "progress_indicator";
  readonly variant: "default";
  readonly componentId: string;
  readonly currentStep: number;
  readonly totalSteps: number;
  readonly accessibleLabel: LocalizedCopyView;
};

const props = defineProps<{
  component: unknown;
  locale?: string;
}>();

const locale = usePresentationLocale(() => props.locale);

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function readUint8(value: unknown): number | undefined {
  if (typeof value !== "number" || !Number.isInteger(value)) {
    return undefined;
  }
  if (value < 0 || value > 255) {
    return undefined;
  }
  return value;
}

const view = computed((): ProgressIndicatorView | undefined => {
  const value = props.component;
  if (!isRecord(value)) {
    return undefined;
  }
  const componentId = value.componentId;
  const currentStep = readUint8(value.currentStep);
  const totalSteps = readUint8(value.totalSteps);
  const accessibleLabel = readLocalizedCopy(value.accessibleLabel);
  if (
    value.componentType !== "progress_indicator" ||
    value.variant !== "default" ||
    typeof componentId !== "string" ||
    componentId.length === 0 ||
    currentStep === undefined ||
    totalSteps === undefined ||
    accessibleLabel === undefined
  ) {
    return undefined;
  }
  return {
    componentType: "progress_indicator",
    variant: "default",
    componentId,
    currentStep,
    totalSteps,
    accessibleLabel,
  };
});

const labelId = computed(() =>
  view.value === undefined ? undefined : `${view.value.componentId}-label`,
);

const labelText = computed(() => {
  if (view.value === undefined) {
    return "";
  }
  return formatProgressLabel({
    copy: view.value.accessibleLabel,
    current: view.value.currentStep,
    total: view.value.totalSteps,
    locale: locale.value,
  });
});

const fillSize = computed(() => {
  if (view.value === undefined) {
    return "0%";
  }
  const { currentStep, totalSteps } = view.value;
  if (totalSteps === 0) {
    return "0%";
  }
  const ratio = Math.min(currentStep / totalSteps, 1);
  return `${ratio * 100}%`;
});

/**
 * Contract fields remain independent uint8 values. The progressbar range is a
 * client-owned accessibility mapping: valuemin ≤ valuenow ≤ valuemax even when
 * currentStep exceeds totalSteps (including totalSteps 0).
 */
const ariaValueMax = computed(() =>
  view.value === undefined ? 0 : view.value.totalSteps,
);

const ariaValueNow = computed(() => {
  if (view.value === undefined) {
    return 0;
  }
  return Math.min(view.value.currentStep, view.value.totalSteps);
});
</script>

<template>
  <section
    v-if="view"
    class="progress-indicator"
    :aria-labelledby="labelId"
    :data-component-id="view.componentId"
    :data-component-type="view.componentType"
    :data-variant="view.variant"
    :data-current-step="view.currentStep"
    :data-total-steps="view.totalSteps"
  >
    <p
      :id="labelId"
      class="progress-indicator__label"
      :data-message-id="view.accessibleLabel.messageId"
    >
      {{ labelText }}
    </p>
    <div
      class="progress-indicator__track"
      role="progressbar"
      :aria-labelledby="labelId"
      aria-valuemin="0"
      :aria-valuemax="ariaValueMax"
      :aria-valuenow="ariaValueNow"
      :aria-valuetext="labelText"
    >
      <div
        class="progress-indicator__fill"
        :style="{ inlineSize: fillSize }"
      />
    </div>
  </section>
</template>

<style scoped>
.progress-indicator {
  display: flex;
  flex-direction: column;
  gap: 0.5rem;
  max-inline-size: 40rem;
  color: oklch(0.25 0.03 260);
}

.progress-indicator__label {
  margin-block: 0;
  font-size: 0.9375rem;
  line-height: 1.4;
  font-weight: 600;
}

.progress-indicator__track {
  block-size: 0.5rem;
  border-radius: 999rem;
  background-color: oklch(0.9 0.02 260);
  overflow: hidden;
}

.progress-indicator__fill {
  block-size: 100%;
  max-inline-size: 100%;
  background-color: oklch(0.38 0.1 260);
}

@media (prefers-reduced-motion: no-preference) {
  .progress-indicator__fill {
    transition: inline-size 0.2s ease;
  }
}
</style>
