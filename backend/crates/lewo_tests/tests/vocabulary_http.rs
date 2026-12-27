//! Feature 018 vocabulary HTTP routes (T037, US1 scenario 5, AC-US1-003, FM-005).
//!
//! The real `lookupVocabulary`, `createVocabularyEntry`, `getVocabularyEntry`,
//! `confirmVocabularySense` (T048), `listVocabularyEntries` and `deleteVocabularyEntry`
//! (T052) and `listDataSources` (T062) routes run behind the production protected-route
//! controls (trusted proxy, CL-002 GCRA, decode limits) with in-test `language_profile`, `knowledge` and `learning` ports:
//!
//! - with `LEWO_VOCABULARY_ENABLED` off no route state is wired, and both paths answer
//!   `404 not_found`;
//! - an owner without a completed onboarding is refused with `onboarding_incomplete`;
//! - lookup and create responses validate against the generated v1 JSON Schemas and
//!   carry every attribution field;
//! - the detail of a Draft entry offers a sense for its missing language and
//!   confirming it answers a Ready entry;
//! - the list pages by cursor, and a delete answers an empty `204`;
//! - the data source list is exactly the enabled sources of the registry with their
//!   active versions, over in-test ports and over PostgreSQL as `lewo_knowledge`,
//!   followed by the loaded frequency sources of feature 020 (FR-020);
//! - the 61st lookup of one owner within a minute is `429 rate_limited` with
//!   `Retry-After`.

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;

use anyhow::{Context, Result, bail, ensure};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use api_runtime::config::settings::{
    DEFAULT_AUTH_EVENTS_PER_MINUTE, DEFAULT_AUTH_MUTATIONS_PER_MINUTE,
    DEFAULT_AUTH_READS_PER_MINUTE, DEFAULT_PREAUTH_REQUESTS_PER_MINUTE, RateLimitSettings,
    TrustedProxyPeer,
};
use api_runtime::http::decode_limits::DecodeLimits;
use api_runtime::http::rate_limit::GuidedRateLimitState;
use api_runtime::http::router::{
    GuidedRouteControls, router_shell, with_guided_route_controls, with_vocabulary_not_found,
    with_vocabulary_routes,
};
use api_runtime::http::routes::vocabulary::{
    KnowledgeVocabulary, OPERATION_ID_HEADER, OwnerLanguageSet, OwnerLanguageSets,
    SourceAttribution, VOCABULARY_DATA_SOURCES_PATH, VOCABULARY_ENTRIES_PATH,
    VOCABULARY_LOOKUPS_PATH, VocabularyKnowledge, VocabularyRouteState,
};
use api_runtime::http::trusted_proxy::TrustedProxyState;
use api_runtime::http::{CorrelationIdProvider, RequestCorrelationId};
use async_trait::async_trait;
use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use jsonschema::{Draft, Registry, Validator};
use knowledge::application::data_sources::{ActiveSourceStore, data_sources};
use knowledge::application::lookup::{Cue, LookupError, LookupRequest, LookupResult, Meaning};
use knowledge::application::ports::source::{
    KnowledgeSource, PrivacyClass, SourceAnswer, SourceDeclaration, SourceError, SourceKind,
    SourceRequest, StoragePermission,
};
use knowledge::application::registry::SourceRegistry;
use knowledge::domain::concept::ConceptId as KnowledgeConceptId;
use knowledge::domain::language::{LanguageCatalogue, LanguageTag as KnowledgeTag};
use knowledge::domain::lexeme::{LexicalCategory, SubjectType};
use knowledge::domain::provenance::{
    AttributionUrl, Licence, ProvenanceEntry, RuleVersion, RuleVersions, SourceId, SourceVersionId,
};
use knowledge::domain::sense::{Gloss, SenseId as KnowledgeSenseId, SenseStatus};
use knowledge::interface::{
    KnowledgeRuntime, KnowledgeStoreError, SelectedSense, SelectionCheck, SenseDetails, SenseView,
    SourceSummary,
};
use learning::application::outbox::{
    LearningUnitCreatedV1, LearningUnitDeletedV1, LearningUnitSenseConfirmedV1,
};
use learning::application::ports::{
    EntryPosition, EntryRecord, PortUnavailable, SavedEntry, UnitLanguageSetPort, UnitSession,
    UnitStore,
};
use learning::domain::learning_unit::{
    ConceptId, LanguageSetId, LanguageSetSnapshot, LanguageSetVersion, LanguageTag, LearningUnit,
    LearningUnitId, SenseId,
};
use learning::domain::operation::{OperationId, OperationKind, PayloadDigest, VocabularyOperation};
use lewo_tests::dictionary_source;
use serde_json::{Value, json};
use shared_kernel::{ProductUserId, ServerInstant};
use sqlx::postgres::PgPoolOptions;
use test_support::PostgresTestEnv;
use test_support::architecture::find_repo_root;
use tower::ServiceExt;

const CONTRACTS: &str = "contracts/vocabulary/generated/json-schema";
const LOCAL_SCHEME: &str = "json-schema:///";
const LOOKUP_RESULT: &str = "v1/lookup-result.schema.json";
const VOCABULARY_ENTRY: &str = "v1/vocabulary-entry.schema.json";
const VOCABULARY_ENTRY_DETAIL: &str = "v1/vocabulary-entry-detail.schema.json";
const VOCABULARY_ENTRY_LIST: &str = "v1/vocabulary-entry-list.schema.json";
const DATA_SOURCE_LIST: &str = "v1/data-source-list.schema.json";
const API_ERROR: &str = "v1/vocabulary-api-error.schema.json";

const CORRELATION: &str = "00000000-0000-4000-8000-000000000037";
const HMAC_KEY: [u8; 32] = [0x37; 32];
const TRUSTED_PEER: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1));
const CLIENT: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(198, 51, 100, 37)), 443);
const OWNER: ProductUserId = ProductUserId::from_bytes([0x37; 16]);
const SET_ID: LanguageSetId = LanguageSetId::from_bytes([0x5e; 16]);
const SET_VERSION: u64 = 3;
/// Version the Draft entry was created under; it is no longer the current one.
const DRAFT_SET_VERSION: u64 = 2;
const NOW_MICROS: i64 = 1_766_000_000_000_000;

const DOG: [u8; 16] = [0xd0; 16];
const DOG_EN: [u8; 16] = [0x11; 16];
const DOG_RU: [u8; 16] = [0x12; 16];
const DOG_SR: [u8; 16] = [0x13; 16];
const UNIT: [u8; 16] = [0x7a; 16];
/// A second Draft entry, listed after `UNIT`.
const OLDER_UNIT: [u8; 16] = [0x79; 16];
/// Operation already recorded with another payload.
const USED_OPERATION: [u8; 16] = [0xcc; 16];
const DRAFT_ENTRY_PATH: &str = "/api/v1/vocabulary/entries/7a7a7a7a-7a7a-7a7a-7a7a-7a7a7a7a7a7a";

const SOURCE_ID: &str = "wiktionary-en-wiktextract";
const SECOND_SOURCE: &str = "second-dictionary";
const DISABLED_SOURCE: &str = "disabled-dictionary";
/// An enabled source without an active version.
const NOT_ACTIVATED_SOURCE: &str = "not-activated-dictionary";
const LICENCE_URL: &str = "https://creativecommons.org/licenses/by-sa/4.0/";
const CHANGE_NOTICE: &str = "Extracted and normalised by LEWO.";
const ATTRIBUTION_FIELDS: [&str; 6] = [
    "sourceId",
    "sourceName",
    "entryUrl",
    "licenceId",
    "licenceUrl",
    "changeNotice",
];

#[derive(Debug)]
struct FixedCorrelation;

impl CorrelationIdProvider for FixedCorrelation {
    fn next_correlation_id(&self) -> RequestCorrelationId {
        RequestCorrelationId::new(CORRELATION.to_owned()).expect("fixed correlation")
    }
}

/// `language_profile` port: {en, ru, sr-Cyrl} with native `ru`, or no completed onboarding.
struct Sets {
    onboarded: bool,
}

fn learning_tag(value: &str) -> LanguageTag {
    LanguageTag::new(value).expect("language tag")
}

fn language_set(version: LanguageSetVersion) -> LanguageSetSnapshot {
    let languages = vec![
        learning_tag("en"),
        learning_tag("ru"),
        learning_tag("sr-Cyrl"),
    ];
    LanguageSetSnapshot::new(SET_ID, version, languages).expect("language set")
}

#[async_trait]
impl UnitLanguageSetPort for Sets {
    async fn language_set_version(
        &self,
        _owner: ProductUserId,
        id: LanguageSetId,
        version: LanguageSetVersion,
    ) -> Result<Option<LanguageSetSnapshot>, PortUnavailable> {
        Ok((id == SET_ID).then(|| language_set(version)))
    }
}

#[async_trait]
impl OwnerLanguageSets for Sets {
    async fn current(
        &self,
        _owner: ProductUserId,
    ) -> Result<Option<OwnerLanguageSet>, PortUnavailable> {
        if !self.onboarded {
            return Ok(None);
        }
        Ok(Some(OwnerLanguageSet {
            set: language_set(LanguageSetVersion::new(SET_VERSION).expect("version")),
            native_language: learning_tag("ru"),
        }))
    }
}

struct AnyLanguage;

impl LanguageCatalogue for AnyLanguage {
    fn contains(&self, _tag: &str) -> bool {
        true
    }
}

fn knowledge_tag(value: &str) -> KnowledgeTag {
    KnowledgeTag::parse(value, &AnyLanguage).expect("knowledge tag")
}

fn provenance(entry_url: &str) -> ProvenanceEntry {
    let rule = |value: &str| RuleVersion::parse(value).expect("rule version");
    ProvenanceEntry {
        source_id: SourceId::parse(SOURCE_ID).expect("source id"),
        declaration_version: 1,
        source_version_id: SourceVersionId::from_bytes([0x5f; 16]),
        licence: Licence::parse("CC-BY-SA-4.0").expect("licence"),
        attribution_url: AttributionUrl::parse(entry_url).expect("attribution url"),
        retrieved_at: ServerInstant::from_unix_micros(NOW_MICROS),
        rule_versions: RuleVersions {
            normalization: rule("lexeme-normalization/2"),
            mapping: rule("wiktextract-mapping/3"),
            combining: rule("knowledge-combining/1"),
        },
        derivation: None,
    }
}

fn sense(id: [u8; 16], language: &str, form: &str) -> SenseView {
    SenseView {
        sense_id: KnowledgeSenseId::from_bytes(id),
        language: knowledge_tag(language),
        display_form: form.to_owned(),
        status: SenseStatus::Candidate,
        // Wiktextract translations come from the English headword page.
        provenance: vec![provenance("https://en.wiktionary.org/wiki/dog")],
    }
}

fn dog_senses() -> Vec<SenseView> {
    vec![
        sense(DOG_EN, "en", "dog"),
        sense(DOG_SR, "sr-Cyrl", "пас"),
        sense(DOG_RU, "ru", "собака"),
    ]
}

/// `knowledge` port answering one found meaning for any lookup.
struct Knowledge;

#[async_trait]
impl VocabularyKnowledge for Knowledge {
    async fn lookup(&self, _request: &LookupRequest) -> Result<LookupResult, LookupError> {
        let senses = dog_senses();
        let translations = BTreeMap::from([
            (knowledge_tag("sr-Cyrl"), vec![senses[1].clone()]),
            (knowledge_tag("ru"), vec![senses[2].clone()]),
        ]);
        let preselected = BTreeMap::from([
            (
                knowledge_tag("sr-Cyrl"),
                KnowledgeSenseId::from_bytes(DOG_SR),
            ),
            (knowledge_tag("ru"), KnowledgeSenseId::from_bytes(DOG_RU)),
        ]);
        Ok(LookupResult {
            outcome: knowledge::application::ports::store::LookupOutcome::Found,
            meanings: vec![Meaning {
                concept_id: KnowledgeConceptId::from_bytes(DOG),
                subject_type: SubjectType::Word,
                category: Some(LexicalCategory::Noun),
                typed: senses[0].clone(),
                cue: Cue::Native {
                    language: knowledge_tag("ru"),
                    text: "собака".to_owned(),
                },
                gloss_en: Gloss::parse("a domesticated canine").expect("gloss"),
                translations,
                preselected,
                missing_languages: Vec::new(),
                support_count: 1,
            }],
        })
    }

    async fn resolve_selection(
        &self,
        _concept_id: KnowledgeConceptId,
        sense_ids: &[KnowledgeSenseId],
    ) -> Result<SelectionCheck, KnowledgeStoreError> {
        let senses = dog_senses();
        let confirmed = sense_ids
            .iter()
            .map(|id| {
                senses
                    .iter()
                    .find(|sense| sense.sense_id == *id)
                    .map(|sense| SelectedSense {
                        sense_id: sense.sense_id,
                        language: sense.language.as_str().to_owned(),
                    })
            })
            .collect::<Option<Vec<_>>>();
        Ok(confirmed.map_or(SelectionCheck::KnowledgeChanged, SelectionCheck::Confirmed))
    }

    async fn senses_for_concept(
        &self,
        _concept_id: KnowledgeConceptId,
        _languages: &[KnowledgeTag],
    ) -> Result<Vec<SenseView>, KnowledgeStoreError> {
        Ok(dog_senses())
    }

    async fn sense_details(
        &self,
        _concept_id: KnowledgeConceptId,
        sense_id: KnowledgeSenseId,
    ) -> Result<Option<SenseDetails>, KnowledgeStoreError> {
        Ok((sense_id.as_bytes() == &DOG_EN).then(|| SenseDetails {
            gloss_en: Gloss::parse("a domesticated canine").expect("gloss"),
            subject_type: SubjectType::Word,
            category: Some(LexicalCategory::Noun),
        }))
    }

    async fn fill_missing(
        &self,
        _concept_id: KnowledgeConceptId,
        languages: &[KnowledgeTag],
    ) -> Result<Vec<SenseView>, KnowledgeStoreError> {
        let mut senses = dog_senses();
        senses.retain(|sense| languages.contains(&sense.language));
        Ok(senses)
    }

    async fn data_sources(&self) -> Result<Vec<SourceSummary>, KnowledgeStoreError> {
        data_sources(&ActiveVersions, &registry()).await
    }
}

/// A source known by its declaration only.
struct DeclaredSource(SourceDeclaration);

#[async_trait]
impl KnowledgeSource for DeclaredSource {
    fn declaration(&self) -> &SourceDeclaration {
        &self.0
    }

    async fn lookup(&self, _request: &SourceRequest) -> Result<SourceAnswer, SourceError> {
        Err(SourceError::Unavailable)
    }
}

fn declared_source(id: &str) -> Arc<dyn KnowledgeSource> {
    Arc::new(DeclaredSource(SourceDeclaration {
        source_id: SourceId::parse(id).expect("source id"),
        declaration_version: 1,
        licence: Licence::parse("CC-BY-SA-4.0").expect("licence"),
        storage_permission: StoragePermission::Store,
        kind: SourceKind::Dictionary,
        languages: vec!["en".to_owned()],
        privacy_class: PrivacyClass::Local,
        quota: None,
        attribution_template: "https://example.org/{title}".to_owned(),
    }))
}

/// The registry over four available sources; `DISABLED_SOURCE` is not enabled.
fn registry() -> SourceRegistry {
    let available = [
        SOURCE_ID,
        DISABLED_SOURCE,
        NOT_ACTIVATED_SOURCE,
        SECOND_SOURCE,
    ]
    .map(declared_source);
    let enabled = [SECOND_SOURCE, NOT_ACTIVATED_SOURCE, SOURCE_ID].join(",");
    SourceRegistry::from_config(Some(&enabled), &available).expect("registry")
}

/// Active versions of every available source but `NOT_ACTIVATED_SOURCE`.
struct ActiveVersions;

#[async_trait]
impl ActiveSourceStore for ActiveVersions {
    async fn active_sources(&self) -> Result<Vec<SourceSummary>, KnowledgeStoreError> {
        let summary = |id: &str| SourceSummary {
            source_id: SourceId::parse(id).expect("source id"),
            source_name: format!("Name of {id}"),
            active_version_label: format!("{id}-20261201"),
            activated_at: ServerInstant::from_unix_micros(NOW_MICROS),
            licence: Licence::parse("CC-BY-SA-4.0").expect("licence"),
            licence_url: LICENCE_URL.to_owned(),
            change_notice: CHANGE_NOTICE.to_owned(),
        };
        let active = [DISABLED_SOURCE, SOURCE_ID, SECOND_SOURCE];
        Ok(active.map(summary).to_vec())
    }
    /// No frequency source is loaded, which changes nothing in the list.
    async fn frequency_sources(&self) -> Result<Vec<SourceSummary>, KnowledgeStoreError> {
        Ok(Vec::new())
    }
}

/// `learning` store with the one operation record `USED_OPERATION`. It holds the Draft
/// entries `UNIT` and `OLDER_UNIT` with `sr-Cyrl` missing, reachable by id and in the list.
struct Units;

fn draft_entry(id: [u8; 16]) -> EntryRecord {
    EntryRecord {
        unit_id: LearningUnitId::from_bytes(id),
        concept_id: ConceptId::from_bytes(DOG),
        language_set_id: SET_ID,
        language_set_version: LanguageSetVersion::new(DRAFT_SET_VERSION).expect("version"),
        typed_language: learning_tag("en"),
        selections: BTreeMap::from([
            (learning_tag("en"), SenseId::from_bytes(DOG_EN)),
            (learning_tag("ru"), SenseId::from_bytes(DOG_RU)),
        ]),
        created_at: ServerInstant::from_unix_micros(NOW_MICROS),
    }
}

#[async_trait]
impl UnitStore for Units {
    async fn begin(&self, _owner: ProductUserId) -> Result<Box<dyn UnitSession>, PortUnavailable> {
        Ok(Box::new(Session))
    }
}

struct Session;

#[async_trait]
impl UnitSession for Session {
    fn now(&self) -> ServerInstant {
        ServerInstant::from_unix_micros(NOW_MICROS)
    }

    async fn new_unit_id(&mut self) -> Result<LearningUnitId, PortUnavailable> {
        Ok(LearningUnitId::from_bytes(UNIT))
    }

    async fn operation(
        &mut self,
        id: OperationId,
    ) -> Result<Option<VocabularyOperation<Option<SavedEntry>>>, PortUnavailable> {
        Ok((id == OperationId::from_bytes(USED_OPERATION)).then(|| {
            let digest = PayloadDigest([0; 32]);
            VocabularyOperation::record(OWNER, id, OperationKind::Delete, digest, None, self.now())
        }))
    }

    async fn delete_operation(&mut self, _id: OperationId) -> Result<(), PortUnavailable> {
        Ok(())
    }

    async fn unit_by_concept(
        &mut self,
        _concept_id: ConceptId,
    ) -> Result<Option<EntryRecord>, PortUnavailable> {
        Ok(None)
    }

    async fn unit(&mut self, id: LearningUnitId) -> Result<Option<EntryRecord>, PortUnavailable> {
        Ok([UNIT, OLDER_UNIT]
            .into_iter()
            .find(|unit| unit == id.as_bytes())
            .map(draft_entry))
    }

    async fn units_after(
        &mut self,
        after: Option<EntryPosition>,
        limit: u32,
    ) -> Result<Vec<EntryRecord>, PortUnavailable> {
        Ok([UNIT, OLDER_UNIT]
            .into_iter()
            .filter(|unit| after.is_none_or(|after| unit < after.unit_id.as_bytes()))
            .take(limit as usize)
            .map(draft_entry)
            .collect())
    }

    async fn unit_count(&mut self) -> Result<u64, PortUnavailable> {
        Ok(0)
    }

    async fn insert_unit(&mut self, _unit: &LearningUnit) -> Result<(), PortUnavailable> {
        Ok(())
    }

    async fn insert_selection(
        &mut self,
        _unit_id: LearningUnitId,
        _language: &LanguageTag,
        _sense_id: SenseId,
    ) -> Result<(), PortUnavailable> {
        Ok(())
    }

    async fn delete_unit(&mut self, _id: LearningUnitId) -> Result<(), PortUnavailable> {
        Ok(())
    }

    async fn was_deleted(&mut self, _id: LearningUnitId) -> Result<bool, PortUnavailable> {
        Ok(false)
    }

    async fn insert_operation(
        &mut self,
        _operation: &VocabularyOperation<Option<SavedEntry>>,
    ) -> Result<(), PortUnavailable> {
        Ok(())
    }

    async fn insert_audit(
        &mut self,
        _kind: OperationKind,
        _operation_id: OperationId,
        _unit_id: LearningUnitId,
    ) -> Result<(), PortUnavailable> {
        Ok(())
    }

    async fn insert_created_event(
        &mut self,
        _event: &LearningUnitCreatedV1,
    ) -> Result<(), PortUnavailable> {
        Ok(())
    }

    async fn insert_sense_confirmed_event(
        &mut self,
        _event: &LearningUnitSenseConfirmedV1,
    ) -> Result<(), PortUnavailable> {
        Ok(())
    }

    async fn insert_deleted_event(
        &mut self,
        _event: &LearningUnitDeletedV1,
    ) -> Result<(), PortUnavailable> {
        Ok(())
    }

    async fn commit(self: Box<Self>) -> Result<(), PortUnavailable> {
        Ok(())
    }
}

fn route_state(onboarded: bool) -> VocabularyRouteState {
    route_state_over(onboarded, Arc::new(Knowledge))
}

fn route_state_over(
    onboarded: bool,
    knowledge: Arc<dyn VocabularyKnowledge>,
) -> VocabularyRouteState {
    VocabularyRouteState::new(
        Arc::new(Sets { onboarded }),
        knowledge,
        Arc::new(Units),
        BTreeMap::from([(
            SOURCE_ID.to_owned(),
            SourceAttribution {
                source_name: "Wiktionary".to_owned(),
                licence_url: LICENCE_URL.to_owned(),
                change_notice: CHANGE_NOTICE.to_owned(),
            },
        )]),
        Arc::new(FixedCorrelation),
    )
}

/// The composition's router order: shell, protected routes under the CL-002
/// controls, then the vocabulary `not_found` answer. `state` is `None` exactly when
/// `LEWO_VOCABULARY_ENABLED` is off.
fn app(state: Option<VocabularyRouteState>) -> Router {
    let settings = RateLimitSettings {
        authenticated_reads_per_minute: DEFAULT_AUTH_READS_PER_MINUTE,
        authenticated_mutations_per_minute: DEFAULT_AUTH_MUTATIONS_PER_MINUTE,
        authenticated_events_per_minute: DEFAULT_AUTH_EVENTS_PER_MINUTE,
        pre_authenticated_requests_per_minute: DEFAULT_PREAUTH_REQUESTS_PER_MINUTE,
    };
    let controls = GuidedRouteControls {
        trusted_proxy: TrustedProxyState::from_parts(TrustedProxyPeer::Ip(TRUSTED_PEER), HMAC_KEY),
        rate_limits: GuidedRateLimitState::from_settings(&settings),
        decode_limits: DecodeLimits::approved(),
    };
    let protected =
        with_guided_route_controls(with_vocabulary_routes(Router::new(), state), controls);
    with_vocabulary_not_found(router_shell().merge(protected), Arc::new(FixedCorrelation))
}

struct Reply {
    status: StatusCode,
    retry_after: Option<String>,
    cache_control: Option<String>,
    body: Value,
}

async fn post(app: &Router, path: &str, body: &Value) -> Result<Reply> {
    send(app, "POST", path, Body::from(serde_json::to_vec(body)?)).await
}

async fn send(app: &Router, method: &str, path: &str, body: Body) -> Result<Reply> {
    let request = Request::builder()
        .method(method)
        .uri(path)
        .header(header::CONTENT_TYPE, "application/json")
        .body(body)?;
    dispatch(app, request).await
}

async fn delete(app: &Router, path: &str, operation_id: Option<&str>) -> Result<Reply> {
    let mut request = Request::delete(path);
    if let Some(operation_id) = operation_id {
        request = request.header(OPERATION_ID_HEADER, operation_id);
    }
    dispatch(app, request.body(Body::empty())?).await
}

/// Sends `request` as `OWNER`. An empty response body is read as `null`.
async fn dispatch(app: &Router, mut request: Request<Body>) -> Result<Reply> {
    let path = request.uri().path().to_owned();
    request.extensions_mut().insert(ConnectInfo(CLIENT));
    request.extensions_mut().insert(OWNER);
    let response = app.clone().oneshot(request).await?;
    let header_text = |name| {
        response
            .headers()
            .get(name)
            .and_then(|value| value.to_str().ok())
            .map(ToOwned::to_owned)
    };
    let status = response.status();
    let retry_after = header_text(header::RETRY_AFTER);
    let cache_control = header_text(header::CACHE_CONTROL);
    let bytes = response.into_body().collect().await?.to_bytes();
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes)
            .with_context(|| format!("{path} answered {status} with a non-JSON body"))?
    };
    Ok(Reply {
        status,
        retry_after,
        cache_control,
        body,
    })
}

fn lookup_body() -> Value {
    json!({"language": "en", "form": "dog"})
}

fn create_body() -> Value {
    json!({
        "operationId": "0190a6f0-0000-7000-8000-000000000037",
        "languageSetVersion": SET_VERSION,
        "typedLanguage": "en",
        "conceptId": "d0d0d0d0-d0d0-d0d0-d0d0-d0d0d0d0d0d0",
        "selections": {
            "en": "11111111-1111-1111-1111-111111111111",
            "ru": "12121212-1212-1212-1212-121212121212",
            "sr-Cyrl": "13131313-1313-1313-1313-131313131313",
        },
    })
}

#[tokio::test]
async fn vocabulary_http_flag_off_answers_not_found_for_both_routes() -> Result<()> {
    let schemas = Schemas::load()?;
    let app = app(None);
    for (path, body) in [
        (VOCABULARY_LOOKUPS_PATH, lookup_body()),
        (VOCABULARY_ENTRIES_PATH, create_body()),
    ] {
        let reply = post(&app, path, &body).await?;
        ensure!(
            reply.status == StatusCode::NOT_FOUND,
            "{path}: {}",
            reply.body
        );
        ensure!(reply.body["code"] == "not_found", "{path}: {}", reply.body);
        ensure!(reply.cache_control.as_deref() == Some("no-store"), "{path}");
        schemas.check(API_ERROR, &reply.body)?;
    }
    Ok(())
}

#[tokio::test]
async fn vocabulary_http_refuses_incomplete_onboarding() -> Result<()> {
    let schemas = Schemas::load()?;
    let app = app(Some(route_state(false)));
    for (path, body) in [
        (VOCABULARY_LOOKUPS_PATH, lookup_body()),
        (VOCABULARY_ENTRIES_PATH, create_body()),
    ] {
        let reply = post(&app, path, &body).await?;
        ensure!(
            reply.status == StatusCode::CONFLICT,
            "{path}: {}",
            reply.body
        );
        ensure!(
            reply.body["code"] == "onboarding_incomplete",
            "{path}: {}",
            reply.body
        );
        schemas.check(API_ERROR, &reply.body)?;
    }
    Ok(())
}

#[tokio::test]
async fn vocabulary_http_lookup_and_create_match_generated_schemas() -> Result<()> {
    let schemas = Schemas::load()?;
    let app = app(Some(route_state(true)));

    let lookup = post(&app, VOCABULARY_LOOKUPS_PATH, &lookup_body()).await?;
    ensure!(lookup.status == StatusCode::OK, "lookup: {}", lookup.body);
    ensure!(lookup.cache_control.as_deref() == Some("no-store"));
    schemas.check(LOOKUP_RESULT, &lookup.body)?;
    let meaning = &lookup.body["meanings"][0];
    let mut senses = vec![&meaning["typed"]];
    for language in ["ru", "sr-Cyrl"] {
        senses.push(&meaning["translations"][language][0]);
    }
    for sense in senses {
        assert_full_attribution(sense)?;
    }

    let created = post(&app, VOCABULARY_ENTRIES_PATH, &create_body()).await?;
    ensure!(
        created.status == StatusCode::CREATED,
        "create: {}",
        created.body
    );
    ensure!(created.cache_control.as_deref() == Some("no-store"));
    schemas.check(VOCABULARY_ENTRY, &created.body)?;
    ensure!(created.body["status"] == "ready", "{}", created.body);
    for language in ["en", "ru", "sr-Cyrl"] {
        assert_full_attribution(&created.body["selections"][language])?;
    }
    Ok(())
}

fn confirm_body(language: &str, sense_id: &str) -> Value {
    json!({
        "operationId": "0190a6f0-0000-7000-8000-000000000048",
        "language": language,
        "senseId": sense_id,
    })
}

#[tokio::test]
async fn vocabulary_http_draft_detail_offers_a_sense_and_confirm_answers_ready() -> Result<()> {
    let schemas = Schemas::load()?;
    let app = app(Some(route_state(true)));

    let detail = send(&app, "GET", DRAFT_ENTRY_PATH, Body::empty()).await?;
    ensure!(detail.status == StatusCode::OK, "detail: {}", detail.body);
    ensure!(detail.cache_control.as_deref() == Some("no-store"));
    schemas.check(VOCABULARY_ENTRY_DETAIL, &detail.body)?;
    ensure!(detail.body["status"] == "draft", "{}", detail.body);
    ensure!(detail.body["languageSetVersion"] == DRAFT_SET_VERSION);
    ensure!(detail.body["missingLanguages"] == json!(["sr-Cyrl"]));
    ensure!(detail.body["glossEn"] == "a domesticated canine");
    let available = detail.body["availableForMissing"]
        .as_object()
        .context("availableForMissing is not an object")?;
    ensure!(available.keys().eq(["sr-Cyrl"]), "{}", detail.body);
    let offered = &available["sr-Cyrl"][0];
    assert_full_attribution(offered)?;

    let sense_id = offered["senseId"].as_str().context("senseId")?;
    let path = format!("{DRAFT_ENTRY_PATH}/selections");
    let confirmed = post(&app, &path, &confirm_body("sr-Cyrl", sense_id)).await?;
    ensure!(
        confirmed.status == StatusCode::OK,
        "confirm: {}",
        confirmed.body
    );
    ensure!(confirmed.cache_control.as_deref() == Some("no-store"));
    schemas.check(VOCABULARY_ENTRY, &confirmed.body)?;
    ensure!(confirmed.body["status"] == "ready", "{}", confirmed.body);
    ensure!(confirmed.body["missingLanguages"] == json!([]));
    ensure!(confirmed.body["selections"]["sr-Cyrl"]["senseId"] == sense_id);
    Ok(())
}

#[tokio::test]
async fn vocabulary_http_detail_and_confirm_refusals_use_declared_codes() -> Result<()> {
    const SR: &str = "13131313-1313-1313-1313-131313131313";
    const UNKNOWN: &str = "99999999-9999-9999-9999-999999999999";
    let schemas = Schemas::load()?;
    let app = app(Some(route_state(true)));

    for id in [UNKNOWN, "not-a-uuid"] {
        let path = format!("{VOCABULARY_ENTRIES_PATH}/{id}");
        let detail = send(&app, "GET", &path, Body::empty()).await?;
        let confirm = post(
            &app,
            &format!("{path}/selections"),
            &confirm_body("sr-Cyrl", SR),
        )
        .await?;
        for reply in [detail, confirm] {
            ensure!(reply.status == StatusCode::NOT_FOUND, "{}", reply.body);
            ensure!(reply.body["code"] == "not_found", "{}", reply.body);
            schemas.check(API_ERROR, &reply.body)?;
        }
    }

    let path = format!("{DRAFT_ENTRY_PATH}/selections");
    for (body, status, code) in [
        (confirm_body("ru", SR), 422, "language_not_missing"),
        (confirm_body("sr-Cyrl", UNKNOWN), 409, "knowledge_changed"),
        (
            json!({"language": "sr-Cyrl", "senseId": SR}),
            400,
            "invalid_input",
        ),
    ] {
        let reply = post(&app, &path, &body).await?;
        ensure!(reply.status.as_u16() == status, "{code}: {}", reply.body);
        ensure!(reply.body["code"] == code, "{code}: {}", reply.body);
        schemas.check(API_ERROR, &reply.body)?;
    }
    Ok(())
}

#[tokio::test]
async fn vocabulary_http_list_pages_by_cursor_and_rejects_bad_queries() -> Result<()> {
    let schemas = Schemas::load()?;
    let app = app(Some(route_state(true)));

    let mut path = format!("{VOCABULARY_ENTRIES_PATH}?limit=1");
    for (id, has_next) in [
        ("7a7a7a7a-7a7a-7a7a-7a7a-7a7a7a7a7a7a", true),
        ("79797979-7979-7979-7979-797979797979", false),
    ] {
        let page = send(&app, "GET", &path, Body::empty()).await?;
        ensure!(page.status == StatusCode::OK, "list: {}", page.body);
        ensure!(page.cache_control.as_deref() == Some("no-store"));
        schemas.check(VOCABULARY_ENTRY_LIST, &page.body)?;
        let entries = page.body["entries"].as_array().context("entries")?;
        ensure!(entries.len() == 1, "{}", page.body);
        ensure!(entries[0]["entryId"] == id, "{}", page.body);
        ensure!(entries[0]["status"] == "draft", "{}", page.body);
        ensure!(entries[0]["missingLanguages"] == json!(["sr-Cyrl"]));
        let cursor = page.body.get("nextCursor").and_then(Value::as_str);
        ensure!(cursor.is_some() == has_next, "{}", page.body);
        if let Some(cursor) = cursor {
            path = format!("{VOCABULARY_ENTRIES_PATH}?limit=1&cursor={cursor}");
        }
    }

    let all = send(&app, "GET", VOCABULARY_ENTRIES_PATH, Body::empty()).await?;
    ensure!(
        all.body["entries"].as_array().map(Vec::len) == Some(2),
        "{}",
        all.body
    );

    for (query, code) in [
        ("cursor=zz", "invalid_cursor"),
        ("cursor=", "invalid_cursor"),
        ("limit=0", "invalid_input"),
        ("limit=51", "invalid_input"),
        ("limit=ten", "invalid_input"),
    ] {
        let path = format!("{VOCABULARY_ENTRIES_PATH}?{query}");
        let reply = send(&app, "GET", &path, Body::empty()).await?;
        ensure!(reply.status.as_u16() == 400, "{query}: {}", reply.body);
        ensure!(reply.body["code"] == code, "{query}: {}", reply.body);
        schemas.check(API_ERROR, &reply.body)?;
    }
    Ok(())
}

#[tokio::test]
async fn vocabulary_http_delete_answers_empty_204_or_declared_codes() -> Result<()> {
    const OPERATION: Option<&str> = Some("0190a6f0-0000-7000-8000-000000000052");
    let schemas = Schemas::load()?;
    let app = app(Some(route_state(true)));

    let deleted = delete(&app, DRAFT_ENTRY_PATH, OPERATION).await?;
    ensure!(deleted.status.as_u16() == 204, "{}", deleted.body);
    ensure!(deleted.cache_control.as_deref() == Some("no-store"));
    ensure!(deleted.body.is_null(), "{}", deleted.body);

    let unknown = format!("{VOCABULARY_ENTRIES_PATH}/99999999-9999-9999-9999-999999999999");
    let used = Some("cccccccc-cccc-cccc-cccc-cccccccccccc");
    for (path, operation, status, code) in [
        (unknown.as_str(), OPERATION, 404, "not_found"),
        (DRAFT_ENTRY_PATH, used, 409, "operation_conflict"),
        (DRAFT_ENTRY_PATH, None, 400, "invalid_input"),
        (DRAFT_ENTRY_PATH, Some("not-a-uuid"), 400, "invalid_input"),
    ] {
        let reply = delete(&app, path, operation).await?;
        ensure!(reply.status.as_u16() == status, "{code}: {}", reply.body);
        ensure!(reply.body["code"] == code, "{code}: {}", reply.body);
        schemas.check(API_ERROR, &reply.body)?;
    }
    Ok(())
}

/// Contract `SourceSummary` of a source under the shared test licence.
fn source_json(id: &str, name: &str, label: &str, activated_at: &str) -> Value {
    json!({
        "sourceId": id,
        "sourceName": name,
        "activeVersionLabel": label,
        "activatedAt": activated_at,
        "licenceId": "CC-BY-SA-4.0",
        "licenceUrl": LICENCE_URL,
        "changeNotice": CHANGE_NOTICE,
    })
}

/// Asserts that the route lists exactly `expected`, in order.
async fn assert_data_sources(app: &Router, expected: &[Value]) -> Result<()> {
    let reply = send(app, "GET", VOCABULARY_DATA_SOURCES_PATH, Body::empty()).await?;
    ensure!(reply.status == StatusCode::OK, "sources: {}", reply.body);
    ensure!(reply.cache_control.as_deref() == Some("no-store"));
    Schemas::load()?.check(DATA_SOURCE_LIST, &reply.body)?;
    assert_eq!(reply.body, json!({ "sources": expected }));
    Ok(())
}

#[tokio::test]
async fn vocabulary_http_data_sources_are_the_enabled_sources_of_the_registry() -> Result<()> {
    let expected = [SECOND_SOURCE, SOURCE_ID].map(|id| {
        let (name, label) = (format!("Name of {id}"), format!("{id}-20261201"));
        source_json(id, &name, &label, "2025-12-17T19:33:20Z")
    });
    // The list is not personal, so it needs no completed onboarding.
    assert_data_sources(&app(Some(route_state(false))), &expected).await?;

    let flag_off = app(None);
    let off = send(
        &flag_off,
        "GET",
        VOCABULARY_DATA_SOURCES_PATH,
        Body::empty(),
    )
    .await?;
    ensure!(off.status == StatusCode::NOT_FOUND, "{}", off.body);
    Schemas::load()?.check(API_ERROR, &off.body)
}

/// A superseded and an active version of the enabled source, and an active version of
/// a declared source that the default registry does not enable.
const STORED_SOURCES_SQL: &str = "\
INSERT INTO knowledge.source_declarations (source_id, declaration_version, source_name,
    licence_spdx, licence_url, storage_permission, source_kind, privacy_class,
    attribution_entry_url_template, attribution_change_notice, declared_at)
SELECT 'disabled-dictionary', declaration_version, source_name, licence_spdx, licence_url,
    storage_permission, source_kind, privacy_class,
    attribution_entry_url_template, attribution_change_notice, declared_at
FROM knowledge.source_declarations;
INSERT INTO knowledge.source_versions (source_version_id, source_id, declaration_version,
    version_label, file_digest, status, imported_at, activated_at, delete_after)
SELECT uuidv7(), v.source_id, 1, v.label, decode(repeat('ab', 32), 'hex'), v.status, now(),
    v.activated_at::timestamptz, v.delete_after::timestamptz
FROM (VALUES
    ('wiktionary-en-wiktextract', '20261101', 'superseded', '2026-11-05T08:00:00Z',
     '2027-01-04T08:00:00Z'),
    ('wiktionary-en-wiktextract', '20261201', 'active', '2026-12-05T08:00:00Z', NULL),
    ('disabled-dictionary', '20261201', 'active', '2026-12-05T08:00:00Z', NULL)
) AS v (source_id, label, status, activated_at, delete_after)";

/// Both frequency sources of feature 020, loaded after the dictionary was activated.
const STORED_FREQUENCY_SOURCES_SQL: &str = "\
INSERT INTO knowledge.frequency_sources (source_id, source_name, version_label, file_digest,
    licence_spdx, licence_url, change_notice, imported_at)
VALUES
    ('wordnet-3', 'WordNet', '3.0', decode(repeat('cd', 32), 'hex'), 'LicenseRef-WordNet-3.0',
     'https://wordnet.princeton.edu/license-and-commercial-use',
     'Sense counts and definitions of WordNet 3.0.', '2026-12-10T09:00:00Z'),
    ('wordfreq-en', 'Wordfreq', '3.1.1', decode(repeat('ef', 32), 'hex'), 'CC-BY-SA-4.0',
     'https://creativecommons.org/licenses/by-sa/4.0/',
     'Zipf values of the English list large.', '2026-12-10T08:00:00Z')";

/// Contract `SourceSummary` of a loaded frequency source (feature 020 FR-020).
fn frequency_source_json(
    id: &str,
    name: &str,
    label: &str,
    imported_at: &str,
    (licence_id, licence_url, change_notice): (&str, &str, &str),
) -> Value {
    json!({
        "sourceId": id,
        "sourceName": name,
        "activeVersionLabel": label,
        "activatedAt": imported_at,
        "licenceId": licence_id,
        "licenceUrl": licence_url,
        "changeNotice": change_notice,
    })
}

#[tokio::test]
async fn vocabulary_http_data_sources_match_the_stored_registry() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("vocabulary_http").await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .after_connect(|connection, _metadata| {
            Box::pin(async move {
                sqlx::query("SET ROLE lewo_knowledge")
                    .execute(&mut *connection)
                    .await?;
                Ok(())
            })
        })
        .connect(&db.database_url())
        .await?;
    let knowledge = KnowledgeVocabulary {
        lookup: dictionary_source::lookup_runtime(pool.clone(), None)
            .map_err(|e| anyhow::anyhow!("{e:?}"))?,
        runtime: KnowledgeRuntime::new(pool),
    };
    let app = app(Some(route_state_over(true, Arc::new(knowledge))));

    assert_data_sources(&app, &[]).await?;

    let owner = db.connect_pool().await?;
    sqlx::raw_sql(STORED_SOURCES_SQL).execute(&owner).await?;
    let active = source_json(SOURCE_ID, "Wiktionary", "20261201", "2026-12-05T08:00:00Z");
    // No frequency source is loaded yet, so the list is the dictionary sources only.
    assert_data_sources(&app, std::slice::from_ref(&active)).await?;

    // Loaded frequency sources follow the dictionary sources in source id order.
    sqlx::raw_sql(STORED_FREQUENCY_SOURCES_SQL)
        .execute(&owner)
        .await?;
    let wordfreq = frequency_source_json(
        "wordfreq-en",
        "Wordfreq",
        "3.1.1",
        "2026-12-10T08:00:00Z",
        (
            "CC-BY-SA-4.0",
            "https://creativecommons.org/licenses/by-sa/4.0/",
            "Zipf values of the English list large.",
        ),
    );
    let wordnet = frequency_source_json(
        "wordnet-3",
        "WordNet",
        "3.0",
        "2026-12-10T09:00:00Z",
        (
            "LicenseRef-WordNet-3.0",
            "https://wordnet.princeton.edu/license-and-commercial-use",
            "Sense counts and definitions of WordNet 3.0.",
        ),
    );
    assert_data_sources(&app, &[active, wordfreq, wordnet]).await
}

#[tokio::test]
async fn vocabulary_http_61st_lookup_in_a_minute_is_rate_limited() -> Result<()> {
    let schemas = Schemas::load()?;
    let app = app(Some(route_state(true)));
    for attempt in 1..=DEFAULT_AUTH_READS_PER_MINUTE {
        let reply = post(&app, VOCABULARY_LOOKUPS_PATH, &lookup_body()).await?;
        ensure!(
            reply.status == StatusCode::OK,
            "lookup {attempt} must pass: {}",
            reply.body
        );
    }
    let limited = post(&app, VOCABULARY_LOOKUPS_PATH, &lookup_body()).await?;
    ensure!(
        limited.status == StatusCode::TOO_MANY_REQUESTS,
        "61st lookup: {} {}",
        limited.status,
        limited.body
    );
    ensure!(limited.body["code"] == "rate_limited", "{}", limited.body);
    schemas.check(API_ERROR, &limited.body)?;
    let retry_after: u32 = limited
        .retry_after
        .as_deref()
        .context("rate_limited without Retry-After")?
        .parse()
        .context("Retry-After is not delta-seconds")?;
    ensure!((1..=60).contains(&retry_after), "Retry-After {retry_after}");
    Ok(())
}

/// The sense lists one attribution per confirming source with every contract field
/// non-empty.
fn assert_full_attribution(sense: &Value) -> Result<()> {
    let Some(attribution) = sense["attribution"].as_array() else {
        bail!("sense without attribution: {sense}");
    };
    ensure!(!attribution.is_empty(), "empty attribution: {sense}");
    for item in attribution {
        for field in ATTRIBUTION_FIELDS {
            let present = item[field].as_str().is_some_and(|value| !value.is_empty());
            ensure!(present, "attribution field `{field}` missing in {item}");
        }
        ensure!(item["sourceId"] == SOURCE_ID, "{item}");
    }
    Ok(())
}

/// Generated v1 JSON Schemas resolved from a local store only.
struct Schemas {
    registry: Registry<'static>,
    roots: BTreeMap<String, Value>,
}

impl Schemas {
    fn load() -> Result<Self> {
        let dir = find_repo_root()?.join(CONTRACTS);
        let mut roots = BTreeMap::new();
        let mut builder = Registry::new().draft(Draft::Draft202012);
        for entry in std::fs::read_dir(&dir).with_context(|| format!("read {}", dir.display()))? {
            let path = entry?.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
                continue;
            }
            let text = std::fs::read_to_string(&path)?;
            let schema: Value = serde_json::from_str(&text)?;
            let id = schema["$id"]
                .as_str()
                .with_context(|| format!("no `$id` in {}", path.display()))?
                .to_owned();
            let local = absolutize(&schema, &id);
            builder = builder.add(format!("{LOCAL_SCHEME}{id}"), local.clone())?;
            roots.insert(id, local);
        }
        Ok(Self {
            registry: builder.prepare()?,
            roots,
        })
    }

    fn validator(&self, root: &str) -> Result<Validator> {
        let schema = self
            .roots
            .get(root)
            .with_context(|| format!("no schema {root}"))?;
        jsonschema::options()
            .with_draft(Draft::Draft202012)
            .should_validate_formats(true)
            .with_registry(&self.registry)
            .build(schema)
            .map_err(|error| anyhow::anyhow!("compile {root}: {error}"))
    }

    fn check(&self, root: &str, instance: &Value) -> Result<()> {
        let errors: Vec<String> = self
            .validator(root)?
            .iter_errors(instance)
            .map(|error| format!("{}: {error}", error.instance_path()))
            .collect();
        ensure!(errors.is_empty(), "{root} rejects {instance}: {errors:?}");
        Ok(())
    }
}

/// Pin `$id` and every non-fragment `$ref` to the local scheme.
fn absolutize(schema: &Value, id: &str) -> Value {
    let mut value = rewrite_refs(schema);
    if let Value::Object(map) = &mut value {
        map.insert(
            "$id".to_owned(),
            Value::String(format!("{LOCAL_SCHEME}{id}")),
        );
    }
    value
}

fn rewrite_refs(value: &Value) -> Value {
    match value {
        Value::Array(items) => Value::Array(items.iter().map(rewrite_refs).collect()),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, child)| {
                    let child = match (key.as_str(), child) {
                        ("$ref", Value::String(reference)) if !reference.starts_with('#') => {
                            Value::String(format!("{LOCAL_SCHEME}{reference}"))
                        }
                        _ => rewrite_refs(child),
                    };
                    (key.clone(), child)
                })
                .collect(),
        ),
        other => other.clone(),
    }
}
