/**
 * Client-owned i18n catalogs for ScreenDocument message IDs (T236).
 */
export {
  catalogs,
  DEFAULT_PRESENTATION_LOCALE,
  PRESENTATION_LOCALES,
  ar,
  en,
  he,
  type PresentationLocale,
} from "./catalogs";
export {
  INT32_MAX,
  INT32_MIN,
  MAX_ARGUMENT_NAME_CHARS,
  MAX_MESSAGE_ARGUMENTS,
  MAX_NUMBER_ARGUMENT,
  MAX_TEXT_ARGUMENT_CHARS,
  MIN_NUMBER_ARGUMENT,
  pluralCountFrom,
  readLocalizedCopyInput,
  readMessageArgument,
  readMessageArguments,
  type IntegerMessageArgument,
  type LocalizedCopyInput,
  type MessageArgument,
  type NumberMessageArgument,
  type TextMessageArgument,
} from "./arguments";
export {
  catalogHasMessage,
  formatLanguageOptionLabel,
  formatLocalizedCopy,
  formatMessage,
  formatNumber,
  formatProgressLabel,
  formatTargetCount,
  readDocumentLocale,
  resolvePresentationLocale,
  type LanguageOptionLabel,
} from "./format";
