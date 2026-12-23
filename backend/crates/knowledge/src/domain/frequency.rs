//! Word frequency queue rules of feature 020 (FR-012, FR-013, DM-004, research.md R4).
//!
//! - [`Zipf`]: a Zipf value in hundredths, 0.01 to 9.00, with its linear conversion;
//! - [`build_queue`]: folds forms into their lemma (FR-012), sums linear
//!   frequencies into lemma values and orders the units (FR-013).
//!
//! Unknown frequency is `None`, never zero (DM-004). Zipf values are never added
//! to each other: lemma values are sums of linear frequencies (AC-US3-002).

use std::collections::BTreeMap;
use std::fmt;

/// A Zipf value (log10 of occurrences per billion words) in hundredths,
/// 0.01 to 9.00, as stored in `numeric(4,2)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Zipf(u16);

impl Zipf {
    /// Highest value, 9.00.
    pub const MAX: Self = Self(900);

    /// Value of `hundredths / 100`, or `None` outside 1 to 900.
    #[must_use]
    pub const fn from_hundredths(hundredths: u16) -> Option<Self> {
        if hundredths >= 1 && hundredths <= Self::MAX.0 {
            Some(Self(hundredths))
        } else {
            None
        }
    }

    /// The value in hundredths.
    #[must_use]
    pub const fn hundredths(self) -> u16 {
        self.0
    }

    /// Linear frequency `10^zipf`, occurrences per billion words.
    #[must_use]
    pub fn linear(self) -> f64 {
        10f64.powf(f64::from(self.0) / 100.0)
    }

    /// Zipf value of a linear frequency, rounded to hundredths.
    ///
    /// Returns `None` for a value that is not finite or rounds below 0.01.
    /// Values above 9.00 become 9.00: Wordfreq frequencies of one language
    /// sum to at most a billion per billion words.
    #[must_use]
    pub fn from_linear(linear: f64) -> Option<Self> {
        if !linear.is_finite() || linear <= 0.0 {
            return None;
        }
        let hundredths = (linear.log10() * 100.0).round();
        if hundredths < 1.0 {
            return None;
        }
        if hundredths >= f64::from(Self::MAX.0) {
            return Some(Self::MAX);
        }
        // In 1..900 after the checks above, so the conversion is exact.
        Some(Self(hundredths as u16))
    }
}

impl fmt::Display for Zipf {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{:02}", self.0 / 100, self.0 % 100)
    }
}

/// What one dictionary sense of a form is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SenseRole {
    /// An inflection of the base word with this English search key.
    InflectionOf(String),
    /// A meaning of its own.
    OwnMeaning,
}

/// Facts about one queue unit (an English search key) before folding.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UnitFacts {
    /// Wordfreq value of the key, `None` when Wordfreq does not list it.
    pub form_zipf: Option<Zipf>,
    /// Roles of the key's dictionary senses; empty when it has none.
    pub senses: Vec<SenseRole>,
}

/// Where a unit stands in the queue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Placement {
    /// Its 1-based place in the order of FR-013.
    Position(u32),
    /// The search key of the lemma it is folded into.
    FoldedInto(String),
}

/// One unit of a built queue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueUnit {
    pub key: String,
    pub form_zipf: Option<Zipf>,
    /// Calculated lemma value; `None` for a folded unit and for a unit
    /// without any known value.
    pub lemma_zipf: Option<Zipf>,
    pub placement: Placement,
}

/// Builds the queue from all units, keyed by English search key.
///
/// A form folds into a lemma only when it has senses, all of them are
/// inflections of one and the same base key, that base is another unit and
/// the base is not folded itself (FR-012). Units whose bases form a cycle
/// stay units. A lemma value is the sum of the linear frequencies of the
/// lemma, if listed, and of its folded forms, if listed.
///
/// The result lists positioned units in order of lemma value descending, then
/// key in byte order, units without a value last (FR-013), followed by the
/// folded units in key byte order.
///
/// Takes the units by value and moves each key into its unit (024 FR-003).
#[must_use]
pub fn build_queue(units: BTreeMap<String, UnitFacts>) -> Vec<QueueUnit> {
    // Per unit in key order: the lemma it folds into, or its lemma value.
    let outcomes: Vec<Outcome> = {
        let candidates: BTreeMap<&str, &str> = units
            .iter()
            .filter_map(|(key, facts)| {
                single_base(&facts.senses)
                    .filter(|base| *base != key.as_str() && units.contains_key(*base))
                    .map(|base| (key.as_str(), base))
            })
            .collect();
        let folded = resolve_folding(&candidates);

        let mut linear_sums: BTreeMap<&str, Option<f64>> = BTreeMap::new();
        for (key, facts) in &units {
            let lemma = folded.get(key.as_str()).copied().unwrap_or(key.as_str());
            let sum = linear_sums.entry(lemma).or_default();
            if let Some(zipf) = facts.form_zipf {
                *sum = Some(sum.unwrap_or(0.0) + zipf.linear());
            }
        }

        units
            .keys()
            .map(|key| match folded.get(key.as_str()) {
                Some(lemma) => Outcome::Folded((*lemma).to_owned()),
                None => Outcome::Positioned(
                    linear_sums
                        .get(key.as_str())
                        .copied()
                        .flatten()
                        .and_then(Zipf::from_linear),
                ),
            })
            .collect()
    };

    let mut positioned: Vec<QueueUnit> = Vec::new();
    let mut folded_units: Vec<QueueUnit> = Vec::new();
    for ((key, facts), outcome) in units.into_iter().zip(outcomes) {
        match outcome {
            Outcome::Folded(lemma) => folded_units.push(QueueUnit {
                key,
                form_zipf: facts.form_zipf,
                lemma_zipf: None,
                placement: Placement::FoldedInto(lemma),
            }),
            Outcome::Positioned(lemma_zipf) => positioned.push(QueueUnit {
                key,
                form_zipf: facts.form_zipf,
                lemma_zipf,
                placement: Placement::Position(0),
            }),
        }
    }

    // `None` sorts before `Some`, so the reversed comparison puts unknown last.
    positioned.sort_by(|a, b| {
        b.lemma_zipf
            .cmp(&a.lemma_zipf)
            .then_with(|| a.key.as_bytes().cmp(b.key.as_bytes()))
    });
    for (unit, position) in positioned.iter_mut().zip(1u32..) {
        unit.placement = Placement::Position(position);
    }
    positioned.extend(folded_units);
    positioned
}

/// What [`build_queue`] decided for one unit before moving its key.
enum Outcome {
    /// Folded into the lemma with this search key.
    Folded(String),
    /// Positioned, with its calculated lemma value.
    Positioned(Option<Zipf>),
}

/// The one base key named by every sense, or `None`.
fn single_base(senses: &[SenseRole]) -> Option<&str> {
    let mut base: Option<&str> = None;
    for sense in senses {
        match sense {
            SenseRole::OwnMeaning => return None,
            SenseRole::InflectionOf(key) => match base {
                Some(seen) if seen != key.as_str() => return None,
                _ => base = Some(key.as_str()),
            },
        }
    }
    base
}

/// Folded forms and their lemma, given each form's candidate base.
///
/// A form folds when its base is not folded. Walking each chain from its end:
/// a base without a candidate stays, a form whose base stays folds, a form
/// whose base folds stays. Members of a cycle stay.
fn resolve_folding<'a>(candidates: &BTreeMap<&'a str, &'a str>) -> BTreeMap<&'a str, &'a str> {
    let mut is_folded: BTreeMap<&str, bool> = BTreeMap::new();
    for &start in candidates.keys() {
        let mut path: Vec<&str> = Vec::new();
        let mut current = start;
        let mut next_folded = loop {
            if let Some(&known) = is_folded.get(current) {
                break known;
            }
            if let Some(cycle_start) = path.iter().position(|key| *key == current) {
                for key in path.drain(cycle_start..) {
                    is_folded.insert(key, false);
                }
                break false;
            }
            match candidates.get(current) {
                None => {
                    is_folded.insert(current, false);
                    break false;
                }
                Some(&base) => {
                    path.push(current);
                    current = base;
                }
            }
        };
        for key in path.into_iter().rev() {
            let folds = !next_folded;
            is_folded.insert(key, folds);
            next_folded = folds;
        }
    }
    candidates
        .iter()
        .filter(|(key, _)| is_folded.get(*key).copied().unwrap_or(false))
        .map(|(&key, &base)| (key, base))
        .collect()
}
