//! `lexeme-normalization/2` fixtures: feature 018 rule 1 (T011, research R4, FR-001,
//! DM-005) and the feature 020 search key without stress and tone marks (T004, FR-001).
//!
//! Each pair of forms yields an equal or a distinct lookup key as R4 states: NFC, trim,
//! case folding for `en`, `fr`, `it`, `pt`, `ru` and `sr`, Arabic tashkeel and Hebrew
//! niqqud removed from the key only, Serbian keys transliterated to Latin. Forms of
//! 1–100 scalar values without control characters are accepted; others are rejected.
//! The match key keeps the rule 1 key; the search key also drops Russian and Serbian
//! stress and tone marks and equals the match key in every other language.

use knowledge::domain::normalization::{
    LEXEME_NORMALIZATION_RULE, MAX_FORM_SCALARS, NormalizationError, key_is_normalized_form,
    lookup_key, normalize,
};

fn key(language: &str, form: &str) -> String {
    normalize(language, form)
        .unwrap_or_else(|error| panic!("{language} {form:?} must normalize: {error}"))
        .key()
        .to_owned()
}

fn assert_same_key(language: &str, left: &str, right: &str) {
    assert_eq!(
        key(language, left),
        key(language, right),
        "{language}: {left:?} and {right:?} must share a lookup key"
    );
}

fn assert_distinct_key(language: &str, left: &str, right: &str) {
    assert_ne!(
        key(language, left),
        key(language, right),
        "{language}: {left:?} and {right:?} must have distinct lookup keys"
    );
}

#[test]
fn rule_identifier_is_versioned() {
    assert_eq!(LEXEME_NORMALIZATION_RULE, "lexeme-normalization/2");
}

#[test]
fn nfc_and_nfd_forms_share_a_key_and_display_form() {
    let pairs = [
        ("fr", "caf\u{00E9}", "cafe\u{0301}"),
        ("pt", "a\u{00E7}\u{00E3}o", "ac\u{0327}a\u{0303}o"),
        ("it", "citt\u{00E0}", "citta\u{0300}"),
        ("ru", "\u{0451}\u{0436}", "\u{0435}\u{0308}\u{0436}"),
        ("sr", "\u{0107}up", "c\u{0301}up"),
    ];
    for (language, nfc, nfd) in pairs {
        assert_same_key(language, nfc, nfd);
        let composed = normalize(language, nfc).expect("NFC form normalizes");
        let decomposed = normalize(language, nfd).expect("NFD form normalizes");
        assert_eq!(composed.display(), decomposed.display(), "{language}");
        assert_eq!(decomposed.display(), nfc, "{language}: display is NFC");
    }
}

#[test]
fn surrounding_whitespace_is_trimmed() {
    assert_same_key("en", "  house\t", "house");
    assert_eq!(normalize("en", " House ").unwrap().display(), "House");
}

#[test]
fn case_is_folded_for_languages_with_case() {
    let pairs = [
        ("en", "House", "house"),
        ("en", "HOUSE", "house"),
        ("fr", "\u{00C9}T\u{00C9}", "\u{00E9}t\u{00E9}"),
        ("it", "Citt\u{00C0}", "citt\u{00E0}"),
        ("pt", "A\u{00C7}\u{00C3}O", "a\u{00E7}\u{00E3}o"),
        ("ru", "\u{0414}\u{043E}\u{043C}", "\u{0434}\u{043E}\u{043C}"),
        (
            "sr",
            "\u{041A}\u{0443}\u{045B}\u{0430}",
            "\u{043A}\u{0443}\u{045B}\u{0430}",
        ),
        ("sr", "Ku\u{0107}a", "ku\u{0107}a"),
    ];
    for (language, upper, lower) in pairs {
        assert_same_key(language, upper, lower);
    }
}

#[test]
fn case_folding_keeps_display_form_and_sets_normalized_form() {
    let form = normalize("en", "House").unwrap();
    assert_eq!(form.display(), "House");
    assert_eq!(form.normalized(), "house");
    assert_eq!(form.key(), "house");
}

#[test]
fn distinct_letters_keep_distinct_keys() {
    assert_distinct_key("en", "house", "horse");
    assert_distinct_key("fr", "cote", "c\u{00F4}te");
    assert_distinct_key("ru", "\u{0435}\u{0436}", "\u{0451}\u{0436}");
    assert_distinct_key("zh", "\u{5B66}", "\u{5B78}");
}

#[test]
fn arabic_tashkeel_is_removed_from_the_key_only() {
    let pointed = "\u{0643}\u{064E}\u{062A}\u{064E}\u{0628}\u{064E}";
    let bare = "\u{0643}\u{062A}\u{0628}";
    assert_same_key("ar", pointed, bare);

    let form = normalize("ar", pointed).unwrap();
    assert_eq!(form.display(), pointed);
    assert_eq!(form.normalized(), pointed);
    assert_eq!(form.key(), bare);

    let shadda_tanwin = "\u{0645}\u{064F}\u{062D}\u{064E}\u{0645}\u{0651}\u{064E}\u{062F}\u{064C}";
    assert_same_key("ar", shadda_tanwin, "\u{0645}\u{062D}\u{0645}\u{062F}");
}

#[test]
fn arabic_hamza_letters_stay_distinct_from_bare_alef() {
    assert_distinct_key("ar", "\u{0623}\u{0628}", "\u{0627}\u{0628}");
    assert_distinct_key("ar", "\u{0622}\u{0628}", "\u{0627}\u{0628}");
    assert_same_key("ar", "\u{0627}\u{0654}\u{0628}", "\u{0623}\u{0628}");
}

#[test]
fn hebrew_niqqud_is_removed_from_the_key_only() {
    let shalom = "\u{05E9}\u{05C1}\u{05B8}\u{05DC}\u{05D5}\u{05B9}\u{05DD}";
    assert_same_key("he", shalom, "\u{05E9}\u{05DC}\u{05D5}\u{05DD}");

    let pointed = "\u{05DC}\u{05B6}\u{05D7}\u{05B6}\u{05DD}";
    let bare = "\u{05DC}\u{05D7}\u{05DD}";
    assert_same_key("he", pointed, bare);

    let form = normalize("he", pointed).unwrap();
    assert_eq!(form.display(), pointed);
    assert_eq!(form.normalized(), pointed);
    assert_eq!(form.key(), bare);

    let dagesh = "\u{05D1}\u{05BC}\u{05B7}\u{05D9}\u{05B4}\u{05EA}";
    assert_same_key("he", dagesh, "\u{05D1}\u{05D9}\u{05EA}");
}

#[test]
fn hebrew_maqaf_punctuation_stays_in_the_key() {
    assert_distinct_key("he", "\u{05D1}\u{05BE}\u{05D1}", "\u{05D1}\u{05D1}");
}

#[test]
fn serbian_cyrillic_and_latin_share_a_key() {
    let pairs = [
        ("\u{043A}\u{0443}\u{045B}\u{0430}", "ku\u{0107}a"),
        ("\u{0459}\u{0443}\u{0431}\u{0430}\u{0432}", "ljubav"),
        ("\u{045A}\u{0438}\u{0432}\u{0430}", "njiva"),
        ("\u{045F}\u{0435}\u{043F}", "d\u{017E}ep"),
        ("\u{0452}\u{0430}\u{043A}", "\u{0111}ak"),
        ("\u{0447}\u{0430}\u{0448}\u{0430}", "\u{010D}a\u{0161}a"),
        ("\u{0436}\u{0430}\u{0431}\u{0430}", "\u{017E}aba"),
        ("\u{0408}\u{0435}\u{0445}", "jeh"),
        ("\u{0409}\u{0423}\u{0411}\u{0410}\u{0412}", "LJUBAV"),
        ("\u{0459}\u{0443}\u{0431}\u{0430}\u{0432}", "\u{01C9}ubav"),
        ("\u{045A}\u{0438}\u{0432}\u{0430}", "\u{01CB}iva"),
        ("\u{045F}\u{0435}\u{043F}", "\u{01C4}EP"),
    ];
    for (cyrillic, latin) in pairs {
        assert_same_key("sr", cyrillic, latin);
    }
    assert_same_key("sr-Cyrl", "\u{043A}\u{0443}\u{045B}\u{0430}", "ku\u{0107}a");
    assert_same_key("sr-Latn", "ku\u{0107}a", "\u{043A}\u{0443}\u{045B}\u{0430}");
}

#[test]
fn serbian_transliteration_applies_to_the_key_only() {
    let cyrillic = "\u{041A}\u{0443}\u{045B}\u{0430}";
    let form = normalize("sr", cyrillic).unwrap();
    assert_eq!(form.display(), cyrillic);
    assert_eq!(form.normalized(), "\u{043A}\u{0443}\u{045B}\u{0430}");
    assert_eq!(form.key(), "ku\u{0107}a");
}

#[test]
fn serbian_diacritic_letters_stay_distinct() {
    assert_distinct_key("sr", "\u{043A}\u{0443}\u{045B}\u{0430}", "kuca");
    assert_distinct_key("sr", "\u{0447}\u{0430}\u{0448}\u{0430}", "casa");
}

#[test]
fn transliteration_and_mark_removal_apply_only_to_their_language() {
    assert_distinct_key("ru", "\u{043A}\u{0443}\u{0441}", "kus");
    let arabic = "\u{0643}\u{064E}\u{062A}\u{064E}\u{0628}\u{064E}";
    assert_eq!(key("en", arabic), arabic);
}

#[test]
fn languages_without_case_are_not_folded() {
    for language in ["ar", "he", "zh"] {
        let form = normalize(language, "ABC").unwrap();
        assert_eq!(form.normalized(), "ABC", "{language}");
        assert_eq!(form.key(), "ABC", "{language}");
    }
}

#[test]
fn control_characters_are_rejected() {
    for form in [
        "ho\u{0000}use",
        "ho\nuse",
        "ho\u{0007}use",
        "ho\u{007F}use",
        "ho\u{0085}use",
    ] {
        for language in ["en", "ar", "he", "sr", "zh"] {
            assert_eq!(
                normalize(language, form),
                Err(NormalizationError::ControlCharacter),
                "{language} {form:?}"
            );
        }
    }
}

#[test]
fn trimmed_control_characters_do_not_reject_the_form() {
    assert_eq!(key("en", "\thouse\n"), "house");
}

#[test]
fn hundred_scalars_are_accepted_and_hundred_one_rejected() {
    assert_eq!(MAX_FORM_SCALARS, 100);
    let scalars = [
        ("en", 'a'),
        ("ru", '\u{0434}'),
        ("ar", '\u{0628}'),
        ("he", '\u{05D0}'),
        ("zh", '\u{5B66}'),
    ];
    for (language, scalar) in scalars {
        let hundred: String = std::iter::repeat_n(scalar, 100).collect();
        let hundred_one: String = std::iter::repeat_n(scalar, 101).collect();
        assert!(
            normalize(language, &hundred).is_ok(),
            "{language}: 100 scalars"
        );
        assert_eq!(
            normalize(language, &hundred_one),
            Err(NormalizationError::TooLong),
            "{language}: 101 scalars"
        );
    }
}

#[test]
fn scalar_limit_applies_after_nfc_and_trim() {
    let decomposed: String = std::iter::repeat_n("e\u{0301}", 100).collect();
    assert!(normalize("fr", &decomposed).is_ok());
    let padded = format!("  {}  ", "a".repeat(100));
    assert!(normalize("en", &padded).is_ok());
}

#[test]
fn empty_forms_and_unsupported_languages_are_rejected() {
    assert_eq!(normalize("en", ""), Err(NormalizationError::Empty));
    assert_eq!(normalize("en", "   "), Err(NormalizationError::Empty));
    assert_eq!(normalize("ar", "\u{064E}"), Err(NormalizationError::Empty));
    assert_eq!(normalize("he", "\u{05B8}"), Err(NormalizationError::Empty));
    assert_eq!(
        normalize("de", "Haus"),
        Err(NormalizationError::UnsupportedLanguage)
    );
}

#[test]
fn key_equals_normalized_form_except_in_arabic_hebrew_russian_and_serbian() {
    for language in ["en", "fr", "it", "pt", "zh", "pt-BR"] {
        assert_eq!(key_is_normalized_form(language), Ok(true), "{language}");
    }
    for language in ["ar", "he", "ru", "ru-RU", "sr", "sr-Latn"] {
        assert_eq!(key_is_normalized_form(language), Ok(false), "{language}");
    }
    assert_eq!(
        key_is_normalized_form("de"),
        Err(NormalizationError::UnsupportedLanguage)
    );
}

#[test]
fn lookup_key_of_a_normalized_form_equals_the_key_without_the_length_limit() {
    for (language, form) in [
        ("en", "Straße"),
        ("sr", "Љубав"),
        ("sr", "ǈubav"),
        ("sr", "\u{0436}\u{045D}\u{0432}\u{043E}\u{0442}"),
        (
            "ru",
            "\u{0421}\u{043E}\u{0431}\u{0430}\u{0301}\u{043A}\u{0430}",
        ),
        ("ar", "\u{0643}\u{064E}\u{062A}\u{064E}\u{0628}\u{064E}"),
        (
            "he",
            "\u{05E9}\u{05C1}\u{05B8}\u{05DC}\u{05D5}\u{05B9}\u{05DD}",
        ),
        ("zh", "\u{6C34}"),
    ] {
        let normalized = normalize(language, form).expect("valid form");
        assert_eq!(
            lookup_key(language, normalized.normalized()).as_deref(),
            Ok(normalized.key()),
            "{language} {form}"
        );
    }

    // Case folding can lengthen a valid form beyond the input limit.
    let long =
        normalize("sr", &"\u{0428}\u{00DF}".repeat(MAX_FORM_SCALARS / 2)).expect("valid form");
    assert!(long.normalized().chars().count() > MAX_FORM_SCALARS);
    assert_eq!(
        lookup_key("sr", long.normalized()).as_deref(),
        Ok(long.key())
    );
    assert_eq!(
        lookup_key("de", "x"),
        Err(NormalizationError::UnsupportedLanguage)
    );
}

fn match_key(language: &str, form: &str) -> String {
    normalize(language, form)
        .unwrap_or_else(|error| panic!("{language} {form:?} must normalize: {error}"))
        .match_key()
        .to_owned()
}

#[test]
fn russian_stress_marks_are_removed_from_the_search_key_only() {
    let marked = "\u{0441}\u{043E}\u{0431}\u{0430}\u{0301}\u{043A}\u{0430}";
    let bare = "\u{0441}\u{043E}\u{0431}\u{0430}\u{043A}\u{0430}";
    assert_same_key("ru", marked, bare);

    let form = normalize("ru", marked).unwrap();
    assert_eq!(form.display(), marked);
    assert_eq!(form.normalized(), marked);
    assert_eq!(form.match_key(), marked, "the match key is the rule 1 key");
    assert_eq!(form.key(), bare);

    // Grave stress, and the precomposed `ѝ` (U+045D), lose their mark too.
    assert_same_key("ru", "\u{043E}\u{0300}\u{043D}", "\u{043E}\u{043D}");
    assert_same_key("ru", "\u{045D}", "\u{0438}");
    assert_same_key(
        "ru",
        "\u{0421}\u{041E}\u{0411}\u{0410}\u{0301}\u{041A}\u{0410}",
        bare,
    );

    // Two forms that differ only in stress share a search key, not a match key.
    let zamok_1 = "\u{0437}\u{0430}\u{0301}\u{043C}\u{043E}\u{043A}";
    let zamok_2 = "\u{0437}\u{0430}\u{043C}\u{043E}\u{0301}\u{043A}";
    assert_same_key("ru", zamok_1, zamok_2);
    assert_ne!(match_key("ru", zamok_1), match_key("ru", zamok_2));
}

#[test]
fn serbian_stress_and_tone_marks_are_removed_from_the_search_key_only() {
    let pairs = [
        // Precomposed `ѝ` (U+045D) and `ā` (U+0101).
        (
            "\u{0436}\u{045D}\u{0432}\u{043E}\u{0442}",
            "\u{0436}\u{0438}\u{0432}\u{043E}\u{0442}",
        ),
        ("\u{0436}\u{045D}\u{0432}\u{043E}\u{0442}", "\u{017E}ivot"),
        ("\u{017E}\u{00EC}vot", "\u{017E}ivot"),
        ("gr\u{0101}d", "grad"),
        ("\u{0433}\u{0440}\u{0430}\u{0304}\u{0434}", "grad"),
        // Acute, grave, macron, double grave and inverted breve on vowels.
        ("v\u{00F3}da", "voda"),
        ("p\u{0203}s", "pas"),
        ("p\u{0201}s", "pas"),
        ("p\u{00E1}s", "pas"),
        // Syllabic `r` in both scripts.
        ("\u{0441}\u{0440}\u{030F}\u{0446}\u{0435}", "srce"),
        ("sr\u{0311}ce", "srce"),
    ];
    for (marked, bare) in pairs {
        assert_same_key("sr", marked, bare);
    }

    let marked = "\u{0416}\u{045D}\u{0432}\u{043E}\u{0442}";
    let form = normalize("sr", marked).unwrap();
    assert_eq!(form.display(), marked);
    assert_eq!(
        form.normalized(),
        "\u{0436}\u{045D}\u{0432}\u{043E}\u{0442}"
    );
    assert_eq!(
        form.match_key(),
        "\u{017E}\u{045D}vot",
        "the match key is the rule 1 key"
    );
    assert_eq!(form.key(), "\u{017E}ivot");
}

#[test]
fn letters_with_marks_stay_distinct_from_their_bases() {
    for (letter, base) in [("\u{0439}", "\u{0438}"), ("\u{0451}", "\u{0435}")] {
        assert_distinct_key("ru", letter, base);
        assert_eq!(key("ru", letter), letter);
    }
    for (letter, base) in [
        ("\u{010D}", "c"),
        ("\u{0107}", "c"),
        ("\u{0161}", "s"),
        ("\u{017E}", "z"),
        ("\u{0111}", "d"),
    ] {
        assert_distinct_key("sr", letter, base);
        assert_eq!(key("sr", letter), letter);
    }
    for (cyrillic, latin) in [
        ("\u{0447}", "\u{010D}"),
        ("\u{045B}", "\u{0107}"),
        ("\u{0448}", "\u{0161}"),
        ("\u{0436}", "\u{017E}"),
        ("\u{0452}", "\u{0111}"),
    ] {
        assert_eq!(key("sr", cyrillic), latin);
    }
    // Marks on a consonant other than `r` stay in Serbian.
    assert_distinct_key("sr", "n\u{0304}", "n");
    // A foreign Cyrillic letter with a kept mark is not transliterated.
    assert_eq!(key("sr", "\u{0451}"), "\u{0451}");
    assert_eq!(key("sr", "\u{0451}"), match_key("sr", "\u{0451}"));
}

#[test]
fn search_key_and_match_key_equal_rule_1_in_other_languages() {
    let cases = [
        ("en", "Caf\u{00E9}", "caf\u{00E9}"),
        ("en", "Stra\u{00DF}e", "strasse"),
        ("fr", "\u{00C9}t\u{00E9}", "\u{00E9}t\u{00E9}"),
        ("fr", "o\u{0300}", "\u{00F2}"),
        ("it", "Citt\u{00E0}", "citt\u{00E0}"),
        ("pt", "A\u{00C7}\u{00C3}O", "a\u{00E7}\u{00E3}o"),
        ("pt", "p\u{0101}", "p\u{0101}"),
        (
            "ar",
            "\u{0643}\u{064E}\u{062A}\u{064E}\u{0628}\u{064E}",
            "\u{0643}\u{062A}\u{0628}",
        ),
        ("ar", "\u{0623}\u{0628}", "\u{0623}\u{0628}"),
        (
            "he",
            "\u{05DC}\u{05B6}\u{05D7}\u{05B6}\u{05DD}",
            "\u{05DC}\u{05D7}\u{05DD}",
        ),
        ("zh", "\u{5B66}", "\u{5B66}"),
        ("zh", "a\u{0301}", "\u{00E1}"),
    ];
    for (language, form, rule_1_key) in cases {
        let normalized = normalize(language, form).expect("valid form");
        assert_eq!(normalized.match_key(), rule_1_key, "{language} {form:?}");
        assert_eq!(normalized.key(), rule_1_key, "{language} {form:?}");
    }
}

#[test]
fn a_form_of_stress_marks_alone_has_no_search_key() {
    assert_eq!(normalize("ru", "\u{0301}"), Err(NormalizationError::Empty));
    assert!(
        normalize("sr", "\u{0301}").is_ok(),
        "no vowel carries the mark"
    );
}
