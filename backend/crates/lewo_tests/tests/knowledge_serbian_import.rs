//! Feature 020 Serbian import from snapshot to activation (T017, AC-US2-002,
//! AC-US2-003, DM-003).
//!
//! A snapshot built in the test lists Serbo-Croatian forms with labels and ekavian
//! pairs and one meaning with a Cyrillic form only. Import and activation run as
//! `lewo_knowledge_import`, lookups as `lewo_knowledge`. The stored L0 rows are the
//! expected ones; no stored Serbian row has an excluding label or an ekavian
//! counterpart listed for its meaning. The derived Latin form is found by lookup,
//! keeps its rule and Cyrillic form after a second activation and adds no support.
//!
//! Feature 021 (T007, AC-US2-001, AC-US2-002, DM-001, DM-002): a meaning whose
//! ijekavian and ekavian forms are in two lines loses the ijekavian form and its
//! stored sense; labelled rows keep their labels and the concept keys of rule 2.

use anyhow::{Context, Result, anyhow};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use knowledge::application::activate_version::Activation;
use knowledge::application::import_snapshot::{SnapshotDigest, VersionLabel};
use knowledge::application::lookup::{LookupRequest, LookupResult, Meaning};
use knowledge::domain::language::{LanguageCatalogue, LanguageTag};
use knowledge::domain::provenance::{Derivation, RuleVersion};
use knowledge::domain::sense::SenseStatus;
use knowledge::domain::serbian::ekavian_counterparts;
use knowledge::interface::KnowledgeLookupRuntime;
use knowledge::interface::snapshot_import::SnapshotImportRuntime;
use lewo_tests::dictionary_source;
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use test_support::{IsolatedDatabase, PostgresTestEnv};

const RULE: &str = "sr-cyrl-latn/1";

/// One meaning per labelled case of the data-model.md Serbian rules.
const LINES: [&str; 5] = [
    // `tijelo` alone; another meaning with `telo` and `tijelo`.
    r#"{"word":"body","lang_code":"en","pos":"noun","senses":[{"glosses":["a physical structure"]},{"glosses":["corpse"]}],"translations":[{"code":"sh","word":"tijelo","sense":"a physical structure","tags":["Latin"]},{"code":"sh","word":"telo","sense":"corpse","tags":["Latin"]},{"code":"sh","word":"tijelo","sense":"corpse","tags":["Latin"]}]}"#,
    // `hleb` tagged `Serbia`, `kruh` tagged `Croatia`.
    r#"{"word":"bread","lang_code":"en","pos":"noun","senses":[{"glosses":["baked food"]}],"translations":[{"code":"sh","word":"hleb","tags":["Serbia"]},{"code":"sh","word":"kruh","tags":["Croatia"]}]}"#,
    // `mlijeko` tagged `Ijekavian` and `Serbia`.
    r#"{"word":"dairy","lang_code":"en","pos":"noun","senses":[{"glosses":["milk products"]}],"translations":[{"code":"sh","word":"mlijeko","tags":["Ijekavian","Serbia"]}]}"#,
    // A Cyrillic form only: a derived Latin row follows it.
    r#"{"word":"life","lang_code":"en","pos":"noun","senses":[{"glosses":["being alive"]}],"translations":[{"code":"sh","word":"жѝвот","tags":["Cyrillic"]}]}"#,
    // Ekavian and ijekavian forms of one meaning in both scripts.
    r#"{"word":"milk","lang_code":"en","pos":"noun","senses":[{"glosses":["a white liquid"]}],"translations":[{"code":"sh","word":"mleko","tags":["Latin"]},{"code":"sh","word":"mlijeko","tags":["Latin"]},{"code":"sh","word":"млеко","tags":["Cyrillic","Ekavian"]},{"code":"sh","word":"млијеко","tags":["Cyrillic"]}]}"#,
];

/// Every Serbian L0 row: English word, gloss, language, display form, derivation
/// rule and derived-from form, in meaning and position order.
const L0_ROWS_SQL: &str = "\
SELECT split_part(concept_key, chr(31), 1), split_part(concept_key, chr(31), 3),
       lang, display_form, derivation, derived_from
FROM knowledge.l0_translations
WHERE lang IN ('sr-Cyrl', 'sr-Latn')
ORDER BY concept_key, position";

/// Every Serbian L0 row with its meaning, labels and search key.
const L0_LABELS_SQL: &str = "\
SELECT concept_key, variant_tags, COALESCE(search_key, lookup_key)
FROM knowledge.l0_translations
WHERE lang IN ('sr-Cyrl', 'sr-Latn')";

/// The `sr-Latn` sense of `žìvot` with its status, provenance count, derivation
/// and the version of its provenance.
const DERIVED_SENSE_SQL: &str = "\
SELECT s.sense_id::text, s.status, count(*) OVER (PARTITION BY s.sense_id),
       p.derivation, p.derived_from, v.version_label
FROM knowledge.senses AS s
JOIN knowledge.lexemes AS l ON l.lexeme_id = s.lexeme_id
JOIN knowledge.provenance_entries AS p ON p.record_kind = 'sense' AND p.record_id = s.sense_id
JOIN knowledge.source_versions AS v ON v.source_version_id = p.source_version_id
WHERE l.lang = 'sr-Latn' AND l.display_form = 'žìvot'";

type L0Row = (
    String,
    String,
    String,
    String,
    Option<String>,
    Option<String>,
);

/// sense, status, provenance entries, derivation, derived from, version label.
type DerivedSenseRow = (String, String, i64, Option<String>, Option<String>, String);

struct SerbianCatalogue;

impl LanguageCatalogue for SerbianCatalogue {
    fn contains(&self, tag: &str) -> bool {
        matches!(tag, "en" | "sr-Cyrl" | "sr-Latn")
    }
}

fn lang(tag: &str) -> LanguageTag {
    LanguageTag::parse(tag, &SerbianCatalogue).expect("catalogue tag")
}

fn label(value: &str) -> VersionLabel {
    VersionLabel::parse(value).expect("valid label")
}

fn listed(word: &str, gloss: &str, language: &str, form: &str) -> L0Row {
    (
        word.to_owned(),
        gloss.to_owned(),
        language.to_owned(),
        form.to_owned(),
        None,
        None,
    )
}

/// A gzip snapshot of JSON lines and the SHA-256 of its compressed bytes.
fn gzip_lines(lines: &[&str]) -> Result<(Vec<u8>, SnapshotDigest)> {
    use std::io::Write as _;

    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    for line in lines {
        encoder.write_all(line.as_bytes())?;
        encoder.write_all(b"\n")?;
    }
    let snapshot = encoder.finish()?;
    let digest = SnapshotDigest::parse_hex(&hex::encode(Sha256::digest(&snapshot)))
        .map_err(|e| anyhow!("{e}"))?;
    Ok((snapshot, digest))
}

/// Pool whose sessions first run `set_role`.
async fn role_pool(db: &IsolatedDatabase, set_role: &'static str) -> Result<PgPool> {
    PgPoolOptions::new()
        .max_connections(2)
        .after_connect(move |connection, _metadata| {
            Box::pin(async move {
                sqlx::query(set_role).execute(&mut *connection).await?;
                Ok(())
            })
        })
        .connect(&db.database_url())
        .await
        .with_context(|| format!("connect pool after {set_role}"))
}

fn derivation() -> Option<Derivation> {
    Some(Derivation {
        rule: RuleVersion::parse(RULE).expect("rule version"),
        derived_from: "жѝвот".to_owned(),
    })
}

/// Derivations of the provenance of every sense of `meaning` in `language`.
fn derivations(meaning: &Meaning, language: &str) -> Result<Vec<Vec<Option<Derivation>>>> {
    let views = meaning
        .translations
        .get(&lang(language))
        .with_context(|| format!("no {language} sense: {meaning:#?}"))?;
    Ok(views
        .iter()
        .map(|view| {
            view.provenance
                .iter()
                .map(|entry| entry.derivation.clone())
                .collect()
        })
        .collect())
}

fn only_meaning(result: &LookupResult) -> Result<&Meaning> {
    match result.meanings.as_slice() {
        [meaning] => Ok(meaning),
        _ => Err(anyhow!("one meaning expected: {result:#?}")),
    }
}

struct Harness {
    owner: PgPool,
    import: SnapshotImportRuntime,
    lookups: KnowledgeLookupRuntime,
    _db: IsolatedDatabase,
    /// Declared last: the container outlives the pools and the database.
    _env: PostgresTestEnv,
}

impl Harness {
    async fn start(name: &str) -> Result<Self> {
        let env = PostgresTestEnv::start().await?;
        let db = env.create_isolated_database(name).await?;
        run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
            .await
            .context("apply reviewed migrations")?;
        let owner = db.connect_pool().await?;
        let import =
            SnapshotImportRuntime::new(role_pool(&db, "SET ROLE lewo_knowledge_import").await?);
        let lookups = dictionary_source::lookup_runtime(
            role_pool(&db, "SET ROLE lewo_knowledge").await?,
            None,
        )
        .map_err(|e| anyhow!("{e:?}"))?;
        Ok(Self {
            owner,
            import,
            lookups,
            _db: db,
            _env: env,
        })
    }

    async fn import(&self, version: &str, lines: &[&str]) -> Result<Vec<(&'static str, u64)>> {
        let (snapshot, digest) = gzip_lines(lines)?;
        let report = self
            .import
            .import_wiktextract(snapshot.as_slice(), label(version), digest, std::io::sink())
            .await
            .with_context(|| format!("import {version}"))?;
        Ok(report.dropped.into_iter().chain(report.derived).collect())
    }

    async fn activate(&self, version: &str) -> Result<Activation> {
        self.import
            .activate_wiktextract(&label(version), std::io::sink())
            .await
            .map_err(|e| anyhow!("activate {version}: {e:?}"))
    }

    async fn lookup(&self, typed: &str, form: &str, targets: &[&str]) -> Result<LookupResult> {
        let request = LookupRequest {
            language: lang(typed),
            form: form.to_owned(),
            native_language: lang("sr-Cyrl"),
            requested_languages: targets.iter().map(|tag| lang(tag)).collect(),
        };
        self.lookups
            .lookup(&request)
            .await
            .map_err(|e| anyhow!("lookup {form}: {e:?}"))
    }

    async fn derived_sense(&self) -> Result<Vec<DerivedSenseRow>> {
        Ok(sqlx::query_as(DERIVED_SENSE_SQL)
            .fetch_all(&self.owner)
            .await?)
    }
}

/// AC-US2-002: labels and pairs give the expected rows, and no stored Serbian row
/// has a label that excludes it or an ekavian counterpart listed for its meaning.
#[tokio::test]
async fn knowledge_serbian_import_stores_only_kept_forms() -> Result<()> {
    let harness = Harness::start("knowledge_serbian_import_rows").await?;
    let counts = harness.import("serbian-v1", &LINES).await?;
    for expected in [
        ("sr_out_of_scope_label", 2),
        ("sr_ekavian_pair", 3),
        ("sr_derived_latin", 1),
    ] {
        assert!(counts.contains(&expected), "{expected:?} in {counts:?}");
    }

    let rows: Vec<L0Row> = sqlx::query_as(L0_ROWS_SQL)
        .fetch_all(&harness.owner)
        .await?;
    assert_eq!(
        rows,
        vec![
            listed("body", "a physical structure", "sr-Latn", "tijelo"),
            listed("body", "corpse", "sr-Latn", "telo"),
            listed("bread", "baked food", "sr-Latn", "hleb"),
            listed("life", "being alive", "sr-Cyrl", "жѝвот"),
            (
                "life".to_owned(),
                "being alive".to_owned(),
                "sr-Latn".to_owned(),
                "žìvot".to_owned(),
                Some(RULE.to_owned()),
                Some("жѝвот".to_owned())
            ),
            listed("milk", "a white liquid", "sr-Latn", "mleko"),
            listed("milk", "a white liquid", "sr-Cyrl", "млеко"),
        ]
    );

    let labelled: Vec<(String, Vec<String>, String)> = sqlx::query_as(L0_LABELS_SQL)
        .fetch_all(&harness.owner)
        .await?;
    let has = |tags: &[String], names: &[&str]| tags.iter().any(|t| names.contains(&t.as_str()));
    let keys: Vec<(&str, &str)> = labelled
        .iter()
        .map(|(concept, _, key)| (concept.as_str(), key.as_str()))
        .collect();
    for (concept, tags, key) in &labelled {
        let excluded = has(tags, &["Ijekavian", "Ikavian", "Kajkavian", "Chakavian"])
            || (has(
                tags,
                &[
                    "Croatia",
                    "Croatian",
                    "Bosnia",
                    "Bosnian",
                    "Montenegro",
                    "Montenegrin",
                ],
            ) && !has(tags, &["Ekavian", "Serbia", "Serbian"]));
        assert!(!excluded, "{key} is stored with {tags:?}");
        for counterpart in ekavian_counterparts(key) {
            assert!(
                !keys.contains(&(concept.as_str(), counterpart.as_str())),
                "{key} is stored beside its counterpart {counterpart}"
            );
        }
    }
    Ok(())
}

/// AC-US2-003 and DM-003: the derived form is found by lookup and keeps its rule
/// and Cyrillic form through a second activation, with one source of support.
#[tokio::test]
async fn knowledge_serbian_import_keeps_the_derivation_through_activation() -> Result<()> {
    let harness = Harness::start("knowledge_serbian_import_activation").await?;
    harness.import("serbian-v1", &LINES).await?;
    harness.activate("serbian-v1").await?;

    // The English word serves the derived Latin sense beside its Cyrillic form.
    let life = harness
        .lookup("en", "life", &["sr-Cyrl", "sr-Latn"])
        .await?;
    let meaning = only_meaning(&life)?;
    assert_eq!(derivations(meaning, "sr-Latn")?, vec![vec![derivation()]]);
    assert_eq!(derivations(meaning, "sr-Cyrl")?, vec![vec![None]]);
    assert_eq!(meaning.support_count, 1, "derivation adds no support");

    // The derived form typed in Latin reaches the same meaning.
    let typed = harness
        .lookup("sr-Latn", "žìvot", &["en", "sr-Cyrl"])
        .await?;
    let found = only_meaning(&typed)?;
    assert_eq!(found.concept_id, meaning.concept_id);
    assert_eq!(found.typed.display_form, "žìvot");
    assert_eq!(found.typed.status, SenseStatus::Candidate);
    let typed_derivations: Vec<_> = found
        .typed
        .provenance
        .iter()
        .map(|entry| entry.derivation.clone())
        .collect();
    assert_eq!(typed_derivations, vec![derivation()]);
    assert_eq!(found.support_count, 1);

    let before = harness.derived_sense().await?;
    let [(sense_id, status, entries, rule, from, version)] = before.as_slice() else {
        anyhow::bail!("one provenance entry of the derived sense expected: {before:?}");
    };
    assert_eq!(
        (status.as_str(), *entries, version.as_str()),
        ("candidate", 1, "serbian-v1")
    );
    assert_eq!(
        (rule.as_deref(), from.as_deref()),
        (Some(RULE), Some("жѝвот"))
    );

    // A second version lists the same forms; activation revalidates the sense.
    let reordered: Vec<&str> = LINES.iter().rev().copied().collect();
    harness.import("serbian-v2", &reordered).await?;
    harness.activate("serbian-v2").await?;
    let after = harness.derived_sense().await?;
    assert_eq!(
        after,
        vec![(
            sense_id.clone(),
            "candidate".to_owned(),
            1,
            Some(RULE.to_owned()),
            Some("жѝвот".to_owned()),
            "serbian-v2".to_owned()
        )],
        "the sense keeps its identifier, status, rule and Cyrillic form"
    );

    let life = harness
        .lookup("en", "life", &["sr-Cyrl", "sr-Latn"])
        .await?;
    let meaning = only_meaning(&life)?;
    assert_eq!(derivations(meaning, "sr-Latn")?, vec![vec![derivation()]]);
    assert_eq!(meaning.support_count, 1, "derivation adds no support");
    Ok(())
}

/// Feature 021: the ijekavian form of `milk` in a line of its own.
const MILK_IJEKAVIAN: &str = r#"{"word":"milk","lang_code":"en","pos":"noun","senses":[{"glosses":["a white liquid"]}],"translations":[{"code":"sh","word":"mlijeko","tags":["Latin"]}]}"#;

/// Feature 021: the ekavian forms of the same meaning in another line, labelled.
const MILK_EKAVIAN: &str = r#"{"word":"milk","lang_code":"en","pos":"noun","senses":[{"glosses":["a white liquid"]}],"translations":[{"code":"sh","word":"mleko","tags":["Latin","Ekavian"]},{"code":"sh","word":"млеко","tags":["Cyrillic","Serbia"]}]}"#;

/// Feature 021: a form labelled `Serbian` only.
const BREAD_SERBIAN: &str = r#"{"word":"bread","lang_code":"en","pos":"noun","senses":[{"glosses":["baked food"]}],"translations":[{"code":"sh","word":"hleb","tags":["Serbian"]}]}"#;

/// Serbian L0 rows of one version: concept key, language, display form and labels.
const VERSION_ROWS_SQL: &str = "\
SELECT t.concept_key, t.lang, t.display_form, t.variant_tags
FROM knowledge.l0_translations AS t
JOIN knowledge.source_versions AS v ON v.source_version_id = t.source_version_id
WHERE v.version_label = $1 AND t.lang IN ('sr-Cyrl', 'sr-Latn')
ORDER BY t.concept_key, t.position";

/// Every stored Serbian sense with its status.
const SERBIAN_SENSES_SQL: &str = "\
SELECT l.display_form, s.status
FROM knowledge.senses AS s
JOIN knowledge.lexemes AS l ON l.lexeme_id = s.lexeme_id
WHERE l.lang IN ('sr-Cyrl', 'sr-Latn')
ORDER BY l.display_form";

/// The concept key that rule `wiktextract-mapping/2` gave an English noun sense:
/// form, category and gloss joined by U+001F. Rule 3 changed no part of it.
fn rule_2_key(word: &str, gloss: &str) -> String {
    format!("{word}\u{1F}noun\u{1F}{gloss}")
}

/// Feature 021 AC-US2-001, AC-US2-002, DM-001, DM-002: a meaning whose ijekavian
/// and ekavian forms are in two lines drops the ijekavian form, activation withdraws
/// its stored sense, the labelled rows keep their labels and every kept row keeps the
/// concept key of rule 2.
#[tokio::test]
async fn knowledge_serbian_import_drops_ijekavian_forms_across_lines() -> Result<()> {
    let harness = Harness::start("knowledge_serbian_import_across_lines").await?;

    // Alone in the snapshot, `mlijeko` is kept and its sense is stored by a lookup.
    let counts = harness
        .import("serbian-v1", &[MILK_IJEKAVIAN, BREAD_SERBIAN])
        .await?;
    assert!(
        counts.contains(&("sr_ekavian_pair", 0)),
        "no pair in {counts:?}"
    );
    harness.activate("serbian-v1").await?;
    let milk = harness
        .lookup("en", "milk", &["sr-Cyrl", "sr-Latn"])
        .await?;
    let forms: Vec<_> = only_meaning(&milk)?
        .translations
        .get(&lang("sr-Latn"))
        .context("an sr-Latn sense of milk")?
        .iter()
        .map(|view| view.display_form.as_str())
        .collect();
    assert_eq!(forms, ["mlijeko"]);

    // `mleko` of another line decides the pair of the meaning.
    let counts = harness
        .import("serbian-v2", &[MILK_IJEKAVIAN, BREAD_SERBIAN, MILK_EKAVIAN])
        .await?;
    assert!(
        counts.contains(&("sr_ekavian_pair", 1)),
        "mlijeko counted in {counts:?}"
    );
    let tags = |list: &[&str]| list.iter().map(|&t| t.to_owned()).collect::<Vec<_>>();
    let rows: Vec<(String, String, String, Vec<String>)> = sqlx::query_as(VERSION_ROWS_SQL)
        .bind("serbian-v2")
        .fetch_all(&harness.owner)
        .await?;
    assert_eq!(
        rows,
        vec![
            (
                rule_2_key("bread", "baked food"),
                "sr-Latn".to_owned(),
                "hleb".to_owned(),
                tags(&["Serbian"])
            ),
            (
                rule_2_key("milk", "a white liquid"),
                "sr-Latn".to_owned(),
                "mleko".to_owned(),
                tags(&["Latin", "Ekavian"])
            ),
            (
                rule_2_key("milk", "a white liquid"),
                "sr-Cyrl".to_owned(),
                "млеко".to_owned(),
                tags(&["Cyrillic", "Serbia"])
            ),
        ]
    );

    // Activation withdraws the sense whose only row is dropped, and only that one.
    harness.activate("serbian-v2").await?;
    let senses: Vec<(String, String)> = sqlx::query_as(SERBIAN_SENSES_SQL)
        .fetch_all(&harness.owner)
        .await?;
    assert_eq!(senses, vec![("mlijeko".to_owned(), "withdrawn".to_owned())]);
    let withdrawn: i64 =
        sqlx::query_scalar("SELECT count(*) FROM knowledge.senses WHERE status = 'withdrawn'")
            .fetch_one(&harness.owner)
            .await?;
    assert_eq!(withdrawn, 1, "the withdrawn sense is counted");
    Ok(())
}
