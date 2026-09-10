/**
 * Locale plural/number formatting for ScreenDocument message IDs (T236).
 *
 * FR-A11Y-007: user-visible output is NFC; message IDs and other opaque
 * identifiers are not normalized. FR-A11Y-006: localized names and autonyms
 * are both shown when they exist and differ. FR-A11Y-010: counts use the
 * presentation locale's plural rules and number formatting.
 */
import { createI18n } from "vue-i18n";
import {
  catalogs,
  DEFAULT_PRESENTATION_LOCALE,
  PRESENTATION_LOCALES,
  type PresentationLocale,
} from "./catalogs";
import {
  pluralCountFrom,
  readLocalizedCopyInput,
  type LocalizedCopyInput,
  type MessageArgument,
} from "./arguments";

const PLACEHOLDER_PATTERN = /\{([A-Za-z][A-Za-z0-9_]*)\}/g;

function localePluralRule(locale: PresentationLocale) {
  const rules = new Intl.PluralRules(locale);
  const categories = rules.resolvedOptions().pluralCategories;
  return (choice: number, choicesLength: number): number => {
    const category = rules.select(choice);
    if (choicesLength === categories.length) {
      const index = categories.indexOf(category);
      return index < 0 ? choicesLength - 1 : index;
    }
    if (choicesLength === 2) {
      return category === "one" ? 0 : 1;
    }
    return Math.min(Math.abs(choice), choicesLength - 1);
  };
}

const numberFormats = {
  en: {
    decimal: {
      style: "decimal",
      useGrouping: true,
    },
  },
  ar: {
    decimal: {
      style: "decimal",
      useGrouping: true,
    },
  },
  he: {
    decimal: {
      style: "decimal",
      useGrouping: true,
    },
  },
} as const;

const i18n = createI18n({
  legacy: false,
  locale: DEFAULT_PRESENTATION_LOCALE,
  fallbackLocale: DEFAULT_PRESENTATION_LOCALE,
  messages: catalogs,
  numberFormats,
  pluralRules: {
    en: localePluralRule("en"),
    ar: localePluralRule("ar"),
    he: localePluralRule("he"),
  },
  missingWarn: false,
  fallbackWarn: false,
  warnHtmlInMessage: "off",
});

function isPresentationLocale(value: string): value is PresentationLocale {
  return (PRESENTATION_LOCALES as readonly string[]).includes(value);
}

/** Resolve a document or requested BCP 47 tag onto a catalog locale. */
export function resolvePresentationLocale(tag: string | undefined): PresentationLocale {
  if (tag === undefined || tag.length === 0) {
    return DEFAULT_PRESENTATION_LOCALE;
  }
  if (isPresentationLocale(tag)) {
    return tag;
  }
  const primary = tag.split("-")[0] ?? "";
  if (isPresentationLocale(primary)) {
    return primary;
  }
  return DEFAULT_PRESENTATION_LOCALE;
}

/** Read ScreenDocument.locale onto a catalog locale. */
export function readDocumentLocale(document: unknown): PresentationLocale {
  if (typeof document !== "object" || document === null || Array.isArray(document)) {
    return DEFAULT_PRESENTATION_LOCALE;
  }
  const locale = (document as { readonly locale?: unknown }).locale;
  if (typeof locale !== "string") {
    return DEFAULT_PRESENTATION_LOCALE;
  }
  return resolvePresentationLocale(locale);
}

export function formatNumber(
  value: number,
  locale: string | undefined = DEFAULT_PRESENTATION_LOCALE,
): string {
  const resolved = resolvePresentationLocale(locale);
  return i18n.global.n(value, "decimal", resolved);
}

function lookupCatalogValue(
  locale: PresentationLocale,
  messageId: string,
): unknown {
  const parts = messageId.split(".");
  let current: unknown = catalogs[locale];
  for (const part of parts) {
    if (typeof current !== "object" || current === null || !Object.hasOwn(current, part)) {
      return undefined;
    }
    current = (current as Record<string, unknown>)[part];
  }
  return current;
}

/**
 * Map a ScreenDocument message ID onto the catalog path that holds a string.
 *
 * Contract fixtures use `language.ar.name`. Guided catalogue keys are
 * `language.ar` and point at `{ name }` objects; T240 composed-app e2e needs
 * both so localized display names appear in option-name, not autonym fallback.
 */
function resolveCatalogMessageId(
  locale: PresentationLocale,
  messageId: string,
): string | undefined {
  const found = lookupCatalogValue(locale, messageId);
  if (typeof found === "string") {
    return messageId;
  }
  if (typeof found === "object" && found !== null && !Array.isArray(found)) {
    const name = (found as Record<string, unknown>).name;
    if (typeof name === "string") {
      return `${messageId}.name`;
    }
  }
  return undefined;
}

function lookupCatalogString(
  locale: PresentationLocale,
  messageId: string,
): string | undefined {
  const resolved = resolveCatalogMessageId(locale, messageId);
  if (resolved === undefined) {
    return undefined;
  }
  const value = lookupCatalogValue(locale, resolved);
  return typeof value === "string" ? value : undefined;
}

function placeholderNames(template: string): readonly string[] {
  const names = new Set<string>();
  for (const part of template.split("|")) {
    for (const match of part.matchAll(PLACEHOLDER_PATTERN)) {
      const name = match[1];
      if (name !== undefined) {
        names.add(name);
      }
    }
  }
  return [...names];
}

function interpolationValues(
  argumentsList: readonly MessageArgument[] | undefined,
  locale: PresentationLocale,
): Record<string, string> {
  const values: Record<string, string> = {};
  if (argumentsList === undefined) {
    return values;
  }
  for (const argument of argumentsList) {
    if (argument.kind === "text") {
      values[argument.name] = argument.value.normalize("NFC");
      continue;
    }
    values[argument.name] = formatNumber(argument.value, locale);
  }
  return values;
}

function nfcVisible(value: string): string {
  return value.normalize("NFC");
}

function translate(
  messageId: string,
  locale: PresentationLocale,
  values: Record<string, string>,
  plural: number | undefined,
): string {
  const options =
    plural === undefined ? { locale } : { locale, plural };
  return i18n.global.t(messageId, values, options);
}

export function formatMessage(
  messageId: string,
  options: {
    readonly locale?: string;
    readonly arguments?: readonly MessageArgument[];
    readonly fallbackText?: string;
  } = {},
): string {
  const locale = resolvePresentationLocale(options.locale);
  const fallback =
    options.fallbackText === undefined ? "" : nfcVisible(options.fallbackText);
  const resolvedId = resolveCatalogMessageId(locale, messageId);
  if (resolvedId === undefined) {
    return fallback;
  }
  const template = lookupCatalogString(locale, resolvedId);
  if (template === undefined) {
    return fallback;
  }
  const values = interpolationValues(options.arguments, locale);
  const needed = placeholderNames(template);
  for (const name of needed) {
    if (values[name] === undefined) {
      return fallback;
    }
  }
  const plural = pluralCountFrom(options.arguments);
  return nfcVisible(translate(resolvedId, locale, values, plural));
}

export function formatLocalizedCopy(
  copy: LocalizedCopyInput | unknown,
  locale?: string,
): string {
  const input = readLocalizedCopyInput(copy);
  if (input === undefined) {
    return "";
  }
  return formatMessage(input.messageId, {
    locale,
    arguments: input.arguments,
    fallbackText: input.fallbackText,
  });
}

export function formatProgressLabel(input: {
  readonly copy?: LocalizedCopyInput | unknown;
  readonly current: number;
  readonly total: number;
  readonly locale?: string;
}): string {
  const copy = input.copy === undefined ? undefined : readLocalizedCopyInput(input.copy);
  const messageId = copy?.messageId ?? "progress.label";
  const fallbackText = copy?.fallbackText;
  const extra: MessageArgument[] = [
    { kind: "integer", name: "current", value: input.current },
    { kind: "integer", name: "total", value: input.total },
  ];
  const existing = copy?.arguments ?? [];
  const names = new Set(existing.map((argument) => argument.name));
  const argumentsList = [
    ...existing,
    ...extra.filter((argument) => !names.has(argument.name)),
  ];
  return formatMessage(messageId, {
    locale: input.locale,
    arguments: argumentsList,
    fallbackText,
  });
}

export function formatTargetCount(
  count: number,
  locale?: string,
): string {
  return formatMessage("onboarding.target.count", {
    locale,
    arguments: [{ kind: "integer", name: "n", value: count }],
    fallbackText: String(count),
  });
}

export type LanguageOptionLabel = {
  readonly name: string;
  readonly autonym?: string;
};

/**
 * Localized catalogue name plus autonym when both exist and differ (FR-A11Y-006).
 * Option IDs are not accepted or normalized here.
 */
export function formatLanguageOptionLabel(input: {
  readonly displayName: LocalizedCopyInput | unknown;
  readonly nativeName?: string;
  readonly locale?: string;
}): LanguageOptionLabel {
  const name = formatLocalizedCopy(input.displayName, input.locale);
  if (input.nativeName === undefined) {
    return { name };
  }
  const autonym = input.nativeName.normalize("NFC");
  if (autonym.length === 0 || autonym === name) {
    return { name };
  }
  return { name, autonym };
}

export function catalogHasMessage(
  messageId: string,
  locale?: string,
): boolean {
  return lookupCatalogString(resolvePresentationLocale(locale), messageId) !== undefined;
}
