/**
 * RTL logical reading, selection, and focus (T238, FR-A11Y-008/009).
 *
 * ScreenDocument locale and direction are declared on the presentation host.
 * Host `lang` keeps the document LanguageTag (region and script included).
 * Catalog-locale mapping for message formatting stays in `readDocumentLocale`.
 * `onboarding.css` mirrors layout with logical properties keyed off `dir`.
 * Tab/selection order stays DOM/catalog source order so reading remains
 * logical; option `dir` isolates mixed-script labels without collapsing
 * script or region identity.
 */
import { computed, toValue, type ComputedRef, type MaybeRefOrGetter } from "vue";
import { DEFAULT_PRESENTATION_LOCALE } from "@/shared/i18n";
import { nextTabTarget, tabbableElements } from "./focus";

export const DOCUMENT_DIRECTIONS = ["ltr", "rtl"] as const;

export type DocumentDirection = (typeof DOCUMENT_DIRECTIONS)[number];

export const DEFAULT_DOCUMENT_DIRECTION: DocumentDirection = "ltr";

/** TypeSpec LanguageTag length; canonical BCP 47 is an application invariant. */
const MIN_LANGUAGE_TAG_CHARS = 2;
const MAX_LANGUAGE_TAG_CHARS = 35;

export type DocumentPresentationAttrs = {
  readonly lang: string;
  readonly dir: DocumentDirection;
};

export type OptionBidiAttrs = {
  readonly dir: DocumentDirection;
};

export type OptionReadingIdentity = {
  readonly optionId: string;
  readonly tag: string;
  readonly direction: DocumentDirection;
  readonly script?: string;
  readonly region?: string;
};

export function isDocumentDirection(
  value: unknown,
): value is DocumentDirection {
  return value === "ltr" || value === "rtl";
}

/**
 * Canonical BCP 47 form of a ScreenDocument LanguageTag. Region and script
 * subtags are retained; catalog fallback is not applied here.
 */
export function canonicalizeDeclaredLanguageTag(tag: string): string {
  if (
    tag.length < MIN_LANGUAGE_TAG_CHARS ||
    tag.length > MAX_LANGUAGE_TAG_CHARS
  ) {
    return DEFAULT_PRESENTATION_LOCALE;
  }
  try {
    const canonical = new Intl.Locale(tag).toString();
    if (
      canonical.length < MIN_LANGUAGE_TAG_CHARS ||
      canonical.length > MAX_LANGUAGE_TAG_CHARS
    ) {
      return DEFAULT_PRESENTATION_LOCALE;
    }
    return canonical;
  } catch {
    return DEFAULT_PRESENTATION_LOCALE;
  }
}

/**
 * Host `lang` value: validated ScreenDocument.locale, not the i18n catalog
 * locale used for message formatting.
 */
export function readDocumentPresentationLocale(document: unknown): string {
  if (typeof document !== "object" || document === null || Array.isArray(document)) {
    return DEFAULT_PRESENTATION_LOCALE;
  }
  const locale = (document as { readonly locale?: unknown }).locale;
  if (typeof locale !== "string") {
    return DEFAULT_PRESENTATION_LOCALE;
  }
  return canonicalizeDeclaredLanguageTag(locale);
}

/**
 * ScreenDocument.direction is authoritative. Unknown or missing values fail
 * closed to LTR rather than inferring direction from locale.
 */
export function readDocumentDirection(document: unknown): DocumentDirection {
  if (typeof document !== "object" || document === null || Array.isArray(document)) {
    return DEFAULT_DOCUMENT_DIRECTION;
  }
  const direction = (document as { readonly direction?: unknown }).direction;
  return direction === "rtl" ? "rtl" : DEFAULT_DOCUMENT_DIRECTION;
}

export function documentPresentationAttrs(
  document: unknown,
): DocumentPresentationAttrs {
  return {
    lang: readDocumentPresentationLocale(document),
    dir: readDocumentDirection(document),
  };
}

export function optionBidiAttrs(direction: unknown): OptionBidiAttrs {
  return {
    dir: direction === "rtl" ? "rtl" : DEFAULT_DOCUMENT_DIRECTION,
  };
}

/**
 * Direction is presentation-only. Opaque option IDs plus optional script and
 * region stay the identity; they are never derived from `dir`.
 */
export function readOptionReadingIdentity(
  value: unknown,
): OptionReadingIdentity | undefined {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    return undefined;
  }
  const record = value as Record<string, unknown>;
  if (typeof record.optionId !== "string" || record.optionId.length === 0) {
    return undefined;
  }
  if (typeof record.tag !== "string" || record.tag.length === 0) {
    return undefined;
  }
  const identity: OptionReadingIdentity = {
    optionId: record.optionId,
    tag: record.tag,
    direction: record.direction === "rtl" ? "rtl" : DEFAULT_DOCUMENT_DIRECTION,
  };
  if (typeof record.script === "string" && record.script.length > 0) {
    return {
      ...identity,
      script: record.script,
      ...(typeof record.region === "string" && record.region.length > 0
        ? { region: record.region }
        : {}),
    };
  }
  if (typeof record.region === "string" && record.region.length > 0) {
    return { ...identity, region: record.region };
  }
  return identity;
}

/**
 * Catalog/DOM source order is reading order in both LTR and RTL. Visual
 * mirroring is CSS `dir` plus logical properties, not array reversal.
 */
export function optionsInLogicalReadingOrder<T>(
  options: readonly T[],
  _direction: DocumentDirection = DEFAULT_DOCUMENT_DIRECTION,
): readonly T[] {
  return options;
}

export function logicalTabSequence(
  root: ParentNode,
  _direction: DocumentDirection = DEFAULT_DOCUMENT_DIRECTION,
): HTMLElement[] {
  return tabbableElements(root);
}

/**
 * Tab stays in source order. Native radio/checkbox groups honor ancestor
 * `dir` for arrow-key selection, so this layer does not capture arrows.
 */
export function nextLogicalTabTarget(
  root: ParentNode,
  current: Element | null,
  shiftKey: boolean,
  _direction: DocumentDirection = DEFAULT_DOCUMENT_DIRECTION,
): HTMLElement | null {
  return nextTabTarget(root, current, shiftKey);
}

export function shouldPreventSelectionArrowKey(_event: KeyboardEvent): boolean {
  return false;
}

export function useDocumentPresentation(
  documentSource: MaybeRefOrGetter<unknown>,
): ComputedRef<DocumentPresentationAttrs> {
  return computed(() => documentPresentationAttrs(toValue(documentSource)));
}

export const UNDECLARED_DOCUMENT_PRESENTATION: DocumentPresentationAttrs = {
  lang: DEFAULT_PRESENTATION_LOCALE,
  dir: DEFAULT_DOCUMENT_DIRECTION,
};
