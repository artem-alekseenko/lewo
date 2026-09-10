import { computed, reactive, ref, watch, type MaybeRefOrGetter } from "vue";
import { fieldAttrsForRole, type FocusFieldAttrs } from "../focus";
import { usePresentationLocale } from "../presentation_locale";
import { confirmButtonClass, visibleCopyText } from "./semantic_copy";
import {
  optionLabel,
  selectedIdsInCatalogOrder,
  selectionIsConfirmable,
  toggleSelectedOption,
  type ConfirmRolePayload,
  type LanguageSelectorView,
  type OptionLabelView,
} from "./language_selector_model";

export type LanguageSelectorBindings = {
  readonly view: LanguageSelectorView | undefined;
  readonly promptId: string | undefined;
  readonly promptText: string;
  readonly confirmLabel: string;
  readonly confirmClass: string;
  readonly controlName: string;
  readonly canConfirm: boolean;
  readonly isMultiple: boolean;
  readonly focusFieldAttrs: FocusFieldAttrs | undefined;
  isSelected: (optionId: string) => boolean;
  optionIsDisabled: (optionId: string) => boolean;
  visibleOptionLabel: (optionId: string) => OptionLabelView | undefined;
  toggle: (optionId: string) => void;
  confirm: () => ConfirmRolePayload | undefined;
};

export function useLanguageSelector(
  readComponent: () => unknown,
  readCatalog: () => unknown,
  parse: (component: unknown, catalog: unknown) => LanguageSelectorView | undefined,
  block: string,
  readLocale: MaybeRefOrGetter<string | undefined> = () => undefined,
): LanguageSelectorBindings {
  const locale = usePresentationLocale(readLocale);
  const view = computed(() => parse(readComponent(), readCatalog()));
  const selectedOptionIds = ref<string[]>([]);

  watch(
    () => view.value?.componentId,
    () => {
      selectedOptionIds.value = [];
    },
  );

  const allowedIds = computed(() => {
    const current = view.value;
    return new Set(
      current === undefined
        ? []
        : current.options.map((option) => option.optionId),
    );
  });

  const orderedSelection = computed(() => {
    const current = view.value;
    if (current === undefined) {
      return [];
    }
    return selectedIdsInCatalogOrder(current.options, selectedOptionIds.value);
  });

  function isSelected(optionId: string): boolean {
    return orderedSelection.value.includes(optionId);
  }

  function optionIsDisabled(optionId: string): boolean {
    const current = view.value;
    if (current === undefined || current.selectionMode === "single") {
      return false;
    }
    if (isSelected(optionId)) {
      return false;
    }
    return orderedSelection.value.length >= current.maxSelections;
  }

  function visibleOptionLabel(optionId: string): OptionLabelView | undefined {
    const option = view.value?.options.find((item) => item.optionId === optionId);
    return option === undefined
      ? undefined
      : optionLabel(option, locale.value);
  }

  function toggle(optionId: string): void {
    const current = view.value;
    if (current === undefined) {
      return;
    }
    selectedOptionIds.value = toggleSelectedOption(
      current.selectionMode,
      orderedSelection.value,
      optionId,
      allowedIds.value,
      current.maxSelections,
    );
  }

  function confirm(): ConfirmRolePayload | undefined {
    const current = view.value;
    if (
      current === undefined ||
      !selectionIsConfirmable(
        current.selectionMode,
        orderedSelection.value,
        current.maxSelections,
      )
    ) {
      return undefined;
    }
    return {
      action: current.confirmAction,
      role: current.role,
      selectedOptionIds: orderedSelection.value,
    };
  }

  return reactive({
    view,
    promptId: computed(() =>
      view.value === undefined ? undefined : `${view.value.componentId}-prompt`,
    ),
    promptText: computed(() =>
      view.value === undefined
        ? ""
        : visibleCopyText(view.value.prompt, locale.value),
    ),
    confirmLabel: computed(() =>
      view.value === undefined
        ? ""
        : visibleCopyText(view.value.confirmAction.label, locale.value),
    ),
    confirmClass: computed(() =>
      view.value === undefined
        ? ""
        : confirmButtonClass(block, view.value.confirmAction.emphasis),
    ),
    controlName: computed(() =>
      view.value === undefined ? "" : `${view.value.componentId}-option`,
    ),
    canConfirm: computed(() => {
      const current = view.value;
      if (current === undefined) {
        return false;
      }
      return selectionIsConfirmable(
        current.selectionMode,
        orderedSelection.value,
        current.maxSelections,
      );
    }),
    isMultiple: computed(
      () => view.value?.selectionMode === "multiple_up_to_five",
    ),
    focusFieldAttrs: computed(() => fieldAttrsForRole(view.value?.role)),
    isSelected,
    optionIsDisabled,
    visibleOptionLabel,
    toggle,
    confirm,
  });
}
