/**
 * Precompiled ScreenDocument message catalogs (T236, ADR-0003).
 *
 * TypeSpec carries message IDs and typed text/integer/number arguments, not
 * executable ICU strings. Nested keys match dotted `messageId` values.
 */
export const DEFAULT_PRESENTATION_LOCALE = "en";

export const PRESENTATION_LOCALES = ["en", "ar", "he"] as const;

export type PresentationLocale = (typeof PRESENTATION_LOCALES)[number];

const languageEn = {
  en: { name: "English" },
  es: { name: "Spanish" },
  ar: { name: "Arabic" },
  de: { name: "German" },
  fr: { name: "French" },
  he: { name: "Hebrew" },
  it: { name: "Italian" },
  pt_br: { name: "Portuguese (Brazil)" },
  pt_pt: { name: "Portuguese (Portugal)" },
  ru: { name: "Russian" },
  sr: { name: "Serbian" },
  sr_cyrl: { name: "Serbian (Cyrillic)" },
  sr_latn: { name: "Serbian (Latin)" },
  zh: { name: "Chinese" },
  zh_hans: { name: "Simplified Chinese" },
  zh_hant: { name: "Traditional Chinese" },
} as const;

const languageAr = {
  en: { name: "الإنجليزية" },
  es: { name: "الإسبانية" },
  ar: { name: "العربية" },
  de: { name: "الألمانية" },
  fr: { name: "الفرنسية" },
  he: { name: "العبرية" },
  it: { name: "الإيطالية" },
  pt_br: { name: "البرتغالية (البرازيل)" },
  pt_pt: { name: "البرتغالية (البرتغال)" },
  ru: { name: "الروسية" },
  sr: { name: "الصربية" },
  sr_cyrl: { name: "الصربية (السيريلية)" },
  sr_latn: { name: "الصربية (اللاتينية)" },
  zh: { name: "الصينية" },
  zh_hans: { name: "الصينية المبسطة" },
  zh_hant: { name: "الصينية التقليدية" },
} as const;

const languageHe = {
  en: { name: "אנגלית" },
  es: { name: "ספרדית" },
  ar: { name: "ערבית" },
  de: { name: "גרמנית" },
  fr: { name: "צרפתית" },
  he: { name: "עברית" },
  it: { name: "איטלקית" },
  pt_br: { name: "פורטוגזית (ברזיל)" },
  pt_pt: { name: "פורטוגזית (פורטוגל)" },
  ru: { name: "רוסית" },
  sr: { name: "סרבית" },
  sr_cyrl: { name: "סרבית (קירילית)" },
  sr_latn: { name: "סרבית (לטינית)" },
  zh: { name: "סינית" },
  zh_hans: { name: "סינית פשוטה" },
  zh_hant: { name: "סינית מסורתית" },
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
  },
  ext: {
    beta_notice: "Beta preview tip.",
  },
} as const;

export const ar = {
  onboarding: {
    roles: {
      heading: "أدوار اللغة",
      body: "لكل لغة دور.",
    },
    native: {
      prompt: "اختر اللغة الأصلية.",
    },
    learning: {
      prompt: "اختر لغة التعلم.",
    },
    target: {
      prompt: "اختر اللغة المستهدفة.",
      count:
        "لا توجد لغات مستهدفة | لغة مستهدفة واحدة | لغتان مستهدفتان | {n} لغات مستهدفة | {n} لغة مستهدفة | {n} لغة مستهدفة",
    },
    confirm: {
      heading: "تأكيد الملف",
      native: "الأصلية",
      learning: "التعلم",
      targets: "المستهدفة",
      target_count:
        "لا توجد لغات مستهدفة | لغة مستهدفة واحدة | لغتان مستهدفتان | {n} لغات مستهدفة | {n} لغة مستهدفة | {n} لغة مستهدفة",
    },
    submit: {
      heading: "إرسال الملف",
      body: "احفظ ملفك اللغوي.",
    },
    compact: {
      heading: "الملف اللغوي",
    },
    validation: {
      heading: "صحح اختيارات اللغة التالية",
    },
    status: {
      resolving: "جارٍ تحميل الإعداد.",
      rendering: "جارٍ تجهيز الإعداد.",
      editing: "أكمل ملفك اللغوي.",
      submitting: "جارٍ حفظ الملف اللغوي.",
      completed: "تم حفظ الملف اللغوي.",
      compatibility_fallback: "لا يمكن عرض هذه الشاشة بأمان.",
      authentication_paused: "يلزم تسجيل الدخول للمتابعة.",
      reconnect_required: "انقطع الاتصال. حاول مرة أخرى.",
      terminal_failure: "تعذر متابعة الإعداد.",
    },
    guided: {
      step_count: "الخطوة {current} من {total}",
    },
  },
  action: {
    continue: "متابعة",
    confirm: "تأكيد",
    back: "رجوع",
    submit: "إرسال",
    exit: "خروج",
    submit_language_profile: "إرسال الملف اللغوي",
  },
  language: languageAr,
  progress: {
    label: "الخطوة {current} من {total}",
  },
  validation: {
    native_language_required: "اختر لغة أصلية.",
    learning_language_required: "اختر لغة تعلم.",
    native_language_is_target: "لا يمكن أن تكون اللغة الأصلية لغة مستهدفة أيضاً.",
    target_language_required: "اختر لغة مستهدفة واحدة على الأقل.",
    target_language_limit_exceeded: "اختر {n} لغات مستهدفة كحد أقصى.",
    duplicate_target_language: "يجب أن تكون اللغات المستهدفة فريدة.",
    unsupported_language: "اختر خيار لغة مدعوماً.",
    writing_system_required: "اختر نظام كتابة لـ {role}.",
  },
  error: {
    authentication_required: "يلزم تسجيل الدخول.",
    token_expired: "انتهت صلاحية تسجيل الدخول. تابع بعد تسجيل الدخول.",
    invalid_token: "تسجيل الدخول غير صالح.",
    authentication_unavailable: "تسجيل الدخول غير متاح.",
    identity_not_mappable: "لا يمكن استخدام هذا الحساب.",
    consent_required: "الموافقة المطلوبة غير متوفرة.",
    account_disabled: "هذا الحساب معطّل.",
    account_deleted: "هذا الحساب محذوف.",
    account_access_unavailable: "الوصول إلى الحساب غير متاح.",
    identity_unavailable: "البحث عن الحساب غير متاح.",
    eligibility_unavailable: "تعذر تحديد الأهلية.",
    resource_not_found: "لم يتم العثور على المورد المطلوب.",
    screen_compatibility_unavailable: "لا يمكن عرض هذه الشاشة على هذا العميل.",
    language_set_version_conflict: "تم تحديث الملف اللغوي في مكان آخر.",
    operation_identifier_reused: "طلب الحفظ هذا مستخدم مسبقاً.",
    event_identifier_reused: "تم تسجيل هذا الحدث مسبقاً.",
    operation_expired: "انتهت صلاحية طلب الحفظ هذا.",
    operation_id_not_created: "تعذر إنشاء معرّف الحفظ.",
    operation_id_unavailable: "معرّف الحفظ غير متاح.",
    input_limit_exceeded: "الطلب كبير جداً.",
    native_language_required: "اختر لغة أصلية.",
    learning_language_required: "اختر لغة تعلم.",
    native_language_is_target: "لا يمكن أن تكون اللغة الأصلية لغة مستهدفة أيضاً.",
    target_language_required: "اختر لغة مستهدفة واحدة على الأقل.",
    target_language_limit_exceeded: "اختر خمس لغات مستهدفة كحد أقصى.",
    duplicate_target_language: "يجب أن تكون اللغات المستهدفة فريدة.",
    unsupported_language: "اختر خيار لغة مدعوماً.",
    writing_system_required: "اختر نظام كتابة.",
    event_payload_invalid: "تعذر قبول الحدث.",
    rate_limit_exceeded: "طلبات كثيرة جداً. حاول لاحقاً.",
    cross_origin_request: "أصل الطلب غير مسموح.",
    invalid_request_origin: "أصل الطلب غير مسموح.",
  },
  ext: {
    beta_notice: "تنبيه معاينة تجريبية.",
  },
} as const;

export const he = {
  onboarding: {
    roles: {
      heading: "תפקידי שפה",
      body: "לכל שפה יש תפקיד.",
    },
    native: {
      prompt: "בחרו שפת אם.",
    },
    learning: {
      prompt: "בחרו שפת לימוד.",
    },
    target: {
      prompt: "בחרו שפת יעד.",
      count: "שפת יעד אחת | שתי שפות יעד | {n} שפות יעד",
    },
    confirm: {
      heading: "אישור הפרופיל",
      native: "שפת אם",
      learning: "לימוד",
      targets: "יעד",
      target_count: "שפת יעד אחת | שתי שפות יעד | {n} שפות יעד",
    },
    submit: {
      heading: "שליחת הפרופיל",
      body: "שמרו את פרופיל השפה.",
    },
    compact: {
      heading: "פרופיל שפה",
    },
    validation: {
      heading: "תקנו את בחירות השפה הבאות",
    },
    status: {
      resolving: "טוען את ההצטרפות.",
      rendering: "מכין את ההצטרפות.",
      editing: "השלימו את פרופיל השפה.",
      submitting: "שומר את פרופיל השפה.",
      completed: "פרופיל השפה נשמר.",
      compatibility_fallback: "לא ניתן להציג מסך זה בבטחה.",
      authentication_paused: "נדרשת התחברות כדי להמשיך.",
      reconnect_required: "החיבור אבד. נסו שוב.",
      terminal_failure: "לא ניתן להמשיך בהצטרפות.",
    },
    guided: {
      step_count: "שלב {current} מתוך {total}",
    },
  },
  action: {
    continue: "המשך",
    confirm: "אישור",
    back: "חזרה",
    submit: "שליחה",
    exit: "יציאה",
    submit_language_profile: "שליחת פרופיל השפה",
  },
  language: languageHe,
  progress: {
    label: "שלב {current} מתוך {total}",
  },
  validation: {
    native_language_required: "בחרו שפת אם.",
    learning_language_required: "בחרו שפת לימוד.",
    native_language_is_target: "שפת האם לא יכולה להיות גם שפת יעד.",
    target_language_required: "בחרו לפחות שפת יעד אחת.",
    target_language_limit_exceeded: "בחרו לכל היותר {n} שפות יעד.",
    duplicate_target_language: "שפות היעד חייבות להיות ייחודיות.",
    unsupported_language: "בחרו אפשרות שפה נתמכת.",
    writing_system_required: "בחרו שיטת כתב עבור {role}.",
  },
  error: {
    authentication_required: "נדרשת התחברות.",
    token_expired: "תוקף ההתחברות פג. המשיכו לאחר התחברות.",
    invalid_token: "ההתחברות אינה תקפה.",
    authentication_unavailable: "ההתחברות אינה זמינה.",
    identity_not_mappable: "לא ניתן להשתמש בחשבון זה.",
    consent_required: "חסרה הסכמה נדרשת.",
    account_disabled: "חשבון זה מושבת.",
    account_deleted: "חשבון זה נמחק.",
    account_access_unavailable: "הגישה לחשבון אינה זמינה.",
    identity_unavailable: "איתור החשבון אינו זמין.",
    eligibility_unavailable: "לא ניתן לקבוע זכאות.",
    resource_not_found: "המשאב המבוקש לא נמצא.",
    screen_compatibility_unavailable: "לא ניתן להציג מסך זה בלקוח זה.",
    language_set_version_conflict: "פרופיל השפה עודכן במקום אחר.",
    operation_identifier_reused: "בקשת השמירה כבר שומשה.",
    event_identifier_reused: "האירוע כבר נרשם.",
    operation_expired: "תוקף בקשת השמירה פג.",
    operation_id_not_created: "לא ניתן ליצור מזהה שמירה.",
    operation_id_unavailable: "מזהה השמירה אינו זמין.",
    input_limit_exceeded: "הבקשה גדולה מדי.",
    native_language_required: "בחרו שפת אם.",
    learning_language_required: "בחרו שפת לימוד.",
    native_language_is_target: "שפת האם לא יכולה להיות גם שפת יעד.",
    target_language_required: "בחרו לפחות שפת יעד אחת.",
    target_language_limit_exceeded: "בחרו לכל היותר חמש שפות יעד.",
    duplicate_target_language: "שפות היעד חייבות להיות ייחודיות.",
    unsupported_language: "בחרו אפשרות שפה נתמכת.",
    writing_system_required: "בחרו שיטת כתב.",
    event_payload_invalid: "לא ניתן לקבל את האירוע.",
    rate_limit_exceeded: "יותר מדי בקשות. נסו מאוחר יותר.",
    cross_origin_request: "מקור הבקשה אינו מותר.",
    invalid_request_origin: "מקור הבקשה אינו מותר.",
  },
  ext: {
    beta_notice: "טיפ תצוגה מקדימה בניסיון.",
  },
} as const;

export const catalogs = {
  en,
  ar,
  he,
} as const;
