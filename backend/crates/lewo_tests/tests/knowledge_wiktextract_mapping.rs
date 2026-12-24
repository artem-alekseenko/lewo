//! Feature 018 mapping rule `wiktextract-mapping/1` on the snapshot fixtures
//! (T022, FR-017, research R2 and R3).
//!
//! `fixtures/wiktextract/v1.jsonl.gz` is a small excerpt in the raw
//! English-edition shape. It covers every catalogue tag, `dog`, `собака` and
//! `fixture-no-he`, an English word without a Hebrew translation. `v2` adds
//! the Hebrew translation, changes the gloss of `cat` and removes `fish`.
//! Each `.sha256` file holds the SHA-256 of the compressed bytes.
//!
//! The fixtures are gzip files whose deflate data uses only stored blocks, so
//! this test reads them without a decompression dependency.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use knowledge::domain::normalization::normalize;
use knowledge::domain::spelling_template::{
    SpellingHead, SpellingTemplate, oxford_form_condition, read_definition,
};
use knowledge::infrastructure::wiktextract::mapping::{
    ALTERNATIVE_OF_RULE, L0EntrySense, L0Translation, MappingCounts, SerbianRows,
    WIKTEXTRACT_MAPPING_RULE, map_line,
};
use knowledge::infrastructure::wiktextract::model::{WiktextractAltOf, parse_line};
use knowledge::infrastructure::wiktextract::spelling::{
    SPELLING_ALT_OF_RULE, SPELLING_GLOSS_RULE, SpellingLink, SpellingRefusal, SpellingTarget,
    spelling_link,
};
use sha2::{Digest, Sha256};

const SEP: char = '\u{1F}';

/// All rows and counts of one fixture version.
struct Snapshot {
    entry_senses: Vec<L0EntrySense>,
    translations: Vec<L0Translation>,
    counts: MappingCounts,
}

impl Snapshot {
    fn senses_of(&self, concept_key: &str) -> Vec<&L0EntrySense> {
        self.entry_senses
            .iter()
            .filter(|s| s.concept_key == concept_key)
            .collect()
    }

    /// (language, lookup key) of the translations of one concept, in order.
    fn translations_of(&self, concept_key: &str) -> Vec<(&'static str, &str)> {
        self.translations
            .iter()
            .filter(|t| t.concept_key == concept_key)
            .map(|t| (t.lang, t.lookup_key.as_str()))
            .collect()
    }
}

fn concept(word: &str, gloss: &str) -> String {
    format!("{word}{SEP}noun{SEP}{gloss}")
}

/// Reads a fixture version, checks its digest file and maps every line.
fn map_fixture(version: &str) -> Snapshot {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/wiktextract");
    let compressed = fs::read(dir.join(format!("{version}.jsonl.gz"))).expect("fixture");
    let digest = fs::read_to_string(dir.join(format!("{version}.sha256"))).expect("digest");
    assert_eq!(
        hex::encode(Sha256::digest(&compressed)),
        digest.trim(),
        "{version}.sha256 is the digest of the compressed bytes"
    );
    let text = String::from_utf8(gunzip_stored(&compressed)).expect("UTF-8 JSON lines");

    let mut snapshot = Snapshot {
        entry_senses: Vec::new(),
        translations: Vec::new(),
        counts: MappingCounts::default(),
    };
    for (index, line) in text.lines().enumerate() {
        let line = parse_line(line).expect("fixture line decodes");
        let mapped = map_line(index as u64 + 1, &line, &mut snapshot.counts);
        snapshot.entry_senses.extend(mapped.entry_senses);
        snapshot.translations.extend(mapped.translations);
    }
    snapshot
}

/// Decodes a single gzip member (RFC 1952) without optional header fields
/// whose deflate stream (RFC 1951) has only stored blocks. Checks CRC-32 and
/// size.
fn gunzip_stored(bytes: &[u8]) -> Vec<u8> {
    assert_eq!(&bytes[..4], &[0x1f, 0x8b, 8, 0], "gzip, deflate, no flags");
    let mut pos = 10;
    let mut out = Vec::new();
    loop {
        let header = bytes[pos];
        assert_eq!(header & 0b110, 0, "only stored deflate blocks");
        let len = usize::from(u16::from_le_bytes([bytes[pos + 1], bytes[pos + 2]]));
        let nlen = u16::from_le_bytes([bytes[pos + 3], bytes[pos + 4]]);
        assert_eq!(usize::from(!nlen), len, "stored block length check");
        pos += 5;
        out.extend_from_slice(&bytes[pos..pos + len]);
        pos += len;
        if header & 1 == 1 {
            break;
        }
    }
    let trailer = &bytes[pos..];
    assert_eq!(trailer.len(), 8, "one gzip member");
    let crc = u32::from_le_bytes([trailer[0], trailer[1], trailer[2], trailer[3]]);
    let size = u32::from_le_bytes([trailer[4], trailer[5], trailer[6], trailer[7]]);
    assert_eq!(crc, crc32(&out), "gzip CRC-32");
    assert_eq!(size as usize, out.len(), "gzip size");
    out
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for byte in data {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

#[test]
fn knowledge_wiktextract_mapping_v1_counts() {
    let v1 = map_fixture("v1");
    assert_eq!(
        v1.counts,
        MappingCounts {
            lines: 7,
            // The `собака` Russian entry and a redirect line.
            skipped_lines: 2,
            entry_senses: 7,
            translations: 26,
            missing_gloss: 0,
            invalid_gloss: 0,
            invalid_form: 0,
            // `dog` has two senses and one translation without a label.
            ambiguous_untagged: 1,
            // `de`.
            unmapped_code: 1,
            // `pt` with the `Angola` tag.
            unmapped_variant: 1,
            sr_out_of_scope_label: 0,
            sr_ekavian_pair: 0,
            sr_derived_latin: 0,
            duplicates: 0,
            // No fixture definition names a spelling (feature 027 FR-004).
            ..MappingCounts::default()
        }
    );
    assert_eq!(v1.entry_senses.len(), 7);
    assert_eq!(v1.translations.len(), 26);
}

#[test]
fn knowledge_wiktextract_mapping_v1_covers_every_catalogue_tag() {
    let v1 = map_fixture("v1");
    let entry_langs: BTreeSet<_> = v1.entry_senses.iter().map(|s| s.lang).collect();
    assert_eq!(entry_langs, BTreeSet::from(["en"]));
    // `sr` has no rows of its own: it is served from `sr-Cyrl` or `sr-Latn`.
    let translation_langs: BTreeSet<_> = v1.translations.iter().map(|t| t.lang).collect();
    assert_eq!(
        translation_langs,
        BTreeSet::from([
            "ar", "fr", "he", "it", "pt-BR", "pt-PT", "ru", "sr-Cyrl", "sr-Latn", "zh", "zh-Hans",
            "zh-Hant",
        ])
    );

    // Distinct simplified and traditional forms, Serbian script detection and
    // the Portugal and Brazil tags.
    let horse = concept("horse", "a large hoofed mammal, equus ferus caballus.");
    assert_eq!(
        v1.translations_of(&horse),
        vec![
            ("zh", "马"),
            ("zh-Hans", "马"),
            ("zh-Hant", "馬"),
            ("sr-Cyrl", "konj"),
            ("sr-Latn", "konj"),
            ("pt-PT", "cavalo"),
            ("pt-BR", "cavalo"),
        ]
    );
    let variants: Vec<_> = v1
        .translations
        .iter()
        .filter(|t| t.concept_key == horse)
        .map(|t| t.variant_tags.clone())
        .collect();
    assert_eq!(
        variants,
        vec![
            vec!["Simplified-Chinese"],
            vec!["Simplified-Chinese"],
            vec!["Traditional-Chinese"],
            vec![],
            vec![],
            vec!["Portugal"],
            vec!["Brazil"],
        ]
    );
}

#[test]
fn knowledge_wiktextract_mapping_v1_dog_rows() {
    let v1 = map_fixture("v1");
    let animal = concept("dog", "animal");
    let person = concept("dog", "a contemptible person.");

    let senses: Vec<_> = v1
        .entry_senses
        .iter()
        .filter(|s| s.lookup_key == "dog")
        .map(|s| {
            (
                s.sense_key.as_str(),
                s.gloss.as_str(),
                s.concept_key.as_str(),
            )
        })
        .collect();
    let mammal = concept("dog", "a domesticated mammal, canis lupus familiaris.");
    assert_eq!(
        senses,
        vec![
            (
                "1:s0",
                "A domesticated mammal, Canis lupus familiaris.",
                mammal.as_str()
            ),
            ("1:s1", "A contemptible person.", person.as_str()),
            // The "animal" label matches no gloss and adds a sense of its own.
            ("1:t0", "animal", animal.as_str()),
        ]
    );

    assert_eq!(
        v1.translations_of(&animal),
        vec![
            ("fr", "chien"),
            ("it", "cane"),
            ("ru", "собака"),
            ("ar", "كلب"),
            ("he", "כלב"),
            ("pt-BR", "cão"),
            ("pt-PT", "cão"),
            ("pt-BR", "cachorro"),
            ("sr-Cyrl", "pas"),
            ("sr-Latn", "pas"),
            ("zh", "狗"),
            ("zh-Hans", "狗"),
            ("zh-Hant", "狗"),
        ]
    );
    assert_eq!(v1.translations_of(&person), vec![("ru", "мерзавец")]);
    assert!(v1.translations_of(&mammal).is_empty());

    // Display forms keep script and marks; only the lookup key changes.
    let display = |lang: &str| {
        v1.translations
            .iter()
            .find(|t| t.concept_key == animal && t.lang == lang)
            .map(|t| t.display_form.as_str())
            .expect("row")
    };
    assert_eq!(display("sr-Cyrl"), "пас");
    assert_ne!(display("he"), "כלב");
    assert_ne!(display("ar"), "كلب");
}

#[test]
fn knowledge_wiktextract_mapping_v1_sobaka_reaches_dog() {
    let v1 = map_fixture("v1");
    // The Russian entry line has no rows of its own. `собака` is found
    // through the translation row of the English `dog` entry.
    let concepts: Vec<_> = v1
        .translations
        .iter()
        .filter(|t| t.lang == "ru" && t.lookup_key == "собака")
        .map(|t| t.concept_key.as_str())
        .collect();
    let animal = concept("dog", "animal");
    assert_eq!(concepts, vec![animal.as_str()]);
    assert!(v1.entry_senses.iter().all(|s| s.lookup_key != "собака"));
    let glosses: Vec<_> = v1
        .senses_of(&animal)
        .iter()
        .map(|s| (s.lang, s.gloss.as_str()))
        .collect();
    assert_eq!(glosses, vec![("en", "animal")]);
}

#[test]
fn knowledge_wiktextract_mapping_v1_word_without_he() {
    let v1 = map_fixture("v1");
    let word = concept(
        "fixture-no-he",
        "a fixture word for completing a draft entry.",
    );
    assert_eq!(v1.senses_of(&word).len(), 1);
    assert_eq!(
        v1.translations_of(&word),
        vec![("ru", "проверка"), ("fr", "essai")]
    );
}

#[test]
fn knowledge_wiktextract_mapping_v2_adds_he_changes_gloss_removes_entry() {
    let v1 = map_fixture("v1");
    let v2 = map_fixture("v2");
    assert_eq!(
        v2.counts,
        MappingCounts {
            lines: 6,
            skipped_lines: 2,
            entry_senses: 6,
            translations: 26,
            missing_gloss: 0,
            invalid_gloss: 0,
            invalid_form: 0,
            ambiguous_untagged: 1,
            unmapped_code: 1,
            unmapped_variant: 1,
            sr_out_of_scope_label: 0,
            sr_ekavian_pair: 0,
            sr_derived_latin: 0,
            duplicates: 0,
            // No fixture definition names a spelling (feature 027 FR-004).
            ..MappingCounts::default()
        }
    );

    // The word without `he` keeps its concept and gains the Hebrew form.
    let word = concept(
        "fixture-no-he",
        "a fixture word for completing a draft entry.",
    );
    assert_eq!(
        v2.translations_of(&word),
        vec![("ru", "проверка"), ("fr", "essai"), ("he", "בדיקה")]
    );

    // The changed gloss gives `cat` a new concept.
    let old_cat = concept("cat", "a small domesticated feline.");
    let new_cat = concept("cat", "a small domesticated carnivorous feline.");
    assert_eq!(
        v1.translations_of(&old_cat),
        vec![("fr", "chat"), ("it", "gatto")]
    );
    assert!(v2.senses_of(&old_cat).is_empty());
    assert!(v2.translations_of(&old_cat).is_empty());
    assert_eq!(
        v2.senses_of(&new_cat)[0].gloss.as_str(),
        "A small domesticated carnivorous feline."
    );
    assert_eq!(
        v2.translations_of(&new_cat),
        vec![("fr", "chat"), ("it", "gatto")]
    );

    // `fish` is removed.
    assert!(v1.entry_senses.iter().any(|s| s.lookup_key == "fish"));
    assert!(v2.entry_senses.iter().all(|s| s.lookup_key != "fish"));
    assert!(v2.translations.iter().all(|t| t.lookup_key != "рыба"));

    // The unchanged `dog` entry maps to identical rows.
    let dog = |s: &Snapshot| {
        (
            s.entry_senses
                .iter()
                .filter(|e| e.lookup_key == "dog")
                .cloned()
                .collect::<Vec<_>>(),
            s.translations
                .iter()
                .filter(|t| t.concept_key.starts_with("dog\u{1F}"))
                .cloned()
                .collect::<Vec<_>>(),
        )
    };
    assert_eq!(dog(&v1), dog(&v2));
}

#[test]
fn knowledge_wiktextract_mapping_stress_variants_stay_two_rows() {
    // Feature 020 FR-003: `за́мок` and `замо́к` under one meaning differ only in
    // stress. Both stay rows with their own match key and share one search key.
    let line = parse_line(
        r#"{"word":"lock","lang_code":"en","pos":"noun","senses":[{"glosses":["a fastening"]}],
            "translations":[
              {"code":"ru","word":"за\u0301мок"},
              {"code":"ru","word":"замо\u0301к"},
              {"code":"ru","word":"запор"},
              {"code":"sh","word":"бра\u030Fва","tags":["Cyrillic"]}]}"#,
    )
    .expect("line decodes");
    let mut counts = MappingCounts::default();
    let mapped = map_line(1, &line, &mut counts);
    let rows: Vec<_> = mapped
        .translations
        .iter()
        .map(|t| {
            (
                t.lang,
                t.display_form.as_str(),
                t.lookup_key.as_str(),
                t.search_key.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        rows,
        vec![
            ("ru", "за\u{301}мок", "за\u{301}мок", Some("замок")),
            ("ru", "замо\u{301}к", "замо\u{301}к", Some("замок")),
            // Equal keys leave the search key empty.
            ("ru", "запор", "запор", None),
            ("sr-Cyrl", "бра\u{30F}ва", "br\u{201}va", Some("brava")),
            // The meaning has no Latin form, so one is derived (FR-008).
            ("sr-Latn", "br\u{201}va", "br\u{201}va", Some("brava")),
        ]
    );
    assert_eq!(counts.duplicates, 0);
    assert!(mapped.entry_senses.iter().all(|s| s.lookup_key == "lock"));
}

#[test]
fn knowledge_wiktextract_mapping_serbian_label_table() {
    // Feature 020 FR-005, FR-006 and the label table of data-model.md; feature 021
    // FR-002, FR-003: the confirming labels stay after the script tags.
    assert_eq!(WIKTEXTRACT_MAPPING_RULE, "wiktextract-mapping/5");
    let line = parse_line(
        r#"{"word":"bread","lang_code":"en","pos":"noun","senses":[{"glosses":["a baked food"]}],
            "translations":[
              {"code":"sh","word":"hleb","tags":["Latin"]},
              {"code":"sh","word":"леб","tags":["Cyrillic","Ekavian"]},
              {"code":"sh","word":"hlebac","tags":["Serbia"]},
              {"code":"sh","word":"lebac","tags":["Roman","Serbian","masculine"]},
              {"code":"sh","word":"hlebić","tags":["Latin","Roman"]},
              {"code":"sh","word":"pogača","tags":["Croatia","Serbia"]},
              {"code":"sh","word":"kruh","tags":["Croatia"]},
              {"code":"sh","word":"hljeb","tags":["Bosnian","Latin"]},
              {"code":"sh","word":"hljebac","tags":["Ijekavian","Serbia"]},
              {"code":"sh","word":"hlib","tags":["Ikavian","Ekavian"]},
              {"code":"sh","word":"kruhek","tags":["Kajkavian"]},
              {"code":"sh","word":"kruj","tags":["Chakavian","Latin"]},
              {"code":"sh","word":"hleba","tags":["Glagolitic"]},
              {"code":"sh","word":"hlebec","tags":["Cyrillic","Latin"]}]}"#,
    )
    .expect("line decodes");
    let mut counts = MappingCounts::default();
    let mapped = map_line(1, &line, &mut counts);
    let rows: Vec<_> = mapped
        .translations
        .iter()
        .map(|t| (t.lang, t.display_form.as_str(), t.variant_tags.clone()))
        .collect();
    assert_eq!(
        rows,
        vec![
            ("sr-Latn", "hleb", vec!["Latin"]),
            ("sr-Cyrl", "леб", vec!["Cyrillic", "Ekavian"]),
            ("sr-Latn", "hlebac", vec!["Serbia"]),
            ("sr-Latn", "lebac", vec!["Roman", "Serbian"]),
            ("sr-Latn", "hlebić", vec!["Latin", "Roman"]),
            ("sr-Latn", "pogača", vec!["Serbia"]),
        ]
    );
    // `kruh`, `hljeb`, `hljebac`, `hlib`, `kruhek` and `kruj` are out of scope.
    assert_eq!(counts.sr_out_of_scope_label, 6);
    // An unknown label and two scripts at once stay unmapped variants.
    assert_eq!(counts.unmapped_variant, 2);
    assert_eq!(counts.translations, 6);
}

#[test]
fn knowledge_wiktextract_mapping_serbian_labels_keep_concept_keys() {
    // Feature 021 FR-002: each confirming label is stored after the script tags, in
    // table order, and the rows keep the concept keys they have without labels.
    let bread = |translations: &str| {
        let line = parse_line(&format!(
            r#"{{"word":"bread","lang_code":"en","pos":"noun",
                "senses":[{{"glosses":["a baked food"]}},{{"glosses":["money"]}}],
                "translations":[{translations}]}}"#
        ))
        .expect("line decodes");
        let mut counts = MappingCounts::default();
        map_line(1, &line, &mut counts).translations
    };
    let labelled = bread(
        r#"{"code":"sh","word":"hleb","sense":"a baked food","tags":["Ekavian","Latin"]},
           {"code":"sh","word":"хлеб","sense":"a baked food","tags":["Serbia","Cyrillic"]},
           {"code":"sh","word":"pare","sense":"money","tags":["Serbian","Serbia","Ekavian"]}"#,
    );
    let unlabelled = bread(
        r#"{"code":"sh","word":"hleb","sense":"a baked food","tags":["Latin"]},
           {"code":"sh","word":"хлеб","sense":"a baked food","tags":["Cyrillic"]},
           {"code":"sh","word":"pare","sense":"money"}"#,
    );
    let tags: Vec<_> = labelled
        .iter()
        .map(|t| (t.display_form.as_str(), t.variant_tags.clone()))
        .collect();
    assert_eq!(
        tags,
        vec![
            ("hleb", vec!["Latin", "Ekavian"]),
            ("хлеб", vec!["Cyrillic", "Serbia"]),
            ("pare", vec!["Ekavian", "Serbia", "Serbian"]),
        ]
    );
    let keys = |rows: &[L0Translation]| -> Vec<String> {
        rows.iter().map(|t| t.concept_key.clone()).collect()
    };
    assert_eq!(keys(&labelled), keys(&unlabelled));
    assert_eq!(
        keys(&labelled),
        [
            concept("bread", "a baked food"),
            concept("bread", "a baked food"),
            concept("bread", "money"),
        ]
    );
}

#[test]
fn knowledge_wiktextract_mapping_serbian_ekavian_pairs() {
    // Feature 020 FR-007 and FR-009: the pair rows of the data-model.md case
    // table. Each `sense` label is one meaning of `body`.
    let line = parse_line(
        r#"{"word":"body","lang_code":"en","pos":"noun","senses":[{"glosses":["a physical structure"]}],
            "translations":[
              {"code":"sh","word":"mlijeko","sense":"milk"},
              {"code":"sh","word":"mleko","sense":"milk"},
              {"code":"sh","word":"mlijéko","sense":"stressed milk"},
              {"code":"sh","word":"mléko","sense":"stressed milk"},
              {"code":"sh","word":"млеко","sense":"cyrillic milk","tags":["Cyrillic"]},
              {"code":"sh","word":"млијеко","sense":"cyrillic milk","tags":["Cyrillic"]},
              {"code":"sh","word":"lekar","sense":"doctor"},
              {"code":"sh","word":"ljekar","sense":"doctor"},
              {"code":"sh","word":"polje","sense":"field"},
              {"code":"sh","word":"jezik","sense":"tongue"},
              {"code":"sh","word":"putovanje","sense":"journey"},
              {"code":"sh","word":"prijem","sense":"reception"},
              {"code":"sh","word":"vaselena","sense":"universe"},
              {"code":"sh","word":"vaseljena","sense":"universe"},
              {"code":"sh","word":"vaseljena","sense":"cosmos"},
              {"code":"sh","word":"tijelo","sense":"a physical structure"},
              {"code":"sh","word":"telo","sense":"corpse"},
              {"code":"sh","word":"tijelo","sense":"corpse"},
              {"code":"sh","word":"mlijeko","sense":"dairy","tags":["Ijekavian","Serbia"]}]}"#,
    )
    .expect("line decodes");
    let mut counts = MappingCounts::default();
    let mapped = map_line(1, &line, &mut counts);
    let meaning = |gloss: &str| format!("body{SEP}noun{SEP}{gloss}");
    let forms = |gloss: &str| -> Vec<&str> {
        mapped
            .translations
            .iter()
            .filter(|t| t.concept_key == meaning(gloss))
            .map(|t| t.display_form.as_str())
            .collect()
    };
    assert_eq!(forms("milk"), vec!["mleko"]);
    assert_eq!(forms("stressed milk"), vec!["ml\u{e9}ko"]);
    // Cyrillic forms are compared on their Latin search key; the kept one has no
    // Latin form, so a Latin row is derived (FR-008).
    assert_eq!(forms("cyrillic milk"), vec!["млеко", "mleko"]);
    assert_eq!(forms("doctor"), vec!["lekar"]);
    for (gloss, form) in [
        ("field", "polje"),
        ("tongue", "jezik"),
        ("journey", "putovanje"),
        ("reception", "prijem"),
    ] {
        assert_eq!(forms(gloss), vec![form], "{form} alone is kept");
    }
    // A counterpart in another meaning does not decide.
    assert_eq!(forms("universe"), vec!["vaselena"]);
    assert_eq!(forms("cosmos"), vec!["vaseljena"]);
    assert_eq!(forms("a physical structure"), vec!["tijelo"]);
    assert_eq!(forms("corpse"), vec!["telo"]);
    // The label drop comes first, so `mlijeko` in `dairy` is not a pair drop.
    assert!(forms("dairy").is_empty());
    assert_eq!(counts.sr_out_of_scope_label, 1);

    // `mlijeko`, `mlijéko`, `млијеко`, `ljekar`, `vaseljena` and `tijelo`.
    assert_eq!(counts.sr_ekavian_pair, 6);
    assert_eq!(counts.sr_derived_latin, 1);
    assert_eq!(counts.translations, 13);
    let positions: Vec<_> = mapped.translations.iter().map(|t| t.position).collect();
    assert_eq!(positions, (0..13).collect::<Vec<_>>());
}

#[test]
fn knowledge_wiktextract_mapping_serbian_derived_latin() {
    // Feature 020 FR-008 and FR-009: the derivation rows of the data-model.md case
    // table. Each `sense` label is one meaning of `life`.
    let line = parse_line(
        r#"{"word":"life","lang_code":"en","pos":"noun","senses":[{"glosses":["being alive"]}],
            "translations":[
              {"code":"sh","word":"млеко","sense":"milk","tags":["Cyrillic"]},
              {"code":"sh","word":"млијеко","sense":"milk","tags":["Cyrillic"]},
              {"code":"sh","word":"вода","sense":"water","tags":["Cyrillic"]},
              {"code":"sh","word":"voda","sense":"water","tags":["Latin"]},
              {"code":"sh","word":"жѝвот","sense":"being alive","tags":["Cyrillic"]},
              {"code":"sh","word":"Љубав","sense":"love"},
              {"code":"sh","word":"йог","sense":"yoga","tags":["Cyrillic"]}]}"#,
    )
    .expect("line decodes");
    let mut counts = MappingCounts::default();
    let mapped = map_line(1, &line, &mut counts);
    let meaning = |gloss: &str| format!("life{SEP}noun{SEP}{gloss}");
    let rows = |gloss: &str| -> Vec<(&str, &str, Option<&str>, Option<&str>)> {
        mapped
            .translations
            .iter()
            .filter(|t| t.concept_key == meaning(gloss))
            .map(|t| {
                (
                    t.lang,
                    t.display_form.as_str(),
                    t.derivation,
                    t.derived_from.as_deref(),
                )
            })
            .collect()
    };
    let derived = Some("sr-cyrl-latn/1");
    assert_eq!(
        rows("milk"),
        vec![
            ("sr-Cyrl", "млеко", None, None),
            ("sr-Latn", "mleko", derived, Some("млеко")),
        ]
    );
    assert_eq!(
        rows("water"),
        vec![
            ("sr-Cyrl", "вода", None, None),
            ("sr-Latn", "voda", None, None)
        ]
    );
    assert_eq!(
        rows("being alive"),
        vec![
            ("sr-Cyrl", "жѝвот", None, None),
            ("sr-Latn", "žìvot", derived, Some("жѝвот")),
        ]
    );
    assert_eq!(
        rows("love"),
        vec![
            ("sr-Cyrl", "Љубав", None, None),
            ("sr-Latn", "Ljubav", derived, Some("Љубав")),
        ]
    );
    // A letter outside the Serbian alphabet gives no derived row.
    assert_eq!(rows("yoga"), vec![("sr-Cyrl", "йог", None, None)]);
    let derived_row = mapped
        .translations
        .iter()
        .find(|t| t.display_form == "žìvot")
        .expect("derived row");
    assert!(derived_row.variant_tags.is_empty());

    assert_eq!(counts.sr_ekavian_pair, 1);
    assert_eq!(counts.sr_derived_latin, 3);
    assert_eq!(counts.translations, 9);
    let positions: Vec<_> = mapped.translations.iter().map(|t| t.position).collect();
    assert_eq!(positions, (0..9).collect::<Vec<_>>());
}

#[test]
fn knowledge_wiktextract_mapping_serbian_pairs_over_the_snapshot() {
    // Feature 021 FR-001, AC-US2-001: pairs are decided per meaning over all lines,
    // before Latin rows are derived.
    let entry = |word: &str, gloss: &str, translations: &str| {
        format!(
            r#"{{"word":"{word}","lang_code":"en","pos":"noun","senses":[{{"glosses":["{gloss}"]}}],"translations":[{translations}]}}"#
        )
    };
    let doctor = entry(
        "doctor",
        "a physician",
        r#"{"code":"sh","word":"ljekar"},{"code":"sh","word":"lekar"}"#,
    );
    let lines = [
        entry(
            "milk",
            "a white liquid",
            r#"{"code":"sh","word":"mlijeko"}"#,
        ),
        entry(
            "body",
            "a physical structure",
            r#"{"code":"sh","word":"тијело","tags":["Cyrillic"]}"#,
        ),
        doctor.clone(),
        entry(
            "body",
            "a physical structure",
            r#"{"code":"sh","word":"тело","tags":["Cyrillic"]}"#,
        ),
        entry("milk", "a white liquid", r#"{"code":"sh","word":"mleko"}"#),
    ];
    let mut counts = MappingCounts::default();
    let mut serbian = SerbianRows::default();
    for (index, line) in lines.iter().enumerate() {
        let line = parse_line(line).expect("line decodes");
        let mapped = serbian.map_line(index as u64 + 1, &line, &mut counts);
        assert!(mapped.translations.is_empty(), "Serbian rows are held");
    }
    // Pairs are decided over all lines before any Latin row is derived.
    assert_eq!(counts.sr_derived_latin, 0, "no derived row before release");
    let rows: Vec<_> = serbian
        .release(&mut counts)
        .into_iter()
        .map(|t| {
            (
                t.concept_key,
                t.lang,
                t.display_form,
                t.derivation,
                t.position,
            )
        })
        .collect();
    let row = |word: &str, gloss: &str, lang, form: &str, derivation, position| {
        (
            concept(word, gloss),
            lang,
            form.to_owned(),
            derivation,
            position,
        )
    };
    assert_eq!(
        rows,
        vec![
            // `ljekar` is dropped on its own line, so `lekar` takes position 0.
            row("doctor", "a physician", "sr-Latn", "lekar", None, 0),
            // `тијело` of line 2 is dropped by `тело` of line 4 and gets no derived row.
            row("body", "a physical structure", "sr-Cyrl", "тело", None, 0),
            row(
                "body",
                "a physical structure",
                "sr-Latn",
                "telo",
                Some("sr-cyrl-latn/1"),
                1
            ),
            // `mlijeko` of line 1 is dropped by `mleko` of line 5.
            row("milk", "a white liquid", "sr-Latn", "mleko", None, 0),
        ]
    );
    // `mlijeko`, `тијело` and `ljekar`.
    assert_eq!(counts.sr_ekavian_pair, 3);
    assert_eq!(counts.sr_derived_latin, 1);
    assert_eq!(counts.translations, 4);

    // A pair within one line counts as with `map_line` alone.
    let mut alone = MappingCounts::default();
    map_line(1, &parse_line(&doctor).expect("line decodes"), &mut alone);
    assert_eq!(alone.sr_ekavian_pair, 1);
}

#[test]
fn knowledge_wiktextract_mapping_serbian_duplicates_merge_labels() {
    // Feature 022 FR-004, AC-US3-001: an unlabelled row and its `Ekavian` duplicate of
    // one meaning give one row with the label, in one line and in two lines.
    let milk = |translations: &str| {
        parse_line(&format!(
            r#"{{"word":"milk","lang_code":"en","pos":"noun","senses":[{{"glosses":["a white liquid"]}}],"translations":[{translations}]}}"#
        ))
        .expect("line decodes")
    };
    let unlabelled = r#"{"code":"sh","word":"млеко","tags":["Cyrillic"]}"#;
    let labelled = r#"{"code":"sh","word":"млеко","tags":["Cyrillic","Ekavian"]}"#;
    let tags = |rows: &[L0Translation]| -> Vec<(&str, String, Vec<&str>)> {
        rows.iter()
            .filter(|t| t.derivation.is_none())
            .map(|t| (t.lang, t.display_form.clone(), t.variant_tags.clone()))
            .collect()
    };
    let expected = vec![("sr-Cyrl", "млеко".to_owned(), vec!["Cyrillic", "Ekavian"])];

    let mut counts = MappingCounts::default();
    let mapped = map_line(1, &milk(&format!("{unlabelled},{labelled}")), &mut counts);
    assert_eq!(tags(&mapped.translations), expected);
    assert_eq!(counts.duplicates, 1);
    // The Cyrillic row and its derived Latin row.
    assert_eq!(counts.translations, 2);

    let mut counts = MappingCounts::default();
    let mut serbian = SerbianRows::default();
    serbian.map_line(1, &milk(unlabelled), &mut counts);
    serbian.map_line(2, &milk(labelled), &mut counts);
    let rows = serbian.release(&mut counts);
    assert_eq!(tags(&rows), expected);
    assert_eq!(counts.duplicates, 1);
    assert_eq!(counts.translations, 2);
}

/// Full word stored for each sense of one mapped line, in sense order.
fn alternative_of_senses(json: &str) -> Vec<(String, Option<String>, Option<String>)> {
    let line = parse_line(json).expect("line decodes");
    let mut counts = MappingCounts::default();
    map_line(1, &line, &mut counts)
        .entry_senses
        .into_iter()
        .map(|s| (s.gloss.as_str().to_owned(), s.base_form, s.alternative_of))
        .collect()
}

#[test]
fn knowledge_wiktextract_mapping_alternative_of_clipping_and_spelling() {
    // Feature 025 FR-001, FR-002: a clipping and an alternative spelling keep the
    // first word of alt_of apart from base_form; the verb names no full word.
    let tarp = alternative_of_senses(
        r#"{"word":"tarp","lang_code":"en","pos":"noun","senses":[
            {"glosses":["Clipping of tarpaulin."],"tags":["abbreviation","alt-of","clipping"],
             "alt_of":[{"word":"tarpaulin"},{"word":"tarpauling"}]},
            {"glosses":["A sheet of plastic."]}]}"#,
    );
    assert_eq!(
        tarp,
        vec![
            (
                "Clipping of tarpaulin.".to_owned(),
                None,
                Some("tarpaulin".to_owned())
            ),
            ("A sheet of plastic.".to_owned(), None, None),
        ]
    );

    let color = alternative_of_senses(
        r#"{"word":"color","lang_code":"en","pos":"noun","senses":[
            {"glosses":["American spelling of colour"],"tags":["US","alt-of","alternative"],
             "alt_of":[{"word":"colour"}]}]}"#,
    );
    assert_eq!(
        color,
        vec![(
            "American spelling of colour".to_owned(),
            None,
            Some("colour".to_owned())
        )]
    );

    // Without an accepted tag, alt_of names no full word.
    let untagged = alternative_of_senses(
        r#"{"word":"tarp","lang_code":"en","pos":"noun","senses":[
            {"glosses":["Clipping of tarpaulin."],"alt_of":[{"word":"tarpaulin"}]}]}"#,
    );
    assert_eq!(untagged[0].2, None);
}

#[test]
fn knowledge_wiktextract_mapping_alternative_of_refused_tags() {
    // Feature 025 FR-001: each refused tag keeps alt_of from naming a full word.
    for refused in [
        "misspelling",
        "pronunciation-spelling",
        "nonstandard",
        "obsolete",
        "archaic",
        "contraction",
    ] {
        for accepted in ["alternative", "abbreviation"] {
            let json = format!(
                r#"{{"word":"colour","lang_code":"en","pos":"noun","senses":[
                    {{"glosses":["Form of color"],"tags":["alt-of","{accepted}","{refused}"],
                      "alt_of":[{{"word":"color"}}]}}]}}"#
            );
            let senses = alternative_of_senses(&json);
            assert_eq!(senses.len(), 1, "{refused} with {accepted} keeps the sense");
            assert_eq!(
                senses[0].2, None,
                "{refused} with {accepted} stores no full word"
            );
        }
    }
}

#[test]
fn knowledge_wiktextract_mapping_alternative_of_names_itself() {
    // Feature 025 FR-001 and its edge case: a sense naming its own word, or one
    // that differs only in letter case, stores no link.
    let senses = alternative_of_senses(
        r#"{"word":"tarp","lang_code":"en","pos":"noun","senses":[
            {"glosses":["Alternative form of tarp"],"tags":["alternative"],"alt_of":[{"word":"tarp"}]},
            {"glosses":["Abbreviation of TARP"],"tags":["abbreviation"],"alt_of":[{"word":"TARP"}]}]}"#,
    );
    assert_eq!(senses.len(), 2);
    assert!(
        senses
            .iter()
            .all(|(_, base, full)| base.is_none() && full.is_none())
    );
}

/// One alternative-spelling line of `colour` whose sense has the given
/// `alt_of` member, or none when `alt_of` is `None`.
fn colour_line(alt_of: Option<&str>) -> String {
    let field = alt_of.map_or_else(String::new, |value| format!(r#","alt_of":{value}"#));
    format!(
        r#"{{"word":"colour","lang_code":"en","pos":"noun","senses":[
            {{"glosses":["British spelling of color"],"tags":["UK","alt-of","alternative"]{field}}}]}}"#
    )
}

#[test]
fn knowledge_wiktextract_mapping_alt_of_absent_and_empty_differ() {
    // Feature 027 FR-002: an absent alt_of and an empty list are told apart.
    let absent = parse_line(&colour_line(None)).expect("absent alt_of decodes");
    assert_eq!(absent.senses[0].alt_of, None);
    let empty = parse_line(&colour_line(Some("[]"))).expect("empty alt_of decodes");
    assert_eq!(empty.senses[0].alt_of, Some(Vec::new()));

    // An item without a word decodes as before and names no full word.
    let wordless = parse_line(&colour_line(Some("[{}]"))).expect("wordless item decodes");
    let words = wordless.senses[0].alt_of.as_ref().map(|items| {
        items
            .iter()
            .map(|item| item.word.clone())
            .collect::<Vec<_>>()
    });
    assert_eq!(words, Some(vec![None]));
    assert_eq!(alternative_of_senses(&colour_line(Some("[{}]")))[0].2, None);

    // Neither names a full word, as before.
    assert_eq!(alternative_of_senses(&colour_line(None))[0].2, None);
    assert_eq!(alternative_of_senses(&colour_line(Some("[]")))[0].2, None);
}

#[test]
fn knowledge_wiktextract_mapping_alt_of_malformed_values_reject_the_line() {
    // Feature 027 FR-002: null, a value that is no list and a word that is no
    // text are a malformed line, never an absent alt_of.
    for value in [
        "null",
        r#"{"word":"color"}"#,
        r#""color""#,
        "1",
        r#"[{"word":1}]"#,
        r#"[{"word":["color"]}]"#,
        r#"[{"word":null}]"#,
        r#"[{"word":"color"},{"word":null}]"#,
    ] {
        assert!(
            parse_line(&colour_line(Some(value))).is_err(),
            "alt_of {value} is malformed"
        );
    }
}

#[test]
fn knowledge_wiktextract_mapping_alt_of_several_words_keep_the_025_link() {
    // Feature 027 FR-002 with 025 FR-001: several alt_of words keep the link to
    // the first one.
    let senses = alternative_of_senses(&colour_line(Some(r#"[{"word":"color"},{"word":"colr"}]"#)));
    assert_eq!(
        senses,
        vec![(
            "British spelling of color".to_owned(),
            None,
            Some("color".to_owned())
        )]
    );
}

/// The target that the spelling template of feature 027 reads, with its head.
fn spelling_target(definition: &str) -> Option<(SpellingHead, &str)> {
    match read_definition(definition) {
        SpellingTemplate::Target { head, target } => Some((head, target)),
        _ => None,
    }
}

#[test]
fn knowledge_wiktextract_mapping_spelling_template_regions_and_separators() {
    // Feature 027 FR-001: each region of data-model.md opens a head.
    for region in [
        "Non-Oxford British English",
        "Non-Oxford British",
        "Oxford British English",
        "Oxford British",
        "British English",
        "British",
        "UK",
        "American",
        "US",
        "Canadian",
        "Canada",
        "Commonwealth",
        "Ireland",
        "Australian",
        "Australia",
        "New Zealand",
        "South Africa",
        "India",
        "Malaysia",
        "Singapore",
        "Hong Kong",
        "Philippines",
    ] {
        for head in [" spelling of ", " standard spelling of "] {
            let definition = format!("{region}{head}color.");
            assert_eq!(
                spelling_target(&definition),
                Some((SpellingHead::Spelling, "color")),
                "{definition}"
            );
        }
    }

    // Each separator between regions, also in longer lists.
    for definition in [
        "Commonwealth and Ireland standard spelling of color.",
        "UK, Canada spelling of color.",
        "UK, Canada, and Australia spelling of color.",
        "UK, Ireland and New Zealand standard spelling of color.",
        "Standard spelling of color.",
    ] {
        assert_eq!(
            spelling_target(definition),
            Some((SpellingHead::Spelling, "color")),
            "{definition}"
        );
    }

    // An unknown region, a missing region or a wrong separator is no head.
    for definition in [
        "Scottish spelling of color.",
        "UK; Canada spelling of color.",
        "UK or Canada spelling of color.",
        "UK,Canada spelling of color.",
        "UK and spelling of color.",
        "uk spelling of color.",
        "standard spelling of color.",
        " spelling of color.",
    ] {
        assert_eq!(
            read_definition(definition),
            SpellingTemplate::NoCandidate,
            "{definition}"
        );
    }
}

#[test]
fn knowledge_wiktextract_mapping_spelling_template_accepted_endings() {
    // Feature 027 FR-002: full stop and quoted explanation are optional.
    for (definition, target) in [
        ("British spelling of color.", "color"),
        ("British spelling of color", "color"),
        ("  British spelling of color.  ", "color"),
        ("US spelling of three-way switch.", "three-way switch"),
        ("US spelling of 100 meters.", "100 meters"),
        (
            "UK spelling of tire (“rubber covering on a wheel”).",
            "tire",
        ),
        ("UK spelling of tire (“rubber covering on a wheel”)", "tire"),
        ("US spelling of storey (“floor of a building”).", "storey"),
    ] {
        assert_eq!(
            spelling_target(definition),
            Some((SpellingHead::Spelling, target)),
            "{definition}"
        );
    }
}

#[test]
fn knowledge_wiktextract_mapping_spelling_template_refused_endings() {
    // Feature 027 FR-002 and research R3: every other ending after a complete
    // head is unsupported, not absent.
    for definition in [
        // Free text after a colon.
        "UK spelling of tyre: The rubber covering on a wheel.",
        "US spelling of gray-blue: synonym of blue-gray.",
        // A parenthesis without quotation marks.
        "US spelling of luster (shine, etc.).",
        "US spelling of fibrize (alternative form of fiberize).",
        // A comma.
        "British spelling of 100 metres, a sporting race event.",
        "UK spelling of theorize, particularly",
        // A label before the target.
        "US spelling of (NNSE) standarization.",
        "US spelling of (UK and Commonwealth) seborrheic.",
        "UK spelling of (US): three-way switch.",
        // A broken explanation, a second full stop, no target.
        "UK spelling of tire (“rubber”) again.",
        "UK spelling of tire (“”).",
        "UK spelling of tire (“rubber “covering”).",
        "UK spelling of tire (rubber”).",
        "UK spelling of color..",
        "UK spelling of .",
        "UK spelling of  color.",
        "UK spelling of color ;",
        "UK spelling of [color].",
        "UK spelling of \"color\".",
        "UK spelling of “color”.",
    ] {
        assert_eq!(
            read_definition(definition),
            SpellingTemplate::UnsupportedEnding,
            "{definition}"
        );
    }
}

#[test]
fn knowledge_wiktextract_mapping_spelling_template_look_alike_texts() {
    // Feature 027 FR-001: texts that resemble the head are no candidate.
    for definition in [
        "Dated spelling of colour.",
        "Alternative spelling of colour.",
        "Nonstandard spelling of you.",
        "Standard form of sanitary napkin.",
        "UK standard form of pajamas.",
        "US form of color.",
        "Commonwealth form of color.",
        "Alternative letter-case form of Democratic.",
        "A small dog.",
        "British",
        "British spelling",
        "British spelling of",
        "Misspelling of British spelling of color.",
    ] {
        assert_eq!(
            read_definition(definition),
            SpellingTemplate::NoCandidate,
            "{definition}"
        );
    }

    // Oxford labels open a "form of" head.
    for definition in [
        "Oxford British English form of baptize.",
        "Oxford British form of baptize.",
        "Non-Oxford British English standard form of baptize.",
        "UK and Oxford British English form of baptize",
    ] {
        assert_eq!(
            spelling_target(definition),
            Some((SpellingHead::OxfordForm, "baptize")),
            "{definition}"
        );
    }
}

#[test]
fn knowledge_wiktextract_mapping_spelling_template_oxford_form_condition() {
    // Feature 027 FR-001: "form of" passes only for -ise/-ize and -yse/-yze.
    for (headword, target) in [
        ("baptise", "baptize"),
        ("baptize", "baptise"),
        ("fractionalisation", "fractionalization"),
        ("analyse", "analyze"),
        ("unhybridised", "unhybridized"),
        ("Baptise", "baptize"),
    ] {
        assert!(
            oxford_form_condition(headword, target),
            "{headword} → {target}"
        );
    }
    for (headword, target) in [
        // Also differs in our/or.
        ("vapourize", "vaporize"),
        ("vapourise", "vaporize"),
        // Equal match keys.
        ("baptize", "baptize"),
        ("Baptize", "baptize"),
        // A z not after i or y, and an unrelated word.
        ("gase", "gaze"),
        ("baptise", "baptism"),
        // A word that normalization rejects.
        ("baptise", " "),
    ] {
        assert!(
            !oxford_form_condition(headword, target),
            "{headword} → {target}"
        );
    }
}

/// The spelling link of feature 027 for one sense of `headword`, with
/// `alt_of` items given by their words (`None` for an item without a word).
fn spelling(
    definition: &str,
    headword: &str,
    alt_of: Option<&[Option<&str>]>,
    tags: &[&str],
) -> SpellingLink {
    let headword = normalize("en", headword).expect("headword normalizes");
    let alt_of = alt_of.map(|words| {
        words
            .iter()
            .map(|word| WiktextractAltOf {
                word: word.map(str::to_owned),
            })
            .collect::<Vec<_>>()
    });
    let tags: Vec<String> = tags.iter().map(|tag| (*tag).to_owned()).collect();
    spelling_link(definition, &headword, alt_of.as_deref(), &tags)
}

/// An accepted target whose match key is its lower-cased display form.
fn spelling_target_of(display_form: &str, rule: &'static str) -> SpellingLink {
    SpellingLink::Target(SpellingTarget {
        display_form: display_form.to_owned(),
        match_key: display_form.to_lowercase(),
        rule,
    })
}

#[test]
fn knowledge_wiktextract_mapping_spelling_link_accepts_both_rules() {
    // Feature 027 FR-001, FR-002: a structured link and a definition alone.
    assert_eq!(
        spelling(
            "US standard spelling of favourite.",
            "favorite",
            Some(&[Some("favourite")]),
            &["US", "standard", "alt-of"],
        ),
        spelling_target_of("favourite", SPELLING_ALT_OF_RULE)
    );
    assert_eq!(
        spelling("US spelling of honor.", "honour", None, &["US"]),
        spelling_target_of("honor", SPELLING_GLOSS_RULE)
    );
    // One name twice, also in another letter case, is one target.
    for names in [
        [Some("favourite"), Some("favourite")],
        [Some("favourite"), Some("Favourite")],
    ] {
        assert_eq!(
            spelling(
                "US standard spelling of favourite.",
                "favorite",
                Some(&names),
                &["US", "alt-of", "countable"],
            ),
            spelling_target_of("favourite", SPELLING_ALT_OF_RULE),
            "{names:?}"
        );
    }
    // The Oxford form of -ise/-ize passes.
    assert_eq!(
        spelling(
            "Oxford British English form of baptize.",
            "baptise",
            None,
            &["UK", "Oxford"],
        ),
        spelling_target_of("baptize", SPELLING_GLOSS_RULE)
    );
}

#[test]
fn knowledge_wiktextract_mapping_spelling_link_structured_link_table() {
    // Feature 027 FR-002 and data-model.md "Structured links".
    let definition = "US standard spelling of favourite.";
    let tags = ["US", "standard", "alt-of"];
    let cases: [(&[Option<&str>], SpellingRefusal); 8] = [
        // An empty list, an item without a word, blank or rejected words,
        // also next to a valid item.
        (&[], SpellingRefusal::MalformedLink),
        (&[None], SpellingRefusal::MalformedLink),
        (&[Some("  ")], SpellingRefusal::MalformedLink),
        (
            &[Some("favourite"), Some("")],
            SpellingRefusal::MalformedLink,
        ),
        (&[Some("favourite"), None], SpellingRefusal::MalformedLink),
        (
            &[Some("favourite"), Some("fav\u{7}")],
            SpellingRefusal::MalformedLink,
        ),
        // Two names.
        (
            &[Some("favourite"), Some("favour")],
            SpellingRefusal::AmbiguousLink,
        ),
        // alt_of names another word than the definition.
        (&[Some("flavour")], SpellingRefusal::TargetMismatch),
    ];
    for (alt_of, refusal) in cases {
        let result = spelling(definition, "favorite", Some(alt_of), &tags);
        assert_eq!(result, SpellingLink::Refused(refusal), "{alt_of:?}");
    }
    // The tag alt-of without the field: the source lost its target.
    assert_eq!(
        spelling(definition, "favorite", None, &tags),
        SpellingLink::Refused(SpellingRefusal::MalformedLink)
    );
    // A malformed item counts before two names.
    assert_eq!(
        spelling(
            definition,
            "favorite",
            Some(&[Some("favourite"), Some("favour"), None]),
            &tags
        ),
        SpellingLink::Refused(SpellingRefusal::MalformedLink)
    );
}

#[test]
fn knowledge_wiktextract_mapping_spelling_link_target_is_the_whole_word() {
    // Feature 027 FR-002: alt_of must name the whole target of the definition.
    assert_eq!(
        spelling(
            "Commonwealth spelling of defense attorney.",
            "defence attorney",
            Some(&[Some("defense")]),
            &["alt-of"],
        ),
        SpellingLink::Refused(SpellingRefusal::TargetMismatch)
    );
    // A target that is a prefix of another word, in either direction.
    assert_eq!(
        spelling(
            "US spelling of colorful.",
            "colourful",
            Some(&[Some("color")]),
            &["US", "alt-of"],
        ),
        SpellingLink::Refused(SpellingRefusal::TargetMismatch)
    );
    assert_eq!(
        spelling(
            "US spelling of color.",
            "colour",
            Some(&[Some("colorful")]),
            &["US", "alt-of"],
        ),
        SpellingLink::Refused(SpellingRefusal::TargetMismatch)
    );
}

#[test]
fn knowledge_wiktextract_mapping_spelling_link_tags() {
    // Feature 027 FR-004 and data-model.md "Tags".
    let recognise = |definition: &str, tags: &[&str]| {
        spelling(definition, "recognise", Some(&[Some("recognize")]), tags)
    };
    // nonstandard passes only when a label names Non-Oxford.
    assert_eq!(
        recognise(
            "Non-Oxford British English standard spelling of recognize.",
            &["UK", "nonstandard", "alt-of", "transitive"],
        ),
        spelling_target_of("recognize", SPELLING_ALT_OF_RULE)
    );
    assert_eq!(
        recognise(
            "UK and Non-Oxford British standard spelling of recognize.",
            &["UK", "nonstandard"],
        ),
        spelling_target_of("recognize", SPELLING_ALT_OF_RULE)
    );
    assert_eq!(
        recognise(
            "British standard spelling of recognize.",
            &["UK", "nonstandard", "alt-of"],
        ),
        SpellingLink::Refused(SpellingRefusal::RefusedTag)
    );
    // Any other tag refuses, also next to accepted ones and tags unknown today.
    for tag in ["obsolete", "misspelling", "alternative", "some-new-tag"] {
        assert_eq!(
            recognise("British spelling of recognize.", &["UK", "alt-of", tag]),
            SpellingLink::Refused(SpellingRefusal::RefusedTag),
            "{tag}"
        );
        assert_eq!(
            spelling("US spelling of honor.", "honour", None, &["US", tag]),
            SpellingLink::Refused(SpellingRefusal::RefusedTag),
            "{tag} without alt_of"
        );
    }
}

#[test]
fn knowledge_wiktextract_mapping_spelling_link_first_refusal_in_counter_order() {
    // Feature 027 FR-004: each candidate gets the first failed check only.
    let refused = |result: SpellingLink| match result {
        SpellingLink::Refused(refusal) => refusal,
        other => panic!("expected a refusal, got {other:?}"),
    };
    // Two names before an unsupported ending (theorise).
    assert_eq!(
        refused(spelling(
            "UK spelling of theorize, particularly",
            "theorise",
            Some(&[Some("theorize"), Some("particularly")]),
            &["obsolete"],
        )),
        SpellingRefusal::AmbiguousLink
    );
    // An unsupported ending before a mismatch and a refused tag.
    assert_eq!(
        refused(spelling(
            "UK spelling of tyre: The rubber covering on a wheel.",
            "tire",
            Some(&[Some("wheel")]),
            &["obsolete"],
        )),
        SpellingRefusal::UnsupportedEnding
    );
    // A mismatch before the Oxford form and a refused tag.
    assert_eq!(
        refused(spelling(
            "Oxford British form of vaporize.",
            "vapourize",
            Some(&[Some("vapour")]),
            &["rare"],
        )),
        SpellingRefusal::TargetMismatch
    );
    // The Oxford form before a refused tag.
    assert_eq!(
        refused(spelling(
            "Oxford British form of vaporize.",
            "vapourize",
            None,
            &["rare"],
        )),
        SpellingRefusal::OxfordForm
    );
    // A refused tag before the same word.
    assert_eq!(
        refused(spelling(
            "UK spelling of Colour.",
            "colour",
            None,
            &["dated"]
        )),
        SpellingRefusal::RefusedTag
    );
    // The same word in another letter case.
    assert_eq!(
        refused(spelling("UK spelling of Colour.", "colour", None, &["UK"])),
        SpellingRefusal::SameWord
    );
}

#[test]
fn knowledge_wiktextract_mapping_spelling_link_no_candidate_and_no_fallback() {
    // Feature 027 FR-004: a sense without a complete head is no candidate,
    // whatever its alt_of and tags.
    for definition in [
        "A small dog.",
        "Dated spelling of colour.",
        "US form of color.",
    ] {
        assert_eq!(
            spelling(definition, "colour", Some(&[]), &["alt-of", "obsolete"]),
            SpellingLink::NoCandidate,
            "{definition}"
        );
    }
    // No refused structured link becomes spelling-gloss/1.
    let definition = "US standard spelling of favourite.";
    let refused_links: [&[Option<&str>]; 5] = [
        &[],
        &[None],
        &[Some(" ")],
        &[Some("favourite"), Some("favour")],
        &[Some("flavour")],
    ];
    for alt_of in refused_links {
        let result = spelling(definition, "favorite", Some(alt_of), &["US"]);
        assert!(
            matches!(result, SpellingLink::Refused(_)),
            "{alt_of:?} gives {result:?}"
        );
    }
}

/// One mapped line of `word` (a noun) with the given senses as JSON objects.
fn map_senses(word: &str, senses: &str) -> (Vec<L0EntrySense>, MappingCounts) {
    let line = parse_line(&format!(
        r#"{{"word":"{word}","lang_code":"en","pos":"noun","senses":[{senses}]}}"#
    ))
    .expect("line decodes");
    let mut counts = MappingCounts::default();
    let senses = map_line(1, &line, &mut counts).entry_senses;
    (senses, counts)
}

#[test]
fn knowledge_wiktextract_mapping_spelling_candidate_on_the_sense() {
    // Feature 027 FR-001: the 025 rule comes first with its rule id; any other
    // sense carries the target of the spelling link as a candidate.
    let (senses, counts) = map_senses(
        "colour",
        r#"{"glosses":["British spelling of color."],"tags":["UK","alt-of","alternative"],
            "alt_of":[{"word":"color"}]},
           {"glosses":["British standard spelling of color."],"tags":["UK","alt-of"],
            "alt_of":[{"word":"color"}]},
           {"glosses":["UK spelling of colorize."],"tags":["UK"]}"#,
    );
    let links: Vec<_> = senses
        .iter()
        .map(|s| {
            (
                s.alternative_of.as_deref(),
                s.alternative_rule,
                s.spelling_candidate.clone(),
            )
        })
        .collect();
    let candidate = |form: &str, rule| {
        Some(SpellingTarget {
            display_form: form.to_owned(),
            match_key: form.to_owned(),
            rule,
        })
    };
    assert_eq!(
        links,
        vec![
            (Some("color"), Some(ALTERNATIVE_OF_RULE), None),
            (None, None, candidate("color", SPELLING_ALT_OF_RULE)),
            (None, None, candidate("colorize", SPELLING_GLOSS_RULE)),
        ]
    );
    assert_eq!(ALTERNATIVE_OF_RULE, "alt-of/1");
    // A target is no refusal; the derived counters belong to the import.
    assert_eq!(counts.entry_senses, 3);
    assert_eq!(
        counts,
        MappingCounts {
            lines: 1,
            entry_senses: 3,
            ..MappingCounts::default()
        }
    );
}

#[test]
fn knowledge_wiktextract_mapping_spelling_refusals_are_counted_once() {
    // Feature 027 FR-004: each refused candidate increments its first failed
    // check; the sense is stored without a link.
    let (senses, counts) = map_senses(
        "colour",
        r#"{"glosses":["UK spelling of color."],"tags":["UK","alt-of"]},
           {"glosses":["UK spelling of color"],"alt_of":[{"word":"color"},{"word":"hue"}]},
           {"glosses":["UK spelling of color: a hue."]},
           {"glosses":["UK standard spelling of color."],"alt_of":[{"word":"hue"}]},
           {"glosses":["Oxford British form of colorize."]},
           {"glosses":["Oxford British spelling of color."],"tags":["obsolete"]},
           {"glosses":["UK spelling of Colour."]},
           {"glosses":["A small dog."],"tags":["obsolete","alt-of"]}"#,
    );
    assert_eq!(senses.len(), 8);
    assert!(senses.iter().all(|s| s.alternative_of.is_none()
        && s.alternative_rule.is_none()
        && s.spelling_candidate.is_none()));
    assert_eq!(
        counts,
        MappingCounts {
            lines: 1,
            entry_senses: 8,
            spelling_malformed_link: 1,
            spelling_ambiguous_link: 1,
            spelling_unsupported_ending: 1,
            spelling_target_mismatch: 1,
            spelling_oxford_form: 1,
            spelling_refused_tag: 1,
            spelling_same_word: 1,
            ..MappingCounts::default()
        }
    );
}

#[test]
fn knowledge_wiktextract_mapping_spelling_keeps_keys_and_base_forms() {
    // Feature 027 FR-006: an ordinary definition changes no counter, and a
    // candidate changes neither the concept key nor the base form.
    let (ordinary, counts) = map_senses(
        "dog",
        r#"{"glosses":["A domesticated canine."]},
           {"glosses":["plural of dog"],"form_of":[{"word":"dogs"}]}"#,
    );
    assert_eq!(
        counts,
        MappingCounts {
            lines: 1,
            entry_senses: 2,
            ..MappingCounts::default()
        }
    );
    assert!(ordinary.iter().all(|s| s.spelling_candidate.is_none()));

    let (senses, _) = map_senses(
        "honours",
        r#"{"glosses":["US spelling of honors."],"tags":["US"],"form_of":[{"word":"honour"}]}"#,
    );
    let honours = &senses[0];
    assert_eq!(
        honours.concept_key,
        format!("honours{SEP}noun{SEP}us spelling of honors.")
    );
    assert_eq!(honours.base_form.as_deref(), Some("honour"));
    assert_eq!(honours.gloss.as_str(), "US spelling of honors.");
    assert_eq!(
        honours.spelling_candidate.as_ref().map(|t| t.rule),
        Some(SPELLING_GLOSS_RULE)
    );
}
