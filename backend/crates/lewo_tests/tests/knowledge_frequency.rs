//! Frequency queue rules of feature 020 (T018, FR-012, FR-013, AC-US3-002, DM-004).
//!
//! Lemma values are sums of linear frequencies, folding needs one base that is
//! a unit and not folded itself, and unknown values come last.

use std::collections::BTreeMap;

use knowledge::domain::frequency::{Placement, QueueUnit, SenseRole, UnitFacts, Zipf, build_queue};

fn zipf(hundredths: u16) -> Zipf {
    Zipf::from_hundredths(hundredths).expect("test Zipf value must be in range")
}

fn inflection_of(base: &str) -> SenseRole {
    SenseRole::InflectionOf(base.to_owned())
}

fn facts(form_zipf: Option<u16>, senses: Vec<SenseRole>) -> UnitFacts {
    UnitFacts {
        form_zipf: form_zipf.map(zipf),
        senses,
    }
}

fn queue(units: Vec<(&str, UnitFacts)>) -> BTreeMap<String, QueueUnit> {
    let input: BTreeMap<String, UnitFacts> = units
        .into_iter()
        .map(|(key, facts)| (key.to_owned(), facts))
        .collect();
    build_queue(&input)
        .into_iter()
        .map(|unit| (unit.key.clone(), unit))
        .collect()
}

fn folded_into(lemma: &str) -> Placement {
    Placement::FoldedInto(lemma.to_owned())
}

#[test]
fn zipf_values_round_trip_through_linear_frequency() {
    for hundredths in 1..=900 {
        let value = zipf(hundredths);
        assert_eq!(Zipf::from_linear(value.linear()), Some(value), "{value}");
    }
    assert_eq!(Zipf::from_hundredths(0), None);
    assert_eq!(Zipf::from_hundredths(901), None);
    assert_eq!(Zipf::from_linear(0.0), None, "unknown is never zero");
    assert_eq!(zipf(530).to_string(), "5.30");
    assert_eq!(zipf(7).to_string(), "0.07");
}

#[test]
fn two_forms_of_zipf_5_give_5_30() {
    let units = queue(vec![
        ("run", facts(Some(500), vec![SenseRole::OwnMeaning])),
        ("runs", facts(Some(500), vec![inflection_of("run")])),
    ]);

    assert_eq!(units["runs"].placement, folded_into("run"));
    assert_eq!(units["runs"].lemma_zipf, None);
    assert_eq!(units["run"].form_zipf, Some(zipf(500)));
    assert_eq!(
        units["run"].lemma_zipf,
        Some(zipf(530)),
        "Zipf values are not added"
    );
    assert_eq!(units["run"].placement, Placement::Position(1));
}

#[test]
fn lemma_absent_from_wordfreq_gets_the_sum_of_its_forms() {
    let units = queue(vec![
        ("goed", facts(None, vec![SenseRole::OwnMeaning])),
        ("goeds", facts(Some(300), vec![inflection_of("goed")])),
        ("goeding", facts(Some(300), vec![inflection_of("goed")])),
    ]);

    assert_eq!(units["goed"].form_zipf, None);
    assert_eq!(units["goed"].lemma_zipf, Some(zipf(330)));
    assert_eq!(units["goeds"].placement, folded_into("goed"));
    assert_eq!(units["goeding"].placement, folded_into("goed"));
}

#[test]
fn form_with_two_bases_or_its_own_meaning_stays_a_unit() {
    let units = queue(vec![
        (
            "left",
            facts(
                Some(520),
                vec![inflection_of("leave"), SenseRole::OwnMeaning],
            ),
        ),
        ("leave", facts(Some(510), vec![SenseRole::OwnMeaning])),
        (
            "saw",
            facts(Some(480), vec![inflection_of("see"), SenseRole::OwnMeaning]),
        ),
        ("see", facts(Some(600), vec![SenseRole::OwnMeaning])),
        (
            "ground",
            facts(
                Some(500),
                vec![inflection_of("grind"), inflection_of("ground-base")],
            ),
        ),
        ("grind", facts(Some(350), vec![SenseRole::OwnMeaning])),
        ("ground-base", facts(Some(100), vec![SenseRole::OwnMeaning])),
        (
            "orphan",
            facts(Some(200), vec![inflection_of("not-a-unit")]),
        ),
    ]);

    for (key, own) in [
        ("left", 520),
        ("saw", 480),
        ("ground", 500),
        ("orphan", 200),
    ] {
        assert!(
            matches!(units[key].placement, Placement::Position(_)),
            "{key} must stay a unit: {:?}",
            units[key].placement
        );
        assert_eq!(units[key].lemma_zipf, Some(zipf(own)), "{key}");
    }
    assert_eq!(
        units["see"].lemma_zipf,
        Some(zipf(600)),
        "saw adds nothing to see"
    );
    assert_eq!(units["leave"].lemma_zipf, Some(zipf(510)));
}

#[test]
fn form_whose_base_is_folded_stays_a_unit() {
    let units = queue(vec![
        ("walk", facts(Some(500), vec![SenseRole::OwnMeaning])),
        ("walked", facts(Some(500), vec![inflection_of("walk")])),
        ("walkeds", facts(Some(100), vec![inflection_of("walked")])),
    ]);

    assert_eq!(units["walked"].placement, folded_into("walk"));
    assert!(matches!(units["walkeds"].placement, Placement::Position(_)));
    assert_eq!(units["walkeds"].lemma_zipf, Some(zipf(100)));
    assert_eq!(units["walk"].lemma_zipf, Some(zipf(530)));
}

#[test]
fn order_is_lemma_value_descending_then_key_bytes_with_unknown_last() {
    let input: BTreeMap<String, UnitFacts> = [
        ("zebra", facts(None, vec![SenseRole::OwnMeaning])),
        ("apple", facts(None, vec![])),
        ("beta", facts(Some(400), vec![])),
        ("alpha", facts(Some(400), vec![])),
        ("Zulu", facts(Some(400), vec![])),
        ("the", facts(Some(770), vec![])),
        ("runs", facts(None, vec![inflection_of("zebra")])),
    ]
    .into_iter()
    .map(|(key, facts)| (key.to_owned(), facts))
    .collect();

    let built = build_queue(&input);
    let order: Vec<(&str, &Placement)> = built
        .iter()
        .map(|unit| (unit.key.as_str(), &unit.placement))
        .collect();

    assert_eq!(
        order,
        [
            ("the", &Placement::Position(1)),
            ("Zulu", &Placement::Position(2)),
            ("alpha", &Placement::Position(3)),
            ("beta", &Placement::Position(4)),
            ("apple", &Placement::Position(5)),
            ("zebra", &Placement::Position(6)),
            ("runs", &folded_into("zebra")),
        ]
    );
    assert_eq!(built[4].lemma_zipf, None, "unknown is absent, not zero");
    assert_eq!(
        built[5].lemma_zipf, None,
        "a folded form without value adds nothing"
    );
}
