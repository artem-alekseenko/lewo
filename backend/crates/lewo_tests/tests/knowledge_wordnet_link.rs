//! Rule `wordnet-link/1` and the linked prefix of feature 020 (T022, FR-014, research.md R5).
//!
//! Only a clear mutual match links; one meaning on each side, a better
//! untranslated meaning, a tie and a close second leave the sense unresolved
//! for the meaning in question. The prefix stops at an unlinked sense or a tie.

use knowledge::application::wordnet_link::{
    DictionaryMeaning, LINK_RULE, WordnetSense, link_senses, linked_prefix,
};
use knowledge::domain::lexeme::LexicalCategory;

fn noun_sense(gloss: &str) -> WordnetSense<'_> {
    WordnetSense {
        pos: "n",
        gloss,
        tag_count: None,
    }
}

fn noun(gloss: &str) -> DictionaryMeaning<'_> {
    DictionaryMeaning {
        category: LexicalCategory::Noun,
        gloss,
    }
}

fn counted(pos: &'static str, tag_count: Option<u32>) -> WordnetSense<'static> {
    WordnetSense {
        pos,
        gloss: "",
        tag_count,
    }
}

const DOG: &str = "a domesticated carnivorous mammal; \"the dog barked all night\"";

#[test]
fn rule_version_is_recorded_as_wordnet_link_1() {
    assert_eq!(LINK_RULE, "wordnet-link/1");
}

#[test]
fn a_clear_match_links() {
    let senses = [
        noun_sense(DOG),
        noun_sense("someone who is morally reprehensible; \"you dirty dog\""),
    ];
    let meanings = [
        noun("domesticated carnivorous mammal kept as a pet"),
        noun("a person regarded as unpleasant"),
    ];

    assert_eq!(link_senses(&senses, &meanings), vec![Some(0), None]);
}

#[test]
fn one_sense_on_each_side_is_not_a_reason_to_link() {
    let senses = [noun_sense(DOG)];
    let meanings = [noun("a loyal mammal companion")];

    assert_eq!(link_senses(&senses, &meanings), vec![None]);
}

#[test]
fn a_better_untranslated_meaning_leaves_the_translated_one_unresolved() {
    let senses = [noun_sense(DOG)];
    let translated = noun("a domesticated mammal of farms");
    let untranslated = noun("a domesticated carnivorous mammal");

    assert_eq!(link_senses(&senses, &[translated]), vec![Some(0)]);
    assert_eq!(
        link_senses(&senses, &[translated, untranslated]),
        vec![Some(1)],
        "the sense goes to the untranslated meaning, never to the translated one"
    );
}

#[test]
fn a_tie_stays_unresolved() {
    let between_meanings = link_senses(
        &[noun_sense(DOG)],
        &[
            noun("domesticated carnivorous pet"),
            noun("domesticated carnivorous beast"),
        ],
    );
    assert_eq!(between_meanings, vec![None]);

    let between_senses = link_senses(
        &[
            noun_sense("a domesticated carnivorous mammal"),
            noun_sense("carnivorous domesticated mammal"),
        ],
        &[noun("domesticated carnivorous mammal")],
    );
    assert_eq!(between_senses, vec![None, None]);
}

#[test]
fn a_close_second_stays_unresolved() {
    let meanings = [
        noun("domesticated carnivorous mammal kept"),
        noun("domesticated carnivorous pet"),
    ];

    assert_eq!(link_senses(&[noun_sense(DOG)], &meanings), vec![None]);
}

#[test]
fn meanings_of_another_part_of_speech_are_not_compared() {
    let meanings = [
        DictionaryMeaning {
            category: LexicalCategory::Verb,
            gloss: "a domesticated carnivorous mammal",
        },
        noun("domesticated carnivorous mammal kept"),
    ];

    assert_eq!(link_senses(&[noun_sense(DOG)], &meanings), vec![Some(1)]);
}

#[test]
fn the_prefix_stops_at_an_unlinked_sense() {
    let senses = [
        counted("n", Some(10)),
        counted("n", Some(5)),
        counted("n", Some(2)),
        counted("n", Some(1)),
    ];
    let links = [Some(0), Some(1), None, Some(2)];

    assert_eq!(linked_prefix(&senses, &links), vec![0, 1]);
}

#[test]
fn an_unlinked_top_sense_gives_no_prefix() {
    let senses = [counted("n", Some(3)), counted("n", Some(9))];

    assert!(linked_prefix(&senses, &[Some(0), None]).is_empty());
}

#[test]
fn the_prefix_stops_at_a_tie() {
    let top_tie = [
        counted("n", Some(5)),
        counted("v", Some(5)),
        counted("n", Some(1)),
    ];
    assert!(linked_prefix(&top_tie, &[Some(0), Some(1), Some(2)]).is_empty());

    let later_tie = [
        counted("n", Some(9)),
        counted("n", Some(4)),
        counted("n", Some(4)),
    ];
    assert_eq!(
        linked_prefix(&later_tie, &[Some(0), Some(1), Some(2)]),
        vec![0]
    );
}

#[test]
fn the_prefix_runs_over_all_parts_of_speech_and_skips_uncounted_senses() {
    let senses = [
        counted("n", Some(3)),
        counted("v", Some(7)),
        counted("n", None),
    ];

    assert_eq!(
        linked_prefix(&senses, &[Some(0), Some(1), Some(2)]),
        vec![1, 0]
    );
}
