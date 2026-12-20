//! Vocabulary HTTP adapter (LEWO-018-T036, FR-001, research R9).
//!
//! Exposes contract `lookupVocabulary` (`POST /api/v1/vocabulary/lookups`) and
//! `createVocabularyEntry` (`POST /api/v1/vocabulary/entries`). Bodies are capped at
//! 16 KiB and validated against the v1 request JSON Schemas before decoding. The owner
//! is the [`ProductUserId`] that identity middleware put into the request; CL-002
//! read/mutation quotas are applied by [`crate::http::rate_limit`]. Mounting is gated
//! by [`crate::http::router::with_vocabulary_routes`]. Typed forms are never logged.

use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock};
use std::time::Instant;

use async_trait::async_trait;
use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::{DefaultBodyLimit, Extension, Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, post};
use axum::{Json, Router};
use jsonschema::{Draft, Validator};
use knowledge::application::lookup::{Cue, LookupError, LookupRequest, LookupResult, Meaning};
use knowledge::application::ports::store::LookupOutcome;
use knowledge::domain::concept::ConceptId as KnowledgeConceptId;
use knowledge::domain::language::{LanguageCatalogue, LanguageTag as KnowledgeTag};
use knowledge::domain::sense::SenseId as KnowledgeSenseId;
use knowledge::interface::{
    KnowledgeLookupRuntime, KnowledgeRuntime, KnowledgeStoreError, SelectionCheck, SenseView,
};
use learning::application::ports::{
    EntryRecord, KnowledgeSelectionPort, LanguageSetPort, PortUnavailable, SelectionVerdict,
    ServedSense, UnitStore,
};
use learning::application::save_entry::{SaveEntry, SaveEntryCommand, SaveEntryError};
use learning::domain::learning_unit::{
    ConceptId, LanguageSetSnapshot, LanguageSetVersion, LanguageTag, SenseId,
};
use learning::domain::operation::OperationId;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use shared_kernel::ProductUserId;

use super::language_profile::{format_rfc3339_utc, format_uuid_bytes, parse_uuid_bytes};
use crate::http::auth_middleware::reject_oversized_bearer;
use crate::http::error_envelope::{
    ApiErrorCode, CorrelationIdProvider, RequestCorrelationId, api_error_response,
};
use crate::http::error_map::{VocabularyError, vocabulary_error_response};
use crate::observability::{
    HttpResultClass, ObservabilitySignals, VocabularyOperation, instrument_http,
};

pub const VOCABULARY_LOOKUPS_PATH: &str = "/api/v1/vocabulary/lookups";
pub const VOCABULARY_ENTRIES_PATH: &str = "/api/v1/vocabulary/entries";
/// Every vocabulary operation path; answered by [`vocabulary_not_mounted_routes`].
const VOCABULARY_ANY_PATH: &str = "/api/v1/vocabulary/{*operation}";
/// Spec Ownership and Input Validation: a request body is at most 16 KiB.
const VOCABULARY_REQUEST_MAX_BYTES: usize = 16 * 1024;

/// The owner's current `LanguageSet` and native language, read through the
/// `language_profile` interface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnerLanguageSet {
    pub set: LanguageSetSnapshot,
    pub native_language: LanguageTag,
}

/// Current `LanguageSet` of an owner; `None` while onboarding is incomplete.
#[async_trait]
pub trait OwnerLanguageSets: Send + Sync {
    async fn current(
        &self,
        owner: ProductUserId,
    ) -> Result<Option<OwnerLanguageSet>, PortUnavailable>;
}

/// The `knowledge` operations the vocabulary routes need (T030, T032).
#[async_trait]
pub trait VocabularyKnowledge: Send + Sync {
    async fn lookup(&self, request: &LookupRequest) -> Result<LookupResult, LookupError>;
    async fn resolve_selection(
        &self,
        concept_id: KnowledgeConceptId,
        sense_ids: &[KnowledgeSenseId],
    ) -> Result<SelectionCheck, KnowledgeStoreError>;
    async fn senses_for_concept(
        &self,
        concept_id: KnowledgeConceptId,
        languages: &[KnowledgeTag],
    ) -> Result<Vec<SenseView>, KnowledgeStoreError>;
}

/// The [`KnowledgeLookupRuntime`] and [`KnowledgeRuntime`] facades of `knowledge`.
pub struct KnowledgeVocabulary {
    pub lookup: KnowledgeLookupRuntime,
    pub runtime: KnowledgeRuntime,
}

#[async_trait]
impl VocabularyKnowledge for KnowledgeVocabulary {
    async fn lookup(&self, request: &LookupRequest) -> Result<LookupResult, LookupError> {
        self.lookup.lookup(request).await
    }

    async fn resolve_selection(
        &self,
        concept_id: KnowledgeConceptId,
        sense_ids: &[KnowledgeSenseId],
    ) -> Result<SelectionCheck, KnowledgeStoreError> {
        self.runtime.resolve_selection(concept_id, sense_ids).await
    }

    async fn senses_for_concept(
        &self,
        concept_id: KnowledgeConceptId,
        languages: &[KnowledgeTag],
    ) -> Result<Vec<SenseView>, KnowledgeStoreError> {
        self.runtime.senses_for_concept(concept_id, languages).await
    }
}

/// Display fields of a source's attribution that provenance does not carry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceAttribution {
    pub source_name: String,
    pub licence_url: String,
    pub change_notice: String,
}

/// Wired vocabulary routes for one process.
#[derive(Clone)]
pub struct VocabularyRouteState {
    language_sets: Arc<dyn OwnerLanguageSets>,
    knowledge: Arc<dyn VocabularyKnowledge>,
    units: Arc<dyn UnitStore>,
    sources: Arc<BTreeMap<String, SourceAttribution>>,
    correlation_ids: Arc<dyn CorrelationIdProvider>,
}

impl VocabularyRouteState {
    /// `sources` maps a source id to its attribution display fields.
    #[must_use]
    pub fn new(
        language_sets: Arc<dyn OwnerLanguageSets>,
        knowledge: Arc<dyn VocabularyKnowledge>,
        units: Arc<dyn UnitStore>,
        sources: BTreeMap<String, SourceAttribution>,
        correlation_ids: Arc<dyn CorrelationIdProvider>,
    ) -> Self {
        Self {
            language_sets,
            knowledge,
            units,
            sources: Arc::new(sources),
            correlation_ids,
        }
    }
}

/// Contract `lookupVocabulary` and `createVocabularyEntry` routes.
pub fn vocabulary_routes(state: VocabularyRouteState) -> Router {
    Router::new()
        .route(VOCABULARY_LOOKUPS_PATH, post(lookup_vocabulary))
        .route(VOCABULARY_ENTRIES_PATH, post(create_vocabulary_entry))
        .layer(DefaultBodyLimit::max(VOCABULARY_REQUEST_MAX_BYTES))
        .with_state(state)
        .layer(middleware::from_fn(reject_oversized_bearer))
        .layer(middleware::from_fn(instrument_http))
}

/// Answers every `/api/v1/vocabulary/*` path that no mounted route serves with
/// `404 not_found` and `Cache-Control: no-store`, for any method (research R9).
///
/// Merged next to the static-asset fallback, which would otherwise answer `405`
/// to the `POST` operations while the flag is off.
pub fn vocabulary_not_mounted_routes(correlation_ids: Arc<dyn CorrelationIdProvider>) -> Router {
    Router::new()
        .route(VOCABULARY_ANY_PATH, any(vocabulary_not_found))
        .with_state(correlation_ids)
}

async fn vocabulary_not_found(
    State(correlation_ids): State<Arc<dyn CorrelationIdProvider>>,
    correlation: Option<Extension<RequestCorrelationId>>,
) -> Response {
    let correlation_id = correlation
        .map(|Extension(value)| value)
        .unwrap_or_else(|| correlation_ids.next_correlation_id());
    vocabulary_error_response(VocabularyError::NotFound, &correlation_id)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LookupBody {
    language: String,
    form: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateEntryBody {
    operation_id: String,
    language_set_version: u64,
    typed_language: String,
    concept_id: String,
    selections: BTreeMap<String, String>,
}

async fn lookup_vocabulary(
    State(state): State<VocabularyRouteState>,
    owner: Option<Extension<ProductUserId>>,
    correlation: Option<Extension<RequestCorrelationId>>,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    let correlation_id = request_correlation_id(correlation, &state);
    let Some(Extension(owner)) = owner else {
        return authentication_required(&correlation_id);
    };
    match run_lookup(&state, owner, body).await {
        Ok((mut response, lookup)) => {
            response
                .extensions_mut()
                .insert(VocabularySourceOutcome(lookup));
            response
        }
        Err(error) => vocabulary_error_response(error, &correlation_id),
    }
}

/// Knowledge lookup outcome of a served lookup, read by
/// [`observe_vocabulary_requests`] as the request log's source outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VocabularySourceOutcome(pub LookupOutcome);

/// Records the spec request metrics and exactly one request log per request to a
/// mounted vocabulary operation (018 spec Observability).
///
/// Layered outermost on the protected stack, so requests rejected by
/// authentication, policy, rate-limit or body-limit middleware are recorded too.
/// The outcome is the response's [`ApiErrorCode`]; otherwise `created` for 201 and
/// the closed [`HttpResultClass`] for any other status. Only the path, the
/// response and the correlation id are read: typed forms never reach the record.
pub async fn observe_vocabulary_requests(request: Request, next: Next) -> Response {
    let operation = match request.uri().path() {
        VOCABULARY_LOOKUPS_PATH => VocabularyOperation::Lookup,
        VOCABULARY_ENTRIES_PATH => VocabularyOperation::CreateEntry,
        _ => return next.run(request).await,
    };
    let correlation_id = request.extensions().get::<RequestCorrelationId>().cloned();
    let started = Instant::now();
    let response = next.run(request).await;
    let lookup = response
        .extensions()
        .get::<VocabularySourceOutcome>()
        .map(|outcome| outcome.0);
    ObservabilitySignals::process().record_vocabulary_request(
        operation,
        vocabulary_outcome(&response),
        lookup,
        started.elapsed(),
        correlation_id
            .as_ref()
            .map_or("", RequestCorrelationId::as_str),
    );
    response
}

/// Closed outcome code of a vocabulary response.
#[must_use]
pub fn vocabulary_outcome(response: &Response) -> &'static str {
    if let Some(ApiErrorCode(code)) = response.extensions().get::<ApiErrorCode>() {
        return code;
    }
    match response.status() {
        StatusCode::CREATED => "created",
        status => HttpResultClass::from_status(status).as_str(),
    }
}

async fn run_lookup(
    state: &VocabularyRouteState,
    owner: ProductUserId,
    body: Result<Bytes, BytesRejection>,
) -> Result<(Response, LookupOutcome), VocabularyError> {
    let body: LookupBody = validated(&LOOKUP_REQUEST, body)?;
    let owner_set = state
        .language_sets
        .current(owner)
        .await
        .map_err(|_| VocabularyError::TemporarilyUnavailable)?
        .ok_or(VocabularyError::OnboardingIncomplete)?;
    let catalogue = SetCatalogue(owner_set.set.languages().map(LanguageTag::as_str).collect());
    let tag = |value: &str| KnowledgeTag::parse(value, &catalogue);
    let request = LookupRequest {
        language: tag(&body.language).map_err(|_| VocabularyError::LanguageNotInSet)?,
        form: body.form,
        native_language: tag(owner_set.native_language.as_str())
            .map_err(|_| VocabularyError::TemporarilyUnavailable)?,
        requested_languages: owner_set
            .set
            .languages()
            .map(|language| tag(language.as_str()))
            .collect::<Result<_, _>>()
            .map_err(|_| VocabularyError::TemporarilyUnavailable)?,
    };
    let result = state
        .knowledge
        .lookup(&request)
        .await
        .map_err(|error| match error {
            LookupError::InvalidForm(_) | LookupError::NoTargetLanguage => {
                VocabularyError::InvalidInput
            }
            LookupError::Store(_) => VocabularyError::TemporarilyUnavailable,
        })?;
    let meanings = result
        .meanings
        .iter()
        .map(|meaning| meaning_json(state, meaning))
        .collect::<Result<Vec<_>, VocabularyError>>()?;
    let body = json!({
        "outcome": result.outcome.as_str(),
        "meanings": meanings,
        "languageSetVersion": owner_set.set.version().get(),
    });
    Ok((no_store(StatusCode::OK, body), result.outcome))
}

async fn create_vocabulary_entry(
    State(state): State<VocabularyRouteState>,
    owner: Option<Extension<ProductUserId>>,
    correlation: Option<Extension<RequestCorrelationId>>,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    let correlation_id = request_correlation_id(correlation, &state);
    let Some(Extension(owner)) = owner else {
        return authentication_required(&correlation_id);
    };
    run_create(&state, owner, body)
        .await
        .unwrap_or_else(|error| vocabulary_error_response(error, &correlation_id))
}

async fn run_create(
    state: &VocabularyRouteState,
    owner: ProductUserId,
    body: Result<Bytes, BytesRejection>,
) -> Result<Response, VocabularyError> {
    let body: CreateEntryBody = validated(&CREATE_ENTRY_REQUEST, body)?;
    let invalid = |_| VocabularyError::InvalidInput;
    let uuid = |value: &str| parse_uuid_bytes(value).ok_or(VocabularyError::InvalidInput);
    let selections = body
        .selections
        .iter()
        .map(|(language, sense)| {
            Ok((
                LanguageTag::new(language).map_err(invalid)?,
                SenseId::from_bytes(uuid(sense)?),
            ))
        })
        .collect::<Result<BTreeMap<_, _>, VocabularyError>>()?;
    let command = SaveEntryCommand {
        owner,
        operation_id: OperationId::from_bytes(uuid(&body.operation_id)?),
        language_set_version: LanguageSetVersion::new(body.language_set_version)
            .map_err(invalid)?,
        typed_language: LanguageTag::new(&body.typed_language).map_err(invalid)?,
        concept_id: ConceptId::from_bytes(uuid(&body.concept_id)?),
        selections,
    };
    let current = state
        .language_sets
        .current(owner)
        .await
        .map_err(|_| VocabularyError::TemporarilyUnavailable)?
        .map(|owner_set| owner_set.set);
    let saved = SaveEntry {
        store: state.units.as_ref(),
        language_sets: &FixedSet(current.clone()),
        knowledge: &SelectionAdapter(state.knowledge.as_ref()),
    }
    .execute(&command)
    .await
    .map_err(save_error)?;
    let status = if saved.created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    let body = entry_json(state, &saved.entry, current.as_ref()).await?;
    Ok(no_store(status, body))
}

/// Contract `VocabularyEntry` of a stored unit. Missing languages are those of the
/// current set version when the unit was saved under it.
async fn entry_json(
    state: &VocabularyRouteState,
    entry: &EntryRecord,
    current: Option<&LanguageSetSnapshot>,
) -> Result<Value, VocabularyError> {
    let catalogue = SetCatalogue(entry.selections.keys().map(LanguageTag::as_str).collect());
    let languages = entry
        .selections
        .keys()
        .map(|language| KnowledgeTag::parse(language.as_str(), &catalogue))
        .collect::<Result<Vec<_>, _>>()
        .map_err(unavailable)?;
    let concept_id = KnowledgeConceptId::from_bytes(*entry.concept_id.as_bytes());
    let senses = state
        .knowledge
        .senses_for_concept(concept_id, &languages)
        .await
        .map_err(unavailable)?;
    let mut selections = serde_json::Map::new();
    for (language, sense_id) in &entry.selections {
        let sense = senses
            .iter()
            .find(|sense| sense.sense_id.as_bytes() == sense_id.as_bytes())
            .ok_or(VocabularyError::TemporarilyUnavailable)?;
        selections.insert(language.as_str().to_owned(), sense_json(state, sense)?);
    }
    let missing: Vec<&str> = current
        .filter(|set| set.version() == entry.language_set_version)
        .into_iter()
        .flat_map(LanguageSetSnapshot::languages)
        .filter(|language| !entry.selections.contains_key(*language))
        .map(LanguageTag::as_str)
        .collect();
    Ok(json!({
        "entryId": format_uuid_bytes(entry.unit_id.as_bytes()),
        "conceptId": format_uuid_bytes(entry.concept_id.as_bytes()),
        "status": if missing.is_empty() { "ready" } else { "draft" },
        "languageSetVersion": entry.language_set_version.get(),
        "typedLanguage": entry.typed_language.as_str(),
        "selections": selections,
        "missingLanguages": missing,
        "createdAt": format_rfc3339_utc(entry.created_at).map_err(unavailable)?,
    }))
}

/// Contract `Meaning` of one looked-up concept.
fn meaning_json(state: &VocabularyRouteState, meaning: &Meaning) -> Result<Value, VocabularyError> {
    let cue = match &meaning.cue {
        Cue::Native { language, text } => json!({"language": language.as_str(), "text": text}),
        Cue::Gloss(gloss) => json!({"language": "en", "text": gloss.as_str()}),
    };
    let mut translations = serde_json::Map::new();
    for (language, senses) in &meaning.translations {
        let views = senses.iter().map(|sense| sense_json(state, sense));
        translations.insert(
            language.as_str().to_owned(),
            views.collect::<Result<_, _>>()?,
        );
    }
    let preselected: serde_json::Map<_, _> = meaning
        .preselected
        .iter()
        .map(|(language, sense)| {
            let id = format_uuid_bytes(sense.as_bytes());
            (language.as_str().to_owned(), Value::String(id))
        })
        .collect();
    let missing: Vec<&str> = meaning
        .missing_languages
        .iter()
        .map(KnowledgeTag::as_str)
        .collect();
    Ok(json!({
        "conceptId": format_uuid_bytes(meaning.concept_id.as_bytes()),
        "subjectType": meaning.subject_type.as_str(),
        "lexicalCategory": meaning.category.map_or("other", |category| category.as_str()),
        "typed": sense_json(state, &meaning.typed)?,
        "cue": cue,
        "glossEn": meaning.gloss_en.as_str(),
        "translations": translations,
        "preselected": preselected,
        "missingLanguages": missing,
        "supportCount": meaning.support_count,
    }))
}

/// Contract `SenseView` with one `Attribution` per confirming source.
fn sense_json(state: &VocabularyRouteState, sense: &SenseView) -> Result<Value, VocabularyError> {
    let attribution = sense
        .provenance
        .iter()
        .map(|entry| {
            let source = state
                .sources
                .get(entry.source_id.as_str())
                .ok_or(VocabularyError::TemporarilyUnavailable)?;
            Ok(json!({
                "sourceId": entry.source_id.as_str(),
                "sourceName": source.source_name,
                "entryUrl": entry.attribution_url.as_str(),
                "licenceId": entry.licence.as_str(),
                "licenceUrl": source.licence_url,
                "changeNotice": source.change_notice,
            }))
        })
        .collect::<Result<Vec<_>, VocabularyError>>()?;
    Ok(json!({
        "senseId": format_uuid_bytes(sense.sense_id.as_bytes()),
        "language": sense.language.as_str(),
        "displayForm": sense.display_form,
        "status": sense.status.as_str(),
        "attribution": attribution,
    }))
}

fn unavailable<E>(_: E) -> VocabularyError {
    VocabularyError::TemporarilyUnavailable
}

const fn save_error(error: SaveEntryError) -> VocabularyError {
    match error {
        SaveEntryError::OnboardingIncomplete => VocabularyError::OnboardingIncomplete,
        SaveEntryError::OperationConflict => VocabularyError::OperationConflict,
        SaveEntryError::LanguageSetChanged => VocabularyError::LanguageSetChanged,
        SaveEntryError::LanguageNotInSet => VocabularyError::LanguageNotInSet,
        SaveEntryError::NoTranslations => VocabularyError::NoTranslations,
        SaveEntryError::KnowledgeChanged => VocabularyError::KnowledgeChanged,
        SaveEntryError::VocabularyLimitReached => VocabularyError::VocabularyLimitReached,
        SaveEntryError::Unavailable => VocabularyError::TemporarilyUnavailable,
    }
}

/// Languages of the owner's set (or of a stored unit) as the knowledge catalogue.
struct SetCatalogue<'a>(Vec<&'a str>);

impl LanguageCatalogue for SetCatalogue<'_> {
    fn contains(&self, tag: &str) -> bool {
        self.0.contains(&tag)
    }
}

/// `language_profile` port answering with the set read once for this request.
struct FixedSet(Option<LanguageSetSnapshot>);

#[async_trait]
impl LanguageSetPort for FixedSet {
    async fn current_language_set(
        &self,
        _owner: ProductUserId,
    ) -> Result<Option<LanguageSetSnapshot>, PortUnavailable> {
        Ok(self.0.clone())
    }
}

/// `learning` selection port over the `knowledge` interface (FR-004).
struct SelectionAdapter<'a>(&'a dyn VocabularyKnowledge);

#[async_trait]
impl KnowledgeSelectionPort for SelectionAdapter<'_> {
    async fn resolve_selection(
        &self,
        concept_id: ConceptId,
        sense_ids: &[SenseId],
    ) -> Result<SelectionVerdict, PortUnavailable> {
        let ids: Vec<KnowledgeSenseId> = sense_ids
            .iter()
            .map(|id| KnowledgeSenseId::from_bytes(*id.as_bytes()))
            .collect();
        let check = self
            .0
            .resolve_selection(KnowledgeConceptId::from_bytes(*concept_id.as_bytes()), &ids)
            .await
            .map_err(|_| PortUnavailable)?;
        Ok(match check {
            SelectionCheck::Confirmed(senses) => SelectionVerdict::Served(
                senses
                    .into_iter()
                    .map(|sense| ServedSense {
                        sense_id: SenseId::from_bytes(*sense.sense_id.as_bytes()),
                        language: sense.language,
                    })
                    .collect(),
            ),
            SelectionCheck::KnowledgeChanged => SelectionVerdict::KnowledgeChanged,
        })
    }
}

static LOOKUP_REQUEST: LazyLock<Validator> = LazyLock::new(|| {
    compile(&json!({
        "type": "object",
        "properties": {
            "language": LANGUAGE_TAG.clone(),
            "form": {"type": "string", "minLength": 1, "maxLength": 100},
            "operationId": UUID.clone(),
        },
        "required": ["language", "form"],
        "unevaluatedProperties": {"not": {}},
    }))
});

static CREATE_ENTRY_REQUEST: LazyLock<Validator> = LazyLock::new(|| {
    compile(&json!({
        "type": "object",
        "properties": {
            "operationId": UUID.clone(),
            "languageSetVersion": {"type": "integer", "minimum": 0, "maximum": 4_294_967_295_u64},
            "typedLanguage": LANGUAGE_TAG.clone(),
            "conceptId": UUID.clone(),
            "selections": {
                "type": "object",
                "properties": {},
                "unevaluatedProperties": UUID.clone(),
                "maxProperties": 7,
            },
        },
        "required": ["operationId", "languageSetVersion", "typedLanguage", "conceptId", "selections"],
        "unevaluatedProperties": {"not": {}},
    }))
});

static LANGUAGE_TAG: LazyLock<Value> =
    LazyLock::new(|| json!({"type": "string", "minLength": 2, "maxLength": 35}));
static UUID: LazyLock<Value> = LazyLock::new(|| json!({"type": "string", "format": "uuid"}));

/// Mirrors of the generated v1 request schemas; the image build has no `specs/`.
fn compile(schema: &Value) -> Validator {
    jsonschema::options()
        .with_draft(Draft::Draft202012)
        .should_validate_formats(true)
        .build(schema)
        .expect("vocabulary request schemas are static and valid")
}

/// Bounded body → JSON → schema-valid → typed request, else `invalid_input`.
fn validated<T: DeserializeOwned>(
    schema: &Validator,
    body: Result<Bytes, BytesRejection>,
) -> Result<T, VocabularyError> {
    let bytes = body.map_err(|_| VocabularyError::InvalidInput)?;
    let value: Value = serde_json::from_slice(&bytes).map_err(|_| VocabularyError::InvalidInput)?;
    if !schema.is_valid(&value) {
        return Err(VocabularyError::InvalidInput);
    }
    serde_json::from_value(value).map_err(|_| VocabularyError::InvalidInput)
}

fn no_store(status: StatusCode, body: Value) -> Response {
    let mut response = (status, Json(body)).into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

fn request_correlation_id(
    correlation: Option<Extension<RequestCorrelationId>>,
    state: &VocabularyRouteState,
) -> RequestCorrelationId {
    correlation
        .map(|Extension(value)| value)
        .unwrap_or_else(|| state.correlation_ids.next_correlation_id())
}

fn authentication_required(correlation_id: &RequestCorrelationId) -> Response {
    api_error_response(
        StatusCode::UNAUTHORIZED,
        "authentication_required",
        "error.authentication_required",
        correlation_id,
    )
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::sync::{Arc, Mutex};

    use axum::Router;
    use axum::body::Body;
    use axum::extract::Request;
    use axum::http::StatusCode;
    use axum::middleware::{self, Next};
    use axum::response::{IntoResponse, Response};
    use axum::routing::post;
    use knowledge::application::ports::store::LookupOutcome;
    use serde_json::Value;
    use tower::ServiceExt;

    use super::{
        CREATE_ENTRY_REQUEST, LOOKUP_REQUEST, VOCABULARY_ENTRIES_PATH, VOCABULARY_LOOKUPS_PATH,
        VocabularySourceOutcome, observe_vocabulary_requests,
    };
    use crate::http::error_envelope::RequestCorrelationId;
    use crate::http::error_map::{VocabularyError, vocabulary_error_response};

    const CORRELATION: &str = "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee";
    const TYPED_FORM: &str = "secretword";

    #[derive(Clone, Default)]
    struct Logs(Arc<Mutex<Vec<u8>>>);

    impl io::Write for Logs {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().expect("logs").extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn correlation() -> RequestCorrelationId {
        RequestCorrelationId::new(CORRELATION.to_owned()).expect("correlation id")
    }

    /// Stands in for rate-limit middleware that answers before the handler runs.
    async fn reject_marked(request: Request, next: Next) -> Response {
        if request.headers().contains_key("x-reject") {
            return vocabulary_error_response(VocabularyError::RateLimited, &correlation());
        }
        next.run(request).await
    }

    async fn attach(mut request: Request, next: Next) -> Response {
        request.extensions_mut().insert(correlation());
        next.run(request).await
    }

    async fn send(router: &Router, path: &str, reject: bool) -> StatusCode {
        let mut request = Request::post(path);
        if reject {
            request = request.header("x-reject", "1");
        }
        let body = serde_json::json!({ "language": "en", "form": TYPED_FORM }).to_string();
        router
            .clone()
            .oneshot(request.body(Body::from(body)).expect("request"))
            .await
            .expect("response")
            .status()
    }

    #[tokio::test]
    async fn every_vocabulary_request_is_logged_once_including_middleware_rejections() {
        let logs = Logs::default();
        let writer = logs.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(move || writer.clone())
            .finish();
        let _guard = tracing::subscriber::set_default(subscriber);
        let router = Router::new()
            .route(
                VOCABULARY_LOOKUPS_PATH,
                post(|| async {
                    let mut response = StatusCode::OK.into_response();
                    response
                        .extensions_mut()
                        .insert(VocabularySourceOutcome(LookupOutcome::Partial));
                    response
                }),
            )
            .route(
                VOCABULARY_ENTRIES_PATH,
                post(|| async { StatusCode::CREATED.into_response() }),
            )
            .layer(middleware::from_fn(reject_marked))
            .layer(middleware::from_fn(observe_vocabulary_requests))
            .layer(middleware::from_fn(attach));

        assert_eq!(
            send(&router, VOCABULARY_LOOKUPS_PATH, true).await,
            StatusCode::TOO_MANY_REQUESTS
        );
        assert_eq!(
            send(&router, VOCABULARY_LOOKUPS_PATH, false).await,
            StatusCode::OK
        );
        assert_eq!(
            send(&router, VOCABULARY_ENTRIES_PATH, false).await,
            StatusCode::CREATED
        );

        let text = String::from_utf8(logs.0.lock().expect("logs").clone()).expect("utf8");
        let lines: Vec<&str> = text
            .lines()
            .filter(|line| line.contains("vocabulary.request"))
            .collect();
        assert_eq!(lines.len(), 3, "one log per request: {text}");
        assert!(lines[0].contains("rate_limited"), "{text}");
        assert!(lines[0].contains("none"), "{text}");
        assert!(lines[1].contains("partial"), "{text}");
        assert!(lines[2].contains("created"), "{text}");
        for line in &lines {
            assert!(line.contains(CORRELATION) && line.contains("latency_ms"));
        }
        assert!(!text.contains(TYPED_FORM), "typed forms never reach logs");
    }

    fn fixture(text: &str) -> Value {
        serde_json::from_str(text).expect("fixture json")
    }

    #[test]
    fn request_schemas_accept_and_reject_contract_fixtures() {
        let valid_lookup = fixture(include_str!(
            "../../../../../../specs/018-vocabulary-core/contracts/fixtures/v1/lookup/request-he.json"
        ));
        assert!(LOOKUP_REQUEST.is_valid(&valid_lookup));
        for invalid in [
            include_str!(
                "../../../../../../specs/018-vocabulary-core/contracts/fixtures/v1/lookup/schema-invalid/empty-form.json"
            ),
            include_str!(
                "../../../../../../specs/018-vocabulary-core/contracts/fixtures/v1/lookup/schema-invalid/form-101-scalars.json"
            ),
            include_str!(
                "../../../../../../specs/018-vocabulary-core/contracts/fixtures/v1/lookup/schema-invalid/unknown-field.json"
            ),
        ] {
            assert!(!LOOKUP_REQUEST.is_valid(&fixture(invalid)));
        }

        let valid_create = fixture(include_str!(
            "../../../../../../specs/018-vocabulary-core/contracts/fixtures/v1/entries/create-request.json"
        ));
        assert!(CREATE_ENTRY_REQUEST.is_valid(&valid_create));
        for invalid in [
            include_str!(
                "../../../../../../specs/018-vocabulary-core/contracts/fixtures/v1/entries/schema-invalid/eight-selections.json"
            ),
            include_str!(
                "../../../../../../specs/018-vocabulary-core/contracts/fixtures/v1/entries/schema-invalid/missing-operation-id.json"
            ),
        ] {
            assert!(!CREATE_ENTRY_REQUEST.is_valid(&fixture(invalid)));
        }
    }
}
