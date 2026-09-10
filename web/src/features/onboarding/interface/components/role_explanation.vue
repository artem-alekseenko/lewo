<script lang="ts" setup>
import { computed } from "vue";
import {
  advanceButtonClass,
  readAdvanceAction,
  readLocalizedCopy,
  type AdvanceActionView,
  type LocalizedCopyView,
} from "./semantic_copy";
import { useLocalizedCopy } from "./use_localized_copy";

export type RoleExplanationView = {
  readonly componentType: "role_explanation";
  readonly variant: "guided";
  readonly componentId: string;
  readonly heading: LocalizedCopyView;
  readonly body: LocalizedCopyView;
  readonly advanceAction: AdvanceActionView;
};

const props = defineProps<{
  component: unknown;
  locale?: string;
}>();

const emit = defineEmits<{
  advance: [action: AdvanceActionView];
}>();

const { visibleCopy } = useLocalizedCopy(() => props.locale);

const view = computed((): RoleExplanationView | undefined => {
  const value = props.component;
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    return undefined;
  }
  const record = value as Record<string, unknown>;
  const componentId = record.componentId;
  const heading = readLocalizedCopy(record.heading);
  const body = readLocalizedCopy(record.body);
  const advanceAction = readAdvanceAction(record.advanceAction);
  if (
    record.componentType !== "role_explanation" ||
    record.variant !== "guided" ||
    typeof componentId !== "string" ||
    componentId.length === 0 ||
    heading === undefined ||
    body === undefined ||
    advanceAction === undefined
  ) {
    return undefined;
  }
  return {
    componentType: "role_explanation",
    variant: "guided",
    componentId,
    heading,
    body,
    advanceAction,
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

const advanceLabel = computed(() =>
  view.value === undefined ? "" : visibleCopy(view.value.advanceAction.label),
);

const advanceClass = computed(() =>
  view.value === undefined
    ? ""
    : advanceButtonClass("role-explanation", view.value.advanceAction.emphasis),
);

function onAdvance(): void {
  if (view.value === undefined) {
    return;
  }
  emit("advance", view.value.advanceAction);
}
</script>

<template>
  <section
    v-if="view"
    class="role-explanation"
    :aria-labelledby="headingId"
    :data-component-id="view.componentId"
    :data-component-type="view.componentType"
    :data-variant="view.variant"
  >
    <h2
      :id="headingId"
      class="role-explanation__heading"
      tabindex="-1"
      :data-message-id="view.heading.messageId"
    >
      {{ headingText }}
    </h2>
    <p
      class="role-explanation__body"
      :data-message-id="view.body.messageId"
    >
      {{ bodyText }}
    </p>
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
.role-explanation {
  display: flex;
  flex-direction: column;
  gap: 1rem;
  max-inline-size: 40rem;
  color: oklch(0.25 0.03 260);
}

.role-explanation__heading {
  margin-block: 0;
  font-size: 1.375rem;
  line-height: 1.3;
  font-weight: 600;
}

.role-explanation__heading:focus-visible {
  outline: 0.125rem solid oklch(0.45 0.12 260);
  outline-offset: 0.125rem;
}

.role-explanation__body {
  margin-block: 0;
  font-size: 1rem;
  line-height: 1.5;
}

.role-explanation__advance {
  align-self: start;
  padding-block: 0.5rem;
  padding-inline: 1rem;
  border: 0.125rem solid transparent;
  border-radius: 0.375rem;
  font: inherit;
  cursor: pointer;
}

.role-explanation__advance:focus-visible {
  outline: 0.125rem solid oklch(0.45 0.12 260);
  outline-offset: 0.125rem;
}

.role-explanation__advance--primary {
  color: oklch(0.99 0.01 260);
  background-color: oklch(0.38 0.1 260);
}

.role-explanation__advance--secondary {
  color: oklch(0.25 0.03 260);
  background-color: oklch(0.94 0.02 260);
  border-color: oklch(0.55 0.05 260);
}

.role-explanation__advance--quiet {
  color: oklch(0.32 0.04 260);
  background-color: transparent;
}
</style>
