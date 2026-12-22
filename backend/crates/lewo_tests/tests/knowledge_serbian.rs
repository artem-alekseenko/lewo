//! Serbian rules of feature 020 (T010, data-model.md "Serbian rules", FR-007, FR-008).
//!
//! Ekavian counterparts are computed on the rule 2 search key in Latin letters, so the
//! case-table forms are first normalized with `lexeme-normalization/2`. The derived Latin
//! display form follows `sr-cyrl-latn/1`.

use knowledge::domain::normalization::normalize;
use knowledge::domain::serbian::{SERBIAN_DERIVATION_RULE, derive_latin, ekavian_counterparts};

fn search_key(form: &str) -> String {
    normalize("sr", form)
        .unwrap_or_else(|error| panic!("{form:?} must normalize: {error}"))
        .key()
        .to_owned()
}

fn counterparts_of(form: &str) -> Vec<String> {
    ekavian_counterparts(&search_key(form))
}

#[test]
fn rule_identifier_is_versioned() {
    assert_eq!(SERBIAN_DERIVATION_RULE, "sr-cyrl-latn/1");
}

#[test]
fn ijekavian_forms_have_their_ekavian_counterpart() {
    for (ijekavian, ekavian) in [
        ("mlijeko", "mleko"),
        ("mlijéko", "mléko"),
        ("млијеко", "млеко"),
        ("ljekar", "lekar"),
        ("vaseljena", "vaselena"),
        ("tijelo", "telo"),
    ] {
        assert!(
            counterparts_of(ijekavian).contains(&search_key(ekavian)),
            "{ijekavian:?} must have the counterpart {ekavian:?}: {:?}",
            counterparts_of(ijekavian)
        );
    }
}

#[test]
fn ekavian_forms_have_no_counterpart() {
    for form in [
        "mleko", "mléko", "lekar", "vaselena", "hleb", "voda", "вода",
    ] {
        assert_eq!(counterparts_of(form), Vec::<String>::new(), "{form:?}");
    }
}

#[test]
fn ordinary_words_with_je_only_yield_candidates() {
    // `polje` and similar words stay unless a candidate is listed for the same meaning.
    assert_eq!(counterparts_of("polje"), ["pole"]);
    assert_eq!(counterparts_of("jezik"), ["ezik"]);
    assert_eq!(counterparts_of("putovanje"), ["putovane"]);
    assert_eq!(counterparts_of("prijem"), ["prem"]);
}

#[test]
fn one_or_all_occurrences_are_replaced() {
    assert_eq!(ekavian_counterparts("bijelje"), ["bele", "belje", "bijele"]);
    assert_eq!(ekavian_counterparts("ije"), ["e"]);
    assert_eq!(ekavian_counterparts(""), Vec::<String>::new());
}

#[test]
fn case_table_derivations() {
    for (cyrillic, latin) in [
        ("Љубав", "Ljubav"),
        ("ЉУБАВ", "LJUBAV"),
        ("Њ", "Nj"),
        ("ЊЕ", "NJE"),
        ("АЏ", "ADŽ"),
        ("Џак", "Džak"),
        ("љубав", "ljubav"),
        ("жѝвот", "žìvot"),
        ("млеко", "mleko"),
        ("ђак ћуп чаша шума", "đak ćup čaša šuma"),
    ] {
        assert_eq!(
            derive_latin(cyrillic).as_deref(),
            Some(latin),
            "{cyrillic:?}"
        );
    }
}

#[test]
fn marks_stay_on_the_vowel_and_r() {
    assert_eq!(derive_latin("ме\u{0301}ко").as_deref(), Some("méko"));
    assert_eq!(derive_latin("р\u{030F}т").as_deref(), Some("\u{0211}t"));
    assert_eq!(derive_latin("ру\u{0304}ка").as_deref(), Some("rūka"));
}

#[test]
fn digits_spaces_and_punctuation_pass_unchanged() {
    assert_eq!(
        derive_latin("Њујорк, 2. део!").as_deref(),
        Some("Njujork, 2. deo!")
    );
    assert_eq!(derive_latin("Љ-ЉУБАВ").as_deref(), Some("Lj-LJUBAV"));
}

#[test]
fn mixed_scripts_have_no_derived_form() {
    for form in ["вoда", "voda", "Ljубав", "mléko", "ǉубав"] {
        assert_eq!(derive_latin(form), None, "{form:?}");
    }
}

#[test]
fn foreign_letters_have_no_derived_form() {
    for form in [
        "йогурт",
        "ёж",
        "мыло",
        "яблоко",
        "ѓаво",
        "ќерка",
        "ѕид",
        "їжак",
        "щука",
        "ъгъл",
    ] {
        assert_eq!(derive_latin(form), None, "{form:?}");
    }
}

#[test]
fn forms_without_a_cyrillic_letter_or_with_a_stray_mark_have_no_derived_form() {
    for form in ["", "123", "?!", "\u{0301}а"] {
        assert_eq!(derive_latin(form), None, "{form:?}");
    }
}
