/**
 * Document presentation locale for ScreenDocument catalogs (T236).
 *
 * RTL reading/focus coordination remains T238; this module only supplies the
 * catalog locale resolved from ScreenDocument.locale.
 */
import {
  computed,
  inject,
  provide,
  toValue,
  type ComputedRef,
  type InjectionKey,
  type MaybeRefOrGetter,
} from "vue";
import {
  DEFAULT_PRESENTATION_LOCALE,
  readDocumentLocale,
  resolvePresentationLocale,
} from "@/shared/i18n";

export const PRESENTATION_LOCALE_KEY: InjectionKey<ComputedRef<string>> =
  Symbol("lewo-presentation-locale");

export function providePresentationLocale(
  document: MaybeRefOrGetter<unknown>,
): ComputedRef<string> {
  const locale = computed(() => readDocumentLocale(toValue(document)));
  provide(PRESENTATION_LOCALE_KEY, locale);
  return locale;
}

export function usePresentationLocale(
  explicit?: MaybeRefOrGetter<string | undefined>,
): ComputedRef<string> {
  const injected = inject(PRESENTATION_LOCALE_KEY, undefined);
  return computed(() => {
    const override = explicit === undefined ? undefined : toValue(explicit);
    if (override !== undefined && override.length > 0) {
      return resolvePresentationLocale(override);
    }
    return injected?.value ?? DEFAULT_PRESENTATION_LOCALE;
  });
}
