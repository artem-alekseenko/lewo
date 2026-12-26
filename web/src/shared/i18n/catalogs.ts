/**
 * Precompiled ScreenDocument message catalogs (T236, ADR-0003).
 *
 * TypeSpec carries message IDs and typed text/integer/number arguments, not
 * executable ICU strings. Nested keys match dotted `messageId` values.
 */
export const DEFAULT_PRESENTATION_LOCALE = "en";

/** English is the only interface locale; other requested locales fall back to it. */
export const PRESENTATION_LOCALES = ["en"] as const;

export type PresentationLocale = (typeof PRESENTATION_LOCALES)[number];

/**
 * Language names of the options of the embedded catalogue
 * (backend/bootstrap/language-catalogue/catalogue.json): en, ru, sr, sr-Cyrl
 * and sr-Latn. The key is the part of `localizedNameKey` after `language.`.
 */
const languageEn = {
  en: { name: "English" },
  ru: { name: "Russian" },
  sr: { name: "Serbian" },
  sr_cyrl: { name: "Serbian (Cyrillic)" },
  sr_latn: { name: "Serbian (Latin)" },
} as const;

export const en = {
  onboarding: {
    roles: {
      heading: "Language roles",
      body: "Each language has a role.",
    },
    native: {
      prompt: "Choose native language.",
    },
    learning: {
      prompt: "Choose learning language.",
    },
    target: {
      prompt: "Choose target language.",
      count: "{n} target language | {n} target languages",
    },
    confirm: {
      heading: "Confirm profile",
      native: "Native",
      learning: "Learning",
      targets: "Targets",
      target_count: "{n} target language | {n} target languages",
    },
    submit: {
      heading: "Submit profile",
      body: "Save your language profile.",
    },
    compact: {
      heading: "Language profile",
    },
    validation: {
      heading: "Fix these language choices",
    },
    status: {
      resolving: "Loading onboarding.",
      rendering: "Preparing onboarding.",
      editing: "Complete your language profile.",
      submitting: "Saving language profile.",
      completed: "Language profile saved.",
      compatibility_fallback: "This screen cannot be shown safely.",
      authentication_paused: "Sign-in is required to continue.",
      reconnect_required: "Connection lost. Try again.",
      terminal_failure: "Onboarding could not continue.",
    },
    guided: {
      step_count: "Step {current} of {total}",
    },
  },
  action: {
    continue: "Continue",
    confirm: "Confirm",
    back: "Back",
    submit: "Submit",
    exit: "Exit",
    submit_language_profile: "Submit language profile",
  },
  language: languageEn,
  progress: {
    label: "Step {current} of {total}",
  },
  validation: {
    native_language_required: "Choose a native language.",
    learning_language_required: "Choose a learning language.",
    native_language_is_target:
      "The native language cannot also be a target language.",
    target_language_required: "Choose at least one target language.",
    target_language_limit_exceeded: "Choose at most {n} target languages.",
    duplicate_target_language: "Target languages must be unique.",
    unsupported_language: "Choose a supported language option.",
    writing_system_required: "Choose a writing system for {role}.",
  },
  error: {
    authentication_required: "Sign-in is required.",
    token_expired: "Sign-in expired. Continue after sign-in.",
    invalid_token: "Sign-in is not valid.",
    authentication_unavailable: "Sign-in is unavailable.",
    identity_not_mappable: "This account cannot be used.",
    consent_required: "Required consent is missing.",
    account_disabled: "This account is disabled.",
    account_deleted: "This account is deleted.",
    account_access_unavailable: "Account access is unavailable.",
    identity_unavailable: "Account lookup is unavailable.",
    eligibility_unavailable: "Eligibility could not be determined.",
    resource_not_found: "The requested resource was not found.",
    screen_compatibility_unavailable:
      "This screen cannot be shown on this client.",
    language_set_version_conflict: "The language profile was updated elsewhere.",
    operation_identifier_reused: "This save request was already used.",
    event_identifier_reused: "This event was already recorded.",
    operation_expired: "This save request expired.",
    operation_id_not_created: "A save identifier could not be created.",
    operation_id_unavailable: "A save identifier is unavailable.",
    input_limit_exceeded: "The request is too large.",
    native_language_required: "Choose a native language.",
    learning_language_required: "Choose a learning language.",
    native_language_is_target:
      "The native language cannot also be a target language.",
    target_language_required: "Choose at least one target language.",
    target_language_limit_exceeded: "Choose at most five target languages.",
    duplicate_target_language: "Target languages must be unique.",
    unsupported_language: "Choose a supported language option.",
    writing_system_required: "Choose a writing system.",
    event_payload_invalid: "The event could not be accepted.",
    rate_limit_exceeded: "Too many requests. Try again later.",
    cross_origin_request: "The request origin is not allowed.",
    invalid_request_origin: "The request origin is not allowed.",
    invalid_input: "Check the word and try again.",
    invalid_cursor: "The list position is no longer valid. Reload the list.",
    not_found: "This entry was not found.",
    language_not_in_set: "This language is not in your language profile.",
    onboarding_incomplete: "Complete your language profile first.",
    operation_conflict: "This request was already used with other data.",
    language_set_changed: "Your languages changed. Look up the word again.",
    knowledge_changed: "The dictionary data changed. Look up the word again.",
    no_translations: "Choose at least one translation to save.",
    vocabulary_limit_reached: "Your vocabulary is full. Delete an entry to add more.",
    language_not_missing: "This language already has a translation.",
    rate_limited: "Too many requests. Try again later.",
    temporarily_unavailable: "Vocabulary is unavailable. Try again later.",
  },
  vocabulary: {
    heading: "Vocabulary",
    lookup: {
      base_form: "Showing results for “{word}”; “{typed}” is a form of this word.",
      heading: "Look up a word",
      language_label: "Language of the word",
      input_label: "Word or expression",
      submit: "Look up",
      searching: "Looking up.",
      not_found: "No meanings were found.",
      partial: "Some languages have no translation yet.",
      source_unavailable: "The dictionary is unavailable. Try again later.",
    },
    meanings: {
      heading: "Meanings",
      count: "{n} meaning | {n} meanings",
      choose: "Choose the meaning you want to learn.",
      word_of: "Meaning of the word",
      gloss_label: "English gloss",
      translation_label: "Translation in {language}",
      save: "Save entry",
      saving: "Saving entry.",
      saved: "Entry saved.",
      status_ready: "Ready",
      status_draft: "Draft",
    },
    detail: {
      heading: "Saved entry",
      confirm: "Confirm the {language} translation",
      confirming: "Saving the translation.",
      confirmed: "Translation added.",
      withdrawn: "The dictionary no longer confirms this translation. Your entry keeps it.",
    },
    list: {
      heading: "Your entries",
      empty: "You have no saved entries yet.",
      count: "{n} entry shown. | {n} entries shown.",
      added: "Added on {date}",
      more: "Show more entries",
      retry: "Try again",
      open: "Open the entry {form}",
      delete: "Delete the entry {form}",
      confirm_question: "Delete the entry {form} from your vocabulary?",
      confirm: "Delete entry",
      cancel: "Cancel",
      deleting: "Deleting entry.",
      deleted: "Entry deleted.",
      delete_expired: "The deletion was not sent in time. Delete the entry again.",
    },
    missing: {
      heading: "Missing languages",
      body: "No translation yet for {languages}.",
      none: "Every language has a translation.",
    },
    attribution: {
      source: "Source: {source}",
      entry_link: "{source} entry for {form}",
      licence_link: "Licence: {licence}",
      change_notice: "Changes: {notice}",
    },
    about: {
      heading: "About the data",
      link: "About the data",
      intro: "Dictionary text comes from these sources.",
      source_name: "Source",
      version_date: "Version date",
      active_version: "{version}, active since {date}",
      licence: "Licence",
      change_notice: "Changes",
    },
  },
  ext: {
    beta_notice: "Beta preview tip.",
  },
} as const;

export const catalogs = {
  en,
} as const;
