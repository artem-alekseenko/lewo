/**
 * Presentation-locale copy helpers for semantic screen components (T236).
 */
import type { ComputedRef, MaybeRefOrGetter } from "vue";
import { formatMessage } from "@/shared/i18n";
import { usePresentationLocale } from "../presentation_locale";
import {
  optionLabel,
  type LanguageOptionView,
  type OptionLabelView,
} from "./language_selector_model";
import { visibleCopyText, type LocalizedCopyView } from "./semantic_copy";

export function useLocalizedCopy(
  explicitLocale?: MaybeRefOrGetter<string | undefined>,
): {
  readonly locale: ComputedRef<string>;
  visibleCopy: (copy: LocalizedCopyView) => string;
  optionLabelFor: (option: LanguageOptionView) => OptionLabelView;
  issueText: (issue: {
    readonly messageId: string;
    readonly fallbackText: string;
    readonly arguments?: LocalizedCopyView["arguments"];
  }) => string;
} {
  const locale = usePresentationLocale(explicitLocale);
  return {
    locale,
    visibleCopy: (copy) => visibleCopyText(copy, locale.value),
    optionLabelFor: (option) => optionLabel(option, locale.value),
    issueText: (issue) =>
      formatMessage(issue.messageId, {
        locale: locale.value,
        arguments: issue.arguments,
        fallbackText: issue.fallbackText,
      }),
  };
}
