//! Feature 028 structural notes (T002, FR-002, FM-002, data-model.md, Structural note).
//!
//! A meaning is a note only when it has no translation, its gloss is the gloss of a
//! link of the form and the whole gloss is the fixed wording for the link's kind and
//! word. Every relation in both letter cases, every tail, every row of the example
//! table, a wrong word, text after an allowed tail and a translated note are checked.
//! Feature 027 (T021, FR-011) adds the spelling template for a link to a full word.

use knowledge::application::form_note::is_structural_note;
use knowledge::application::ports::{FormLink, FormLinkKind};
use knowledge::domain::sense::Gloss;

const INFLECTIONS: &[&str] = &[
    "plural",
    "singular",
    "past",
    "simple past",
    "past participle",
    "simple past and past participle",
    "present participle",
    "gerund",
    "present participle and gerund",
    "third-person singular simple present indicative",
    "second-person singular simple present indicative",
    "second-person singular simple past indicative",
    "comparative form",
    "superlative form",
];

const ALTERNATIVES: &[&str] = &[
    "alternative form",
    "alternative spelling",
    "abbreviation",
    "initialism",
    "acronym",
    "clipping",
    "ellipsis",
];

fn gloss(text: &str) -> Gloss {
    Gloss::parse(text).expect("valid gloss")
}

fn link(kind: FormLinkKind, word: &str, text: &str) -> FormLink {
    FormLink {
        kind,
        word: word.to_owned(),
        gloss: gloss(text),
    }
}

/// Whether an untranslated meaning with `text` is a note of a form whose only link
/// has the same gloss.
fn note(kind: FormLinkKind, word: &str, text: &str) -> bool {
    is_structural_note(&gloss(text), false, &[link(kind, word, text)])
}

fn capitalized(relation: &str) -> String {
    let mut chars = relation.chars();
    let first = chars.next().expect("relation");
    first.to_uppercase().chain(chars).collect()
}

#[test]
fn every_relation_of_its_kind_is_a_note_in_both_letter_cases() {
    for (kind, relations) in [
        (FormLinkKind::Inflection, INFLECTIONS),
        (FormLinkKind::Alternative, ALTERNATIVES),
    ] {
        for relation in relations {
            for written in [relation.to_string(), capitalized(relation)] {
                let text = format!("{written} of word");
                assert!(note(kind, "word", &text), "{text} ({kind:?})");
            }
        }
    }
}

#[test]
fn a_relation_of_the_other_kind_or_in_other_letters_is_an_own_meaning() {
    for relation in INFLECTIONS {
        let text = format!("{relation} of word");
        assert!(!note(FormLinkKind::Alternative, "word", &text), "{text}");
    }
    for relation in ALTERNATIVES {
        let text = format!("{relation} of word");
        assert!(!note(FormLinkKind::Inflection, "word", &text), "{text}");
    }
    assert!(!note(FormLinkKind::Inflection, "word", "PLURAL of word"));
    assert!(!note(FormLinkKind::Inflection, "word", "Plural Of word"));
    assert!(!note(FormLinkKind::Inflection, "word", "plural  of word"));
}

#[test]
fn every_tail_with_and_without_a_full_stop_is_a_note() {
    let tails = ["", " (“a sense”)", ": more word", ": most word"];
    for tail in tails {
        for stop in ["", "."] {
            let text = format!("comparative form of word{tail}{stop}");
            assert!(note(FormLinkKind::Inflection, "word", &text), "{text}");
            let text = format!("Alternative form of word{tail}{stop}");
            assert!(note(FormLinkKind::Alternative, "word", &text), "{text}");
        }
    }
}

#[test]
fn rows_of_the_example_table() {
    let inflection = FormLinkKind::Inflection;
    let alternative = FormLinkKind::Alternative;
    assert!(note(inflection, "colour", "plural of colour"));
    assert!(note(
        alternative,
        "conn",
        "Alternative form of conn (“direct a ship”)."
    ));
    assert!(!note(
        alternative,
        "Toronto",
        "Abbreviation of Toronto: the largest city in Ontario"
    ));
    assert!(!note(
        inflection,
        "new",
        "comparative form of new: more new, more recent."
    ));
    assert!(!note(alternative, "Alejandra", "Diminutive of Alejandra"));
    assert!(!note(inflection, "Alejandra", "Diminutive of Alejandra"));

    let those = gloss("plural of that");
    let links = [link(inflection, "that", "plural of that")];
    assert!(is_structural_note(&those, false, &links));
    assert!(!is_structural_note(&those, true, &links));

    let standard = gloss("Commonwealth and Ireland standard spelling of color.");
    assert!(!is_structural_note(&standard, false, &[]));
    // 027 FR-011: the spelling template with the word of the link is a note.
    assert!(note(
        alternative,
        "color",
        "Commonwealth and Ireland standard spelling of color."
    ));
}

#[test]
fn a_wrong_word_is_an_own_meaning() {
    let inflection = FormLinkKind::Inflection;
    assert!(!note(inflection, "color", "plural of colour"));
    assert!(!note(inflection, "colour", "plural of colours"));
    assert!(!note(inflection, "colour", "plural of Colour"));
    assert!(!note(
        inflection,
        "new",
        "comparative form of new: more newer"
    ));
    assert!(!note(
        inflection,
        "new",
        "comparative form of new: more old."
    ));
}

#[test]
fn text_after_an_allowed_tail_is_an_own_meaning() {
    let alternative = FormLinkKind::Alternative;
    let texts = [
        "Alternative form of conn (“direct a ship”). Also a name.",
        "Alternative form of conn (“direct a ship”) or a boat",
        "Alternative form of conn (“a”) (“b”)",
        "Alternative form of conn (“”)",
        "Alternative form of conn..",
        "Alternative form of conn: more conn, more recent",
        "Alternative form of conn: most conn.!",
        "Alternative form of conn, a boat",
        "the alternative form of conn",
    ];
    for text in texts {
        assert!(!note(alternative, "conn", text), "{text}");
    }
}

#[test]
fn the_gloss_must_equal_the_gloss_of_a_link() {
    let meaning = gloss("plural of colour");
    let other = [link(
        FormLinkKind::Inflection,
        "colour",
        "plural of colour.",
    )];
    assert!(!is_structural_note(&meaning, false, &other));

    let links = [
        link(FormLinkKind::Alternative, "color", "plural of colour"),
        link(FormLinkKind::Inflection, "colour", "plural of colour"),
    ];
    assert!(is_structural_note(&meaning, false, &links));
    assert!(!is_structural_note(&meaning, true, &links));
}

#[test]
fn the_spelling_template_with_the_word_of_an_alternative_link_is_a_note() {
    let alternative = FormLinkKind::Alternative;
    let texts = [
        "British spelling of color",
        "British spelling of color.",
        "Commonwealth standard spelling of color (“a hue”)",
        "Commonwealth standard spelling of color (“a hue”).",
        "Standard spelling of color.",
    ];
    for text in texts {
        assert!(note(alternative, "color", text), "{text}");
    }
    assert!(note(
        alternative,
        "vaporize",
        "Oxford British English standard form of vaporize."
    ));
}

#[test]
fn a_spelling_definition_that_goes_on_or_names_another_word_is_an_own_meaning() {
    let alternative = FormLinkKind::Alternative;
    let texts = [
        "British spelling of color; a hue.",
        "British spelling of color, a hue",
        "British spelling of color (“a hue”). Also a name.",
        "British spelling of color (“a hue”) or a tint",
        "British spelling of colors.",
        "British spelling of Color.",
        "Dated spelling of color.",
    ];
    for text in texts {
        assert!(!note(alternative, "color", text), "{text}");
    }
}

#[test]
fn the_spelling_template_needs_an_alternative_link_and_no_translation() {
    let text = "British spelling of color.";
    assert!(!note(FormLinkKind::Inflection, "color", text));
    assert!(!is_structural_note(&gloss(text), false, &[]));
    let links = [link(FormLinkKind::Alternative, "color", text)];
    assert!(is_structural_note(&gloss(text), false, &links));
    assert!(!is_structural_note(&gloss(text), true, &links));
}
