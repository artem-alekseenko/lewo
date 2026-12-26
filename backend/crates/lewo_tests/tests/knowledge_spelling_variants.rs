//! Feature 027 regional spelling variants on real records (T009, FR-006, FR-007,
//! DM-001, SC-003, research.md R4 and R8).
//!
//! The fixture `spelling_pairs.jsonl` holds trimmed English Wiktionary lines
//! (CC BY-SA 4.0) for the nine pairs of the brief and for `enquiry`, `pyjamas`,
//! `colours`, `meter`, `metre` and `standarise`. It is imported under the
//! `lewo_knowledge_import` role twice, under two labels. Each version is
//! activated and ranked, and the logical rows that SC-003 lists, the links with
//! their rules and the report counters of both imports are equal. A link adds no
//! concept key, base form or translation.
//!
//! T010 (AC-US1-001 to AC-US1-005) looks the imported fixture up with native
//! language `ru` through the unchanged lookup. `honour`, `favorite` and `colours`
//! serve the other spelling first, each meaning as the lookup of its own word serves
//! it, and list no structural note of the typed word. `colours` and `grey` keep their
//! own meanings. `defence` and `favourite` give the same result as after an import
//! whose spelling links are removed.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context, Result, ensure};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use knowledge::application::build_queue::build_queue;
use knowledge::application::import_snapshot::{ImportReport, SnapshotDigest, VersionLabel};
use knowledge::application::lookup::{Cue, LookupRequest, LookupResult, Meaning, lookup};
use knowledge::application::ports::KnowledgeSource;
use knowledge::application::registry::SourceRegistry;
use knowledge::domain::language::{LanguageCatalogue, LanguageTag};
use knowledge::domain::provenance::SourceId;
use knowledge::infrastructure::frequency_store::PgQueueStore;
use knowledge::infrastructure::lookup_store::PgLookupStore;
use knowledge::infrastructure::quota_ledger::PgQuotaLedger;
use knowledge::infrastructure::wiktionary_source::WIKTIONARY_SOURCE_ID;
use knowledge::interface::snapshot_import::SnapshotImportRuntime;
use lewo_tests::dictionary_source;
use sha2::{Digest as _, Sha256};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use test_support::{IsolatedDatabase, PostgresTestEnv};

/// Pool whose single session runs as the operator import role.
async fn import_pool(db: &IsolatedDatabase) -> Result<PgPool> {
    PgPoolOptions::new()
        .max_connections(1)
        .after_connect(|connection, _metadata| {
            Box::pin(async move {
                sqlx::query("SET ROLE lewo_knowledge_import")
                    .execute(&mut *connection)
                    .await?;
                Ok(())
            })
        })
        .connect(&db.database_url())
        .await
        .context("connect import role pool")
}

/// The fixture compressed as the import reads it, with the digest of the bytes.
fn spelling_snapshot() -> Result<(Vec<u8>, SnapshotDigest)> {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/wiktextract/spelling_pairs.jsonl");
    let lines = std::fs::read(&path).with_context(|| format!("read {}", path.display()))?;
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder.write_all(&lines)?;
    let snapshot = encoder.finish()?;
    let digest =
        SnapshotDigest::parse_hex(&hex::encode(Sha256::digest(&snapshot))).expect("digest");
    Ok((snapshot, digest))
}

/// Both frequency sources, with Wordfreq values for some words of the fixture and
/// WordNet senses whose glosses equal fixture definitions, so that the build
/// stores queue units and meaning ranks.
async fn seed_frequency_sources(owner: &PgPool) -> Result<()> {
    sqlx::raw_sql(
        "INSERT INTO knowledge.frequency_sources (source_id, source_name, version_label,
             file_digest, licence_spdx, licence_url, change_notice, imported_at)
         VALUES ('wordfreq-en', 'Wordfreq', '3.1.1', pg_catalog.decode(repeat('aa', 32), 'hex'),
                 'CC-BY-SA-4.0', 'https://example.org/wordfreq', 'fixture', now()),
                ('wordnet-3', 'WordNet', '3.0', pg_catalog.decode(repeat('bb', 32), 'hex'),
                 'LicenseRef-WordNet-3.0', 'https://example.org/wordnet', 'fixture', now());
         INSERT INTO knowledge.form_frequencies (source_id, lookup_key, zipf)
         VALUES ('wordfreq-en', 'color', 5.20), ('wordfreq-en', 'colour', 4.90),
                ('wordfreq-en', 'colours', 4.10), ('wordfreq-en', 'honor', 4.80),
                ('wordfreq-en', 'honour', 4.60), ('wordfreq-en', 'favorite', 5.10),
                ('wordfreq-en', 'favourite', 4.70), ('wordfreq-en', 'grey', 4.70),
                ('wordfreq-en', 'gray', 4.50), ('wordfreq-en', 'defence', 4.60);
         INSERT INTO knowledge.sense_counts (source_id, sense_key, lookup_key, pos, gloss,
             tag_count)
         VALUES ('wordnet-3', 'color%1:07:00::', 'color', 'n',
                 'the spectral composition of visible light', 30),
                ('wordnet-3', 'honor%1:26:00::', 'honor', 'n',
                 'a privilege which honors the person experiencing it', 12),
                ('wordnet-3', 'defense%1:04:00::', 'defense', 'n',
                 'an argument in support or justification of something', 9);",
    )
    .execute(owner)
    .await
    .context("seed frequency sources")?;
    Ok(())
}

/// SC-003 logical rows of one version, each table as one text in the stated order,
/// followed by the links with their rules. Identifiers, labels and times are left out.
async fn logical_rows(owner: &PgPool, version: &str) -> Result<Vec<(String, i64, String)>> {
    const TABLES: &[(&str, &str)] = &[
        (
            "l0_entry_senses",
            "SELECT count(*), coalesce(string_agg(row(sense_key, lang, lookup_key, display_form,
                    pos, gloss, concept_key, base_form)::text, E'\\n'
                    ORDER BY sense_key COLLATE \"C\"), '')
               FROM knowledge.l0_entry_senses WHERE source_version_id = $1::uuid",
        ),
        (
            "025 links",
            "SELECT count(*), coalesce(string_agg(row(sense_key, alternative_of)::text, E'\\n'
                    ORDER BY sense_key COLLATE \"C\"), '')
               FROM knowledge.l0_entry_senses
              WHERE source_version_id = $1::uuid AND alternative_rule = 'alt-of/1'",
        ),
        (
            "all links",
            "SELECT count(*), coalesce(string_agg(row(sense_key, alternative_of,
                    alternative_rule)::text, E'\\n' ORDER BY sense_key COLLATE \"C\"), '')
               FROM knowledge.l0_entry_senses
              WHERE source_version_id = $1::uuid AND alternative_of IS NOT NULL",
        ),
        (
            "l0_translations",
            "SELECT count(*), coalesce(string_agg(t.r, E'\\n' ORDER BY t.r COLLATE \"C\"), '')
               FROM (SELECT row(concept_key, lang, lookup_key, display_form, variant_tags,
                            position, search_key, derivation, derived_from)::text AS r
                       FROM knowledge.l0_translations
                      WHERE source_version_id = $1::uuid) t",
        ),
        (
            "queue_units",
            "SELECT count(*), coalesce(string_agg(row(lookup_key, display_form, form_zipf,
                    lemma_zipf, position, folded_into)::text, E'\\n'
                    ORDER BY lookup_key COLLATE \"C\"), '')
               FROM knowledge.queue_units WHERE source_version_id = $1::uuid",
        ),
        (
            "meaning_ranks",
            "SELECT count(*), coalesce(string_agg(t.r, E'\\n' ORDER BY t.r COLLATE \"C\"), '')
               FROM (SELECT row(concept_key, english_key, wordnet_sense_key, tag_count,
                            prefix_rank)::text AS r
                       FROM knowledge.meaning_ranks
                      WHERE source_version_id = $1::uuid) t",
        ),
    ];
    let mut rows = Vec::with_capacity(TABLES.len());
    for (name, sql) in TABLES {
        let (count, text): (i64, String) = sqlx::query_as(*sql)
            .bind(version)
            .fetch_one(owner)
            .await
            .with_context(|| format!("read {name}"))?;
        rows.push(((*name).to_owned(), count, text));
    }
    Ok(rows)
}

/// Imports the fixture under `version_label`, activates and ranks it.
async fn import_activate_rank(
    runtime: &SnapshotImportRuntime,
    queue: &PgQueueStore,
    version_label: &str,
) -> Result<ImportReport> {
    let (snapshot, digest) = spelling_snapshot()?;
    let label = VersionLabel::parse(version_label).expect("valid label");
    let report = runtime
        .import_wiktextract(snapshot.as_slice(), label.clone(), digest, std::io::sink())
        .await
        .with_context(|| format!("import {version_label}"))?;
    runtime
        .activate_wiktextract(&label, std::io::sink())
        .await
        .with_context(|| format!("activate {version_label}"))?;
    let build = build_queue(queue)
        .await
        .with_context(|| format!("rank {version_label}"))?;
    assert_eq!(build.source_version_id, report.source_version_id);
    Ok(report)
}

/// Link of every stored English sense: (word, category, gloss) → (target, rule).
type Links = BTreeMap<(String, String, String), (Option<String>, Option<String>)>;

async fn links(owner: &PgPool, version: &str) -> Result<Links> {
    type Row = (String, String, String, Option<String>, Option<String>);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT display_form, pos, gloss, alternative_of, alternative_rule
           FROM knowledge.l0_entry_senses
          WHERE source_version_id = $1::uuid AND lang = 'en'",
    )
    .bind(version)
    .fetch_all(owner)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(word, pos, gloss, target, rule)| ((word, pos, gloss), (target, rule)))
        .collect())
}

/// (category, concept key, base form, translations of the concept key) of the
/// senses of a word, in line order.
type SenseFacts = Vec<(String, Option<String>, Option<String>, i64)>;

async fn sense_facts(owner: &PgPool, version: &str, word: &str) -> Result<SenseFacts> {
    Ok(sqlx::query_as(
        "SELECT e.pos, e.concept_key, e.base_form,
                (SELECT count(*) FROM knowledge.l0_translations t
                  WHERE t.source_version_id = e.source_version_id
                    AND t.concept_key = e.concept_key)
           FROM knowledge.l0_entry_senses e
          WHERE e.source_version_id = $1::uuid AND e.lang = 'en' AND e.display_form = $2
          ORDER BY e.sense_key COLLATE \"C\"",
    )
    .bind(version)
    .bind(word)
    .fetch_all(owner)
    .await?)
}

#[tokio::test]
async fn knowledge_spelling_variants_link_the_pairs_of_the_brief_deterministically() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("knowledge_spelling_variants")
        .await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    let owner = db.connect_pool().await?;
    seed_frequency_sources(&owner).await?;
    let pool = import_pool(&db).await?;
    let runtime = SnapshotImportRuntime::new(pool.clone());
    let queue = PgQueueStore::new(pool);

    let first = import_activate_rank(&runtime, &queue, "spelling-pairs-1").await?;
    let first_id = hex::encode(first.source_version_id.as_bytes());
    let first_rows = logical_rows(&owner, &first_id).await?;

    // research.md R4: every pair of the brief links with its rule.
    let stored = links(&owner, &first_id).await?;
    let link_of = |word: &str, pos: &str, gloss: &str| {
        stored
            .get(&(word.to_owned(), pos.to_owned(), gloss.to_owned()))
            .cloned()
            .unwrap_or_else(|| panic!("{word} {pos} {gloss:?} is stored"))
    };
    let honour = "British, Canadian, Commonwealth, and Ireland standard spelling of honor.";
    let colour = "Commonwealth and Ireland standard spelling of color.";
    let grey = "Commonwealth standard spelling of gray.";
    let favorite = "US standard spelling of favourite.";
    let expected = [
        ("honour", "noun", honour, "honor", "spelling-gloss/1"),
        ("honour", "verb", honour, "honor", "spelling-gloss/1"),
        (
            "honour",
            "interjection",
            honour,
            "honor",
            "spelling-gloss/1",
        ),
        (
            "organisation",
            "noun",
            "Non-Oxford British English and Australian standard spelling of organization.",
            "organization",
            "spelling-gloss/1",
        ),
        ("colour", "noun", colour, "color", "spelling-gloss/1"),
        ("colour", "adjective", colour, "color", "spelling-gloss/1"),
        ("colour", "verb", colour, "color", "spelling-gloss/1"),
        ("grey", "adjective", grey, "gray", "spelling-gloss/1"),
        ("grey", "verb", grey, "gray", "spelling-gloss/1"),
        ("grey", "noun", grey, "gray", "spelling-gloss/1"),
        (
            "behaviour",
            "noun",
            "British standard spelling of behavior.",
            "behavior",
            "spelling-gloss/1",
        ),
        (
            "realise",
            "verb",
            "Non-Oxford British standard spelling of realize.",
            "realize",
            "spelling-gloss/1",
        ),
        (
            "favorite",
            "adjective",
            favorite,
            "favourite",
            "spelling-alt-of/1",
        ),
        (
            "favorite",
            "noun",
            favorite,
            "favourite",
            "spelling-alt-of/1",
        ),
        (
            "favorite",
            "verb",
            favorite,
            "favourite",
            "spelling-alt-of/1",
        ),
        (
            "kilometer",
            "noun",
            "US spelling of kilometre.",
            "kilometre",
            "spelling-alt-of/1",
        ),
    ];
    for (word, pos, gloss, target, rule) in expected {
        assert_eq!(
            link_of(word, pos, gloss),
            (Some(target.to_owned()), Some(rule.to_owned())),
            "{word} {pos}"
        );
    }
    // A sense of its own beside the link stays without one.
    assert_eq!(
        link_of(
            "grey",
            "adjective",
            "Synonym of coloured (pertaining to the mixed race of black and white)."
        ),
        (None, None)
    );
    // Words with their own translations, `defence` and the refused forms get no link.
    for word in [
        "favourite",
        "kilometre",
        "honor",
        "color",
        "gray",
        "defence",
        "enquiry",
        "pyjamas",
        "standarise",
    ] {
        let linked: Vec<_> = stored
            .iter()
            .filter(|((form, _, _), (target, _))| form == word && target.is_some())
            .collect();
        assert!(linked.is_empty(), "{word} has no link: {linked:?}");
    }

    // A link adds no concept key, base form or translation (FR-006, DM-001).
    let honour_key = |pos: &str| {
        format!(
            "honour\u{1f}{pos}\u{1f}british, canadian, commonwealth, and ireland standard \
             spelling of honor."
        )
    };
    let favorite_key =
        |pos: &str| format!("favorite\u{1f}{pos}\u{1f}us standard spelling of favourite.");
    let fact = |pos: &str, key: String, base: Option<&str>| {
        (pos.to_owned(), Some(key), base.map(str::to_owned), 0)
    };
    assert_eq!(
        sense_facts(&owner, &first_id, "honour").await?,
        vec![
            fact("noun", honour_key("noun"), None),
            fact("verb", honour_key("verb"), None),
            fact("interjection", honour_key("interjection"), None),
        ]
    );
    assert_eq!(
        sense_facts(&owner, &first_id, "favorite").await?,
        vec![
            fact("adjective", favorite_key("adjective"), None),
            fact("noun", favorite_key("noun"), None),
            fact("verb", favorite_key("verb"), None),
        ]
    );
    assert_eq!(
        sense_facts(&owner, &first_id, "colours").await?,
        vec![
            fact(
                "noun",
                "colours\u{1f}noun\u{1f}plural of colour".to_owned(),
                Some("colour")
            ),
            fact(
                "noun",
                "colours\u{1f}noun\u{1f}flag denoting the nationality of a vessel, flown from \
                 the stern."
                    .to_owned(),
                None
            ),
            fact(
                "verb",
                "colours\u{1f}verb\u{1f}third-person singular simple present indicative of \
                 colour"
                    .to_owned(),
                Some("colour")
            ),
        ]
    );

    // A second import of the same file under another label (FR-007, SC-003).
    let second = import_activate_rank(&runtime, &queue, "spelling-pairs-2").await?;
    let second_id = hex::encode(second.source_version_id.as_bytes());
    assert_ne!(first_id, second_id);
    let second_rows = logical_rows(&owner, &second_id).await?;
    assert_eq!(second_rows, first_rows);
    for (name, count, _) in &first_rows {
        assert!(*count > 0, "{name} holds rows");
    }
    assert_eq!(
        (
            second.lines,
            &second.languages,
            &second.dropped,
            &second.derived
        ),
        (
            first.lines,
            &first.languages,
            &first.dropped,
            &first.derived
        )
    );
    // Twelve senses of the pairs link by their definition; the structured links
    // are those of `favorite`, `kilometer` and both of `meter`.
    assert_eq!(
        first.derived,
        [
            ("sr_derived_latin", 0),
            ("spelling_alt_of", 6),
            ("spelling_gloss", 12)
        ]
    );
    Ok(())
}

struct Catalogue;

impl LanguageCatalogue for Catalogue {
    fn contains(&self, tag: &str) -> bool {
        matches!(tag, "en" | "ru")
    }
}

fn lang(tag: &str) -> LanguageTag {
    LanguageTag::parse(tag, &Catalogue).expect("catalogue tag")
}

/// The unchanged lookup over the Wiktionary source of one database, run as the
/// application role.
struct Lookups {
    store: PgLookupStore,
    quota: PgQuotaLedger,
    registry: SourceRegistry,
}

impl Lookups {
    /// Imports and activates the fixture in a new database. Without `links` the
    /// database owner removes every link of rule 5 before activation, which leaves
    /// the rows an import without spelling links gives (DM-001).
    async fn new(
        env: &PostgresTestEnv,
        name: &str,
        links: bool,
    ) -> Result<(Self, IsolatedDatabase)> {
        let db = env.create_isolated_database(name).await?;
        run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
            .await
            .context("apply reviewed migrations")?;
        let runtime = SnapshotImportRuntime::new(import_pool(&db).await?);
        let (snapshot, digest) = spelling_snapshot()?;
        let label = VersionLabel::parse("spelling-pairs-lookup").expect("valid label");
        runtime
            .import_wiktextract(snapshot.as_slice(), label.clone(), digest, std::io::sink())
            .await
            .context("import fixture")?;
        if !links {
            let owner = db.connect_pool().await?;
            let removed = sqlx::query(
                "UPDATE knowledge.l0_entry_senses SET alternative_of = NULL, alternative_rule = NULL
                  WHERE alternative_rule IN ('spelling-alt-of/1', 'spelling-gloss/1')",
            )
            .execute(&owner)
            .await
            .context("remove spelling links")?;
            assert_eq!(
                removed.rows_affected(),
                18,
                "every spelling link is removed"
            );
            owner.close().await;
        }
        runtime
            .activate_wiktextract(&label, std::io::sink())
            .await
            .context("activate fixture")?;
        Ok((Self::connect(&db).await?, db))
    }

    /// Imports and activates `lines` in a new database.
    async fn of_lines(
        env: &PostgresTestEnv,
        name: &str,
        lines: &[String],
    ) -> Result<(Self, IsolatedDatabase, ImportReport)> {
        let db = env.create_isolated_database(name).await?;
        run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
            .await
            .context("apply reviewed migrations")?;
        let runtime = SnapshotImportRuntime::new(import_pool(&db).await?);
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        for line in lines {
            encoder.write_all(line.as_bytes())?;
            encoder.write_all(b"\n")?;
        }
        let snapshot = encoder.finish()?;
        let digest =
            SnapshotDigest::parse_hex(&hex::encode(Sha256::digest(&snapshot))).expect("digest");
        let label = VersionLabel::parse("generated-entries").expect("valid label");
        let report = runtime
            .import_wiktextract(snapshot.as_slice(), label.clone(), digest, std::io::sink())
            .await
            .context("import generated entries")?;
        runtime
            .activate_wiktextract(&label, std::io::sink())
            .await
            .context("activate generated entries")?;
        Ok((Self::connect(&db).await?, db, report))
    }

    /// The lookup over the active version of `db`, run as the application role.
    async fn connect(db: &IsolatedDatabase) -> Result<Self> {
        let pool = PgPoolOptions::new()
            .max_connections(2)
            .after_connect(|connection, _metadata| {
                Box::pin(async move {
                    sqlx::query("SET ROLE lewo_knowledge")
                        .execute(&mut *connection)
                        .await?;
                    Ok(())
                })
            })
            .connect(&db.database_url())
            .await
            .context("connect application role pool")?;
        let source: Arc<dyn KnowledgeSource> = Arc::new(
            dictionary_source::source(pool.clone()).map_err(|e| anyhow::anyhow!("{e:?}"))?,
        );
        let order = [SourceId::parse(WIKTIONARY_SOURCE_ID).map_err(|e| anyhow::anyhow!("{e:?}"))?];
        let registry =
            SourceRegistry::build(&order, &[source]).map_err(|e| anyhow::anyhow!("{e}"))?;
        Ok(Self {
            store: PgLookupStore::new(pool.clone()),
            quota: PgQuotaLedger::new(pool),
            registry,
        })
    }

    /// Looks `form` up with native language `ru`.
    async fn look(&self, form: &str) -> Result<LookupResult> {
        let request = LookupRequest {
            language: lang("en"),
            form: form.to_owned(),
            native_language: lang("ru"),
            requested_languages: vec![lang("ru")],
        };
        lookup(&self.store, &self.quota, &self.registry, &request)
            .await
            .map_err(|e| anyhow::anyhow!("lookup {form}: {e:?}"))
    }
}

/// Whether the cue of `meaning` is a Russian translation.
fn russian_cue(meaning: &Meaning) -> bool {
    matches!(&meaning.cue, Cue::Native { language, .. } if *language == lang("ru"))
}

/// One meaning by its logical identity (data-model.md): word, category and gloss,
/// with its cue and its translations.
type LogicalMeaning = (String, String, String, String, Vec<(String, Vec<String>)>);

fn logical(result: &LookupResult) -> Vec<LogicalMeaning> {
    result
        .meanings
        .iter()
        .map(|m| {
            let cue = match &m.cue {
                Cue::Native { language, text } => format!("{}: {text}", language.as_str()),
                Cue::Gloss(gloss) => gloss.as_str().to_owned(),
            };
            let translations = m
                .translations
                .iter()
                .map(|(tag, views)| {
                    let forms = views.iter().map(|v| v.display_form.clone()).collect();
                    (tag.as_str().to_owned(), forms)
                })
                .collect();
            (
                m.typed.display_form.clone(),
                format!("{:?}", m.category),
                m.gloss_en.as_str().to_owned(),
                cue,
                translations,
            )
        })
        .collect()
}

/// Checks that `typed` serves meanings of `other` first, each exactly as the lookup of
/// `other` serves it, and lists of its own meanings exactly `own`, without any note.
async fn check_fallback(
    lookups: &Lookups,
    typed: &str,
    other: &str,
    own: &[&str],
) -> Result<LookupResult> {
    let result = lookups.look(typed).await?;
    let context = || format!("{typed}: {result:#?}");
    let first = result.meanings.first().with_context(context)?;
    ensure!(
        first.typed.display_form == other && russian_cue(first),
        "a translated meaning of {other} comes first: {}",
        context()
    );
    let served = lookups.look(other).await?;
    for listed in result
        .meanings
        .iter()
        .filter(|m| m.typed.display_form != typed)
    {
        ensure!(
            listed.typed.display_form == other,
            "only {other} is served: {}",
            context()
        );
        let own_view = served
            .meanings
            .iter()
            .find(|m| m.concept_id == listed.concept_id)
            .with_context(|| format!("{other} serves {listed:#?}: {served:#?}"))?;
        ensure!(
            own_view == listed,
            "{other} keeps its own provenance and translations: {}",
            context()
        );
    }
    let typed_glosses: Vec<&str> = result
        .meanings
        .iter()
        .filter(|m| m.typed.display_form == typed)
        .map(|m| m.gloss_en.as_str())
        .collect();
    ensure!(
        typed_glosses == own,
        "own meanings of {typed} and no structural note: {}",
        context()
    );
    Ok(result)
}

#[tokio::test]
async fn knowledge_spelling_variants_serve_the_other_spelling_on_lookup() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let (linked, linked_db) =
        Lookups::new(&env, "knowledge_spelling_variants_lookup", true).await?;

    // AC-US1-001: the meanings of `honor` come first with a Russian cue.
    check_fallback(&linked, "honour", "honor", &[]).await?;
    // AC-US1-002: the structured link of `favorite` serves `favourite`.
    check_fallback(&linked, "favorite", "favourite", &[]).await?;
    // AC-US1-003: `colours` reaches `color` through its base word `colour`, keeps its
    // own flag meaning and lists neither "plural of colour" nor the verb form.
    check_fallback(
        &linked,
        "colours",
        "color",
        &["Flag denoting the nationality of a vessel, flown from the stern."],
    )
    .await?;

    // AC-US1-004: the own meaning of `grey` stays, after the translated meanings of
    // `gray`.
    let grey = check_fallback(
        &linked,
        "grey",
        "gray",
        &["Synonym of coloured (pertaining to the mixed race of black and white)."],
    )
    .await?;
    let own_at = grey
        .meanings
        .iter()
        .position(|m| m.typed.display_form == "grey")
        .context("own meaning of grey")?;
    ensure!(
        grey.meanings
            .iter()
            .skip(own_at)
            .all(|m| m.typed.display_form != "gray" || !russian_cue(m)),
        "every translated meaning of gray precedes the own meaning of grey: {grey:#?}"
    );

    // AC-US1-005 and the target `favourite`: equal to an import without spelling links.
    let (unlinked, unlinked_db) =
        Lookups::new(&env, "knowledge_spelling_variants_unlinked", false).await?;
    for word in ["defence", "favourite"] {
        let with_links = linked.look(word).await?;
        let without_links = unlinked.look(word).await?;
        ensure!(
            !with_links.meanings.is_empty(),
            "{word} has meanings: {with_links:#?}"
        );
        assert_eq!(
            logical(&with_links),
            logical(&without_links),
            "{word} is unchanged by spelling links"
        );
        ensure!(
            with_links
                .meanings
                .iter()
                .all(|m| m.typed.display_form == word),
            "{word} serves only itself: {with_links:#?}"
        );
    }
    // Without links `honour` keeps its own result.
    let honour = unlinked.look("honour").await?;
    ensure!(
        honour
            .meanings
            .iter()
            .all(|m| m.typed.display_form == "honour"),
        "no fallback without links: {honour:#?}"
    );

    linked_db.cleanup().await?;
    unlinked_db.cleanup().await
}

/// Word and gloss of each meaning, sorted: meanings of one word without a
/// translation and with equal support keep no fixed order.
fn sorted_listing(result: &LookupResult) -> Vec<(String, String)> {
    let mut listed: Vec<(String, String)> = result
        .meanings
        .iter()
        .map(|m| (m.typed.display_form.clone(), m.gloss_en.as_str().to_owned()))
        .collect();
    listed.sort();
    listed
}

fn pairs(expected: &[(&str, &str)]) -> Vec<(String, String)> {
    let mut pairs: Vec<(String, String)> = expected
        .iter()
        .map(|(word, gloss)| ((*word).to_owned(), (*gloss).to_owned()))
        .collect();
    pairs.sort();
    pairs
}

/// T011, spec edge cases: spelling links on rows inserted into the active version.
/// Two spellings that name each other end after one step; a chain is not followed
/// to its second step; of four targets only three are tried; a word whose verb has
/// its own Russian translation keeps its result although its noun links.
#[tokio::test]
async fn knowledge_spelling_variants_follow_one_step_to_at_most_three_words() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let (lookups, db) = Lookups::new(&env, "knowledge_spelling_variants_edges", true).await?;
    let operator = import_pool(&db).await?;
    sqlx::query(
        "INSERT INTO knowledge.l0_entry_senses
             (source_version_id, sense_key, lang, lookup_key, display_form, pos, gloss,
              concept_key, alternative_of, alternative_rule)
         SELECT source_version_id, t.key, 'en', t.form, t.form, t.pos, t.gloss, t.concept,
                t.target, t.rule
         FROM knowledge.source_versions,
              (VALUES ('900:s0', 'tyre', 'noun', 'British standard spelling of tire.',
                       'c-tyre', 'tire', 'spelling-gloss/1'),
                      ('901:s0', 'tire', 'noun', 'US standard spelling of tyre.', 'c-tire',
                       'tyre', 'spelling-gloss/1'),
                      ('902:s0', 'storey', 'noun', 'British standard spelling of story.',
                       'c-storey', 'story', 'spelling-gloss/1'),
                      ('903:s0', 'story', 'noun', 'Alternative form of storie.', 'c-story',
                       'storie', 'alt-of/1'),
                      ('904:s0', 'storie', 'noun', 'A floor of a building.', 'c-storie',
                       NULL, NULL),
                      ('905:s0', 'theatre', 'noun', 'British standard spelling of theater.',
                       'c-theatre-1', 'theater', 'spelling-gloss/1'),
                      ('905:s1', 'theatre', 'noun', 'British standard spelling of theatero.',
                       'c-theatre-2', 'theatero', 'spelling-gloss/1'),
                      ('905:s2', 'theatre', 'noun', 'British standard spelling of theatral.',
                       'c-theatre-3', 'theatral', 'spelling-gloss/1'),
                      ('905:s3', 'theatre', 'noun', 'British standard spelling of theatrum.',
                       'c-theatre-4', 'theatrum', 'spelling-gloss/1'),
                      ('906:s0', 'theater', 'noun', 'A playhouse.', 'c-theater', NULL, NULL),
                      ('907:s0', 'theatero', 'noun', 'A stage hall.', 'c-theatero', NULL,
                       NULL),
                      ('908:s0', 'theatral', 'noun', 'A show room.', 'c-theatral', NULL,
                       NULL),
                      ('909:s0', 'theatrum', 'noun', 'An old playhouse.', 'c-theatrum', NULL,
                       NULL),
                      ('910:s0', 'practise', 'noun', 'British standard spelling of practice.',
                       'c-practise-noun', 'practice', 'spelling-gloss/1'),
                      ('910:s1', 'practise', 'verb', 'To do repeatedly to gain skill.',
                       'c-practise-verb', NULL, NULL),
                      ('911:s0', 'practice', 'noun', 'Repetition of an activity.',
                       'c-practice', NULL, NULL))
              AS t (key, form, pos, gloss, concept, target, rule)
         WHERE status = 'active'",
    )
    .execute(&operator)
    .await
    .context("insert linked words")?;
    sqlx::query(
        "INSERT INTO knowledge.l0_translations
             (source_version_id, concept_key, lang, lookup_key, display_form, variant_tags)
         SELECT source_version_id, t.concept, 'ru', t.form, t.form, '{}'
         FROM knowledge.source_versions,
              (VALUES ('c-storie', 'этаж'), ('c-theatrum', 'театр'),
                      ('c-practise-verb', 'упражняться'), ('c-practice', 'практика'))
              AS t (concept, form)
         WHERE status = 'active'",
    )
    .execute(&operator)
    .await
    .context("insert Russian translations")?;
    operator.close().await;

    // Two spellings that name each other: one step is followed, so each lookup ends
    // with the result of the typed word.
    for (typed, gloss) in [
        ("tyre", "British standard spelling of tire."),
        ("tire", "US standard spelling of tyre."),
    ] {
        let found = lookups.look(typed).await?;
        assert_eq!(
            sorted_listing(&found),
            pairs(&[(typed, gloss)]),
            "{found:#?}"
        );
    }

    // A chain `storey` → `story` → `storie`: the second step is not followed, although
    // `story` itself reaches the Russian translation of `storie`.
    let story = lookups.look("story").await?;
    ensure!(
        story
            .meanings
            .first()
            .is_some_and(|m| m.typed.display_form == "storie" && russian_cue(m)),
        "story reaches storie: {story:#?}"
    );
    let storey = lookups.look("storey").await?;
    assert_eq!(
        sorted_listing(&storey),
        pairs(&[("storey", "British standard spelling of story.")]),
        "{storey:#?}"
    );

    // Four targets: the first three have no translation, the fourth is not tried
    // although it has a Russian one.
    let theatrum = lookups.look("theatrum").await?;
    ensure!(
        theatrum.meanings.iter().any(russian_cue),
        "theatrum is translated: {theatrum:#?}"
    );
    let theatre = lookups.look("theatre").await?;
    assert_eq!(
        sorted_listing(&theatre),
        pairs(&[
            ("theatre", "British standard spelling of theater."),
            ("theatre", "British standard spelling of theatero."),
            ("theatre", "British standard spelling of theatral."),
            ("theatre", "British standard spelling of theatrum."),
        ]),
        "{theatre:#?}"
    );

    // The verb of `practise` has its own Russian translation, so the link of its noun
    // is not followed: the translated verb first, then the noun, nothing of `practice`.
    let practise = lookups.look("practise").await?;
    let listed: Vec<(&str, &str)> = practise
        .meanings
        .iter()
        .map(|m| (m.typed.display_form.as_str(), m.gloss_en.as_str()))
        .collect();
    assert_eq!(
        listed,
        [
            ("practise", "To do repeatedly to gain skill."),
            ("practise", "British standard spelling of practice."),
        ],
        "{practise:#?}"
    );
    ensure!(
        russian_cue(&practise.meanings[0]),
        "the verb keeps its own cue: {practise:#?}"
    );

    db.cleanup().await
}

/// One English noun line of `word` with the definition `gloss`, a 025 link to
/// `alt_of` and a Russian `translation` when given.
fn noun_entry(word: &str, gloss: &str, alt_of: Option<&str>, translation: Option<&str>) -> String {
    let alt_of = alt_of.map_or_else(String::new, |target| {
        format!(r#","tags":["alternative"],"alt_of":[{{"word":"{target}"}}]"#)
    });
    let translations = translation.map_or_else(String::new, |form| {
        format!(r#","translations":[{{"code":"ru","word":"{form}"}}]"#)
    });
    format!(
        r#"{{"word":"{word}","lang_code":"en","pos":"noun","senses":[{{"glosses":["{gloss}"]{alt_of}}}]{translations}}}"#
    )
}

/// T012, FR-009 and SC-002 on generated entries. `saber` and `waggon` each have a
/// spelling definition on an earlier line than their 025 links. Before the new
/// entries `sabre` and `wagon` exist, the definition names no word of the file. Once
/// they exist, a link to `sabre` would come before the translated `lightsaber`, and
/// a link to `wagon` would push `wagonload`, the only translated one of three 025
/// targets, to the fourth place. The import stores neither link, and lookup serves
/// the same meanings and translations as before the new entries existed.
#[tokio::test]
async fn knowledge_spelling_variants_keep_translated_025_targets_served() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let alternative = |target: &str| format!("Alternative form of {target}.");
    let mut lines = vec![
        noun_entry(
            "lightsaber",
            "A fictional sword of light.",
            None,
            Some("световой меч"),
        ),
        noun_entry("saber", "US standard spelling of sabre.", None, None),
        noun_entry(
            "saber",
            &alternative("lightsaber"),
            Some("lightsaber"),
            None,
        ),
        noun_entry("waggon", "British standard spelling of wagon.", None, None),
        noun_entry("waggon", &alternative("wagoner"), Some("wagoner"), None),
        noun_entry("waggon", &alternative("wagonette"), Some("wagonette"), None),
        noun_entry("waggon", &alternative("wagonload"), Some("wagonload"), None),
        noun_entry("wagoner", "A driver of a wagon.", None, None),
        noun_entry("wagonette", "A light horse-drawn carriage.", None, None),
        noun_entry("wagonload", "The load of a wagon.", None, Some("вагон")),
    ];
    let (before, before_db, before_report) =
        Lookups::of_lines(&env, "knowledge_spelling_variants_before", &lines).await?;
    lines.push(noun_entry(
        "sabre",
        "A sword with a curved blade.",
        None,
        Some("сабля"),
    ));
    lines.push(noun_entry("wagon", "A four-wheeled vehicle.", None, None));
    let (after, after_db, after_report) =
        Lookups::of_lines(&env, "knowledge_spelling_variants_after", &lines).await?;

    // Both definitions are candidates: first without a target, then refused by FR-009.
    for (report, missing, existing) in [(&before_report, 2, 0), (&after_report, 0, 2)] {
        for expected in [
            ("spelling_missing_target", missing),
            ("spelling_other_category", 0),
            ("spelling_existing_link", existing),
        ] {
            assert!(
                report.dropped.contains(&expected),
                "{expected:?} in {:?}",
                report.dropped
            );
        }
    }
    let owner = after_db.connect_pool().await?;
    let version = hex::encode(after_report.source_version_id.as_bytes());
    let stored = links(&owner, &version).await?;
    owner.close().await;
    for ((word, _, gloss), link) in &stored {
        let expected = gloss
            .strip_prefix("Alternative form of ")
            .and_then(|rest| rest.strip_suffix('.'))
            .map(|target| (Some(target.to_owned()), Some("alt-of/1".to_owned())));
        assert_eq!(link, &expected.unwrap_or((None, None)), "{word}: {gloss}");
    }

    for (word, target) in [("saber", "lightsaber"), ("waggon", "wagonload")] {
        let was = before.look(word).await?;
        let is = after.look(word).await?;
        ensure!(
            is.meanings
                .first()
                .is_some_and(|m| m.typed.display_form == target && russian_cue(m)),
            "{word} serves the translated {target} first: {is:#?}"
        );
        assert_eq!(logical(&is), logical(&was), "{word} serves what it served");
    }

    before_db.cleanup().await?;
    after_db.cleanup().await
}
