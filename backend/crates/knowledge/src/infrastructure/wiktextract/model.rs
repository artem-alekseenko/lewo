//! One line of the Wiktextract raw English-edition dump (research R1, R2).
//!
//! Only the fields that `wiktextract-mapping/5` reads are decoded. Every other
//! field of the source line is ignored.

use std::fmt;

use serde::Deserialize;

/// One JSON line: a page entry for one word, language and part of speech.
/// Non-entry lines such as redirects have no `word` or `pos`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct WiktextractLine {
    #[serde(default)]
    pub word: Option<String>,
    #[serde(default)]
    pub lang_code: Option<String>,
    #[serde(default)]
    pub pos: Option<String>,
    #[serde(default)]
    pub senses: Vec<WiktextractSense>,
    #[serde(default)]
    pub translations: Vec<WiktextractTranslation>,
}

/// One sense of an entry. Nested senses list their parent glosses first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct WiktextractSense {
    #[serde(default)]
    pub glosses: Vec<String>,
    /// Words that this sense inflects, for example `thing` for "plural of thing".
    #[serde(default)]
    pub form_of: Vec<WiktextractFormOf>,
    /// Full words of a short form or spelling variant, for example `tarpaulin`
    /// for "Clipping of tarpaulin". `None` when the field is absent, so that an
    /// absent field and an empty list differ (feature 027 FR-002). `null` or a
    /// value that is no list leaves the line malformed.
    #[serde(default, deserialize_with = "present_list")]
    pub alt_of: Option<Vec<WiktextractAltOf>>,
    /// Sense tags such as `alternative`, `abbreviation` or `obsolete`.
    #[serde(default)]
    pub tags: Vec<String>,
}

/// Reference from a sense to the base word of an inflection.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct WiktextractFormOf {
    #[serde(default)]
    pub word: Option<String>,
}

/// Full word of an alternative form. Unlike [`WiktextractFormOf`], an explicit
/// `null` word leaves the line malformed; an omitted word stays `None`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct WiktextractAltOf {
    #[serde(default, deserialize_with = "present_text")]
    pub word: Option<String>,
}

/// Decodes a present field as text. Absence is handled by `serde(default)`;
/// `null` is rejected instead of being read as an absent field.
fn present_text<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    String::deserialize(deserializer).map(Some)
}

/// Decodes a present field as a list. Absence is handled by `serde(default)`;
/// `null` is rejected instead of being read as an absent field.
fn present_list<'de, D, T>(deserializer: D) -> Result<Option<Vec<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Vec::deserialize(deserializer).map(Some)
}

impl WiktextractSense {
    /// The most specific gloss: the last one listed.
    #[must_use]
    pub fn gloss(&self) -> Option<&str> {
        self.glosses.last().map(String::as_str)
    }
}

/// One row of an English entry's translation table.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct WiktextractTranslation {
    /// Language code. Older dumps name it `code`, newer ones `lang_code`.
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub lang_code: Option<String>,
    #[serde(default)]
    pub word: Option<String>,
    /// Free-text label of the translation group; absent for untagged rows.
    #[serde(default)]
    pub sense: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
}

impl WiktextractTranslation {
    /// The language code from `code`, else from `lang_code`.
    #[must_use]
    pub fn language_code(&self) -> Option<&str> {
        self.code.as_deref().or(self.lang_code.as_deref())
    }
}

/// A line is not a JSON object of the expected shape.
#[derive(Debug)]
pub struct MalformedLine(serde_json::Error);

impl fmt::Display for MalformedLine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "malformed Wiktextract line: {}", self.0)
    }
}

impl std::error::Error for MalformedLine {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.0)
    }
}

/// Decodes one JSON line.
pub fn parse_line(line: &str) -> Result<WiktextractLine, MalformedLine> {
    serde_json::from_str(line).map_err(MalformedLine)
}

#[cfg(test)]
mod tests {
    use super::parse_line;

    #[test]
    fn decodes_needed_fields_and_ignores_others() {
        let line = parse_line(
            r#"{"word":"dog","lang_code":"en","pos":"noun","etymology_text":"x",
                "senses":[{"glosses":["animal","a canine"],"tags":[]}],
                "translations":[{"lang":"French","code":"fr","word":"chien","sense":"animal","tags":["masculine"]},
                                {"lang_code":"ru","word":"собака"}]}"#,
        )
        .expect("line decodes");
        assert_eq!(line.word.as_deref(), Some("dog"));
        assert_eq!(line.senses[0].gloss(), Some("a canine"));
        assert_eq!(line.translations[0].language_code(), Some("fr"));
        assert_eq!(line.translations[1].language_code(), Some("ru"));
        assert_eq!(line.translations[1].sense, None);
    }

    #[test]
    fn rejects_malformed_json() {
        assert!(parse_line("{\"word\":").is_err());
        assert!(parse_line("[1]").is_err());
    }
}
