<script lang="ts" setup>
/**
 * Known optional validation summary (T201, FR-SCR-003, KnownOptionalScreenSection).
 *
 * Client owns layout, error-summary semantics, and T236 catalog formatting for
 * closed ProfileValidationIssue codes. Form-domain validation remains T206;
 * renderer registration remains T202.
 */
import { computed } from "vue";
import {
  readMessageArguments,
  type MessageArgument,
} from "@/shared/i18n";
import {
  controlHrefForField,
  errorIdForIssue,
  languageRoleForField,
} from "../focus";
import {
  readLocalizedCopy,
  type LocalizedCopyView,
} from "./semantic_copy";
import { useLocalizedCopy } from "./use_localized_copy";

export type ProfileValidationIssueCode =
  | "native_language_required"
  | "learning_language_required"
  | "native_language_is_target"
  | "target_language_required"
  | "target_language_limit_exceeded"
  | "duplicate_target_language"
  | "unsupported_language"
  | "writing_system_required";

export type ValidationIssueView = {
  readonly code: ProfileValidationIssueCode;
  readonly field: string;
  readonly messageId: string;
  readonly fallbackText: string;
  readonly arguments?: readonly MessageArgument[];
};

export type ValidationSummaryView = {
  readonly componentType: "validation_summary";
  readonly variant: "default";
  readonly componentId: string;
  readonly heading: LocalizedCopyView;
  readonly issues: readonly ValidationIssueView[];
};

const ISSUE_CODES: readonly ProfileValidationIssueCode[] = [
  "native_language_required",
  "learning_language_required",
  "native_language_is_target",
  "target_language_required",
  "target_language_limit_exceeded",
  "duplicate_target_language",
  "unsupported_language",
  "writing_system_required",
];

const ISSUE_FALLBACK_TEXT: {
  readonly [Code in ProfileValidationIssueCode]: string;
} = {
  native_language_required: "Choose a native language.",
  learning_language_required: "Choose a learning language.",
  native_language_is_target:
    "The native language cannot also be a target language.",
  target_language_required: "Choose at least one target language.",
  target_language_limit_exceeded: "Choose at most five target languages.",
  duplicate_target_language: "Target languages must be unique.",
  unsupported_language: "Choose a supported language option.",
  writing_system_required: "Choose a writing system.",
};

const props = defineProps<{
  component: unknown;
  locale?: string;
}>();

const { visibleCopy, issueText } = useLocalizedCopy(() => props.locale);

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isIssueCode(value: unknown): value is ProfileValidationIssueCode {
  return (
    typeof value === "string" &&
    (ISSUE_CODES as readonly string[]).includes(value)
  );
}

function readIssue(value: unknown): ValidationIssueView | undefined {
  if (!isRecord(value)) {
    return undefined;
  }
  const code = value.code;
  const field = value.field;
  const messageId = value.messageId;
  if (
    !isIssueCode(code) ||
    typeof field !== "string" ||
    field.length < 1 ||
    field.length > 64 ||
    typeof messageId !== "string" ||
    messageId.length < 1 ||
    messageId.length > 80
  ) {
    return undefined;
  }
  const argumentsList = readMessageArguments(value.arguments);
  if (argumentsList === undefined) {
    return undefined;
  }
  return {
    code,
    field,
    messageId,
    fallbackText: ISSUE_FALLBACK_TEXT[code],
    ...(argumentsList.length === 0 ? {} : { arguments: argumentsList }),
  };
}

function readIssues(value: unknown): readonly ValidationIssueView[] | undefined {
  if (!Array.isArray(value) || value.length > 16) {
    return undefined;
  }
  const issues: ValidationIssueView[] = [];
  const seen = new Set<string>();
  for (const item of value) {
    const issue = readIssue(item);
    if (issue === undefined) {
      return undefined;
    }
    const key = JSON.stringify(item);
    if (seen.has(key)) {
      return undefined;
    }
    seen.add(key);
    issues.push(issue);
  }
  return issues;
}

const view = computed((): ValidationSummaryView | undefined => {
  const value = props.component;
  if (!isRecord(value)) {
    return undefined;
  }
  const componentId = value.componentId;
  const heading = readLocalizedCopy(value.heading);
  const issues = readIssues(value.issues);
  if (
    value.componentType !== "validation_summary" ||
    value.variant !== "default" ||
    typeof componentId !== "string" ||
    componentId.length === 0 ||
    heading === undefined ||
    issues === undefined
  ) {
    return undefined;
  }
  return {
    componentType: "validation_summary",
    variant: "default",
    componentId,
    heading,
    issues,
  };
});

const headingId = computed(() =>
  view.value === undefined ? undefined : `${view.value.componentId}-heading`,
);

const headingText = computed(() =>
  view.value === undefined ? "" : visibleCopy(view.value.heading),
);

const hasIssues = computed(
  () => view.value !== undefined && view.value.issues.length > 0,
);
</script>

<template>
  <section
    v-if="view"
    class="validation-summary"
    :aria-labelledby="headingId"
    :role="hasIssues ? 'alert' : undefined"
    :tabindex="hasIssues ? -1 : undefined"
    :data-component-id="view.componentId"
    :data-component-type="view.componentType"
    :data-variant="view.variant"
  >
    <h2
      :id="headingId"
      class="validation-summary__heading"
      tabindex="-1"
      :data-message-id="view.heading.messageId"
    >
      {{ headingText }}
    </h2>
    <ul
      v-if="hasIssues"
      class="validation-summary__issues"
    >
      <li
        v-for="issue in view.issues"
        :key="`${issue.field}-${issue.code}-${issue.messageId}`"
        class="validation-summary__issue"
        :id="errorIdForIssue(issue.field, issue.code)"
        :data-issue-code="issue.code"
        :data-issue-field="issue.field"
        :data-language-role="languageRoleForField(issue.field)"
        :data-message-id="issue.messageId"
      >
        <a
          v-if="controlHrefForField(issue.field)"
          class="validation-summary__issue-link"
          :href="controlHrefForField(issue.field)"
        >{{ issueText(issue) }}</a>
        <template v-else>{{ issueText(issue) }}</template>
      </li>
    </ul>
  </section>
</template>

<style scoped>
.validation-summary {
  display: flex;
  flex-direction: column;
  gap: 0.75rem;
  max-inline-size: 40rem;
  color: oklch(0.25 0.03 260);
}

.validation-summary__heading {
  margin-block: 0;
  font-size: 1.375rem;
  line-height: 1.3;
  font-weight: 600;
}

.validation-summary__heading:focus-visible,
.validation-summary:focus-visible {
  outline: 0.125rem solid oklch(0.45 0.12 260);
  outline-offset: 0.125rem;
}

.validation-summary__issues {
  display: flex;
  flex-direction: column;
  gap: 0.5rem;
  margin-block: 0;
  padding-inline-start: 1.25rem;
}

.validation-summary__issue {
  font-size: 1rem;
  line-height: 1.5;
}

.validation-summary__issue-link {
  color: inherit;
  text-decoration: underline;
}

.validation-summary__issue-link:focus-visible {
  outline: 0.125rem solid oklch(0.45 0.12 260);
  outline-offset: 0.125rem;
}
</style>
