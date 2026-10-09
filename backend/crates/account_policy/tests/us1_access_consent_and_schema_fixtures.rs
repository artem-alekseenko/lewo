//! US1 access/consent matrix and contract fixtures (T012).
//!
//! Covers verified/unverified/bare-token principals, exact/current/outdated/
//! withdrawn evidence, optional-choice independence, empty registry fail-closed
//! behavior, and TypeSpec schema fixtures (SC-001; FR-002..004,010,012).
use account_policy::application::{
    Document, ExactDocument, Mutation, PolicyError, PolicyRepository, PolicySession, PolicyState,
    Revision, Snapshot, SynchronizePolicy,
};
use account_policy::domain::{
    self, Access, Consent, Entitlement, ExactEvidence, INITIAL_BETA_END_UNIX_MICROS,
    PURPOSE_PRIVACY, PURPOSE_TERMS, required_evidence_satisfied,
};
use async_trait::async_trait;
use identity_access::application::ports::{
    ExternalIdentity, ProvisionPolicyPrincipal, ProvisionPolicyPrincipalCommand,
    ProvisionPolicyPrincipalError, ProvisionPolicyPrincipalResult, VerifiedExternalPrincipal,
};
use serde::Deserialize;
use shared_kernel::ServerInstant;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const KEY: &str = "ap1:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const TERMS_V1: &str = "terms-v1";
const TERMS_V0: &str = "terms-v0";
const PRIVACY_V1: &str = "privacy-v1";
const DIGEST_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const DIGEST_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

fn fixtures_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../specs/004-registration-account-policy/contracts/fixtures/v1")
}

fn read_fixture(relative: &str) -> serde_json::Value {
    let path = fixtures_root().join(relative);
    let raw = std::fs::read_to_string(&path).unwrap_or_else(|error| {
        panic!("read fixture {}: {error}", path.display());
    });
    serde_json::from_str(&raw).unwrap_or_else(|error| {
        panic!("parse fixture {}: {error}", path.display());
    })
}

fn doc(purpose: &str, version: &str, digest: &str) -> ExactEvidence {
    ExactEvidence {
        purpose: purpose.to_owned(),
        version: version.to_owned(),
        digest: digest.to_owned(),
    }
}

fn required_current() -> [ExactEvidence; 2] {
    [
        doc(PURPOSE_TERMS, TERMS_V1, DIGEST_A),
        doc(PURPOSE_PRIVACY, PRIVACY_V1, DIGEST_A),
    ]
}

fn sample_documents() -> Vec<Document> {
    vec![
        Document {
            purpose: PURPOSE_TERMS.to_owned(),
            version: TERMS_V1.to_owned(),
            digest: DIGEST_A.to_owned(),
            locale: "en".to_owned(),
            source: "https://lewo.app/legal/terms".to_owned(),
            required: true,
        },
        Document {
            purpose: PURPOSE_PRIVACY.to_owned(),
            version: PRIVACY_V1.to_owned(),
            digest: DIGEST_A.to_owned(),
            locale: "en".to_owned(),
            source: "https://lewo.app/legal/privacy".to_owned(),
            required: true,
        },
    ]
}

fn exact_current() -> Vec<ExactDocument> {
    sample_documents().iter().map(Document::exact).collect()
}

fn principal(email_verified: bool) -> VerifiedExternalPrincipal {
    let identity = ExternalIdentity::synthetic_for_tests(
        "https://securetoken.google.com/lewo-prod".to_owned(),
        "subject-us1".to_owned(),
    )
    .expect("bounded synthetic identity");
    let at = ServerInstant::from_unix_micros(1);
    VerifiedExternalPrincipal::synthetic_for_tests(identity, at, at, email_verified)
}

fn operation_id() -> String {
    shared_kernel::AccountBindingId::generate().to_canonical_uuid_text()
}

fn accept_current() -> Mutation {
    Mutation::Accept {
        documents: exact_current(),
        adult_confirmed: true,
    }
}

struct PrincipalMemory {
    events: Vec<(String, Mutation)>,
    revisions: Vec<Revision>,
}

struct MemoryState {
    now: i64,
    beta_end: Option<i64>,
    documents: Vec<Document>,
    registry_valid: bool,
    entitlement: Option<Entitlement>,
    by_key: HashMap<String, PrincipalMemory>,
}

struct MemoryRepo {
    state: Arc<Mutex<MemoryState>>,
}

struct MemorySession {
    state: Arc<Mutex<MemoryState>>,
    key: String,
}

struct SucceedingProvisioner;

impl MemoryRepo {
    fn with_registry() -> Arc<Self> {
        Arc::new(Self {
            state: Arc::new(Mutex::new(MemoryState {
                now: INITIAL_BETA_END_UNIX_MICROS - 1_000_000_000,
                beta_end: Some(INITIAL_BETA_END_UNIX_MICROS),
                documents: sample_documents(),
                registry_valid: true,
                entitlement: None,
                by_key: HashMap::new(),
            })),
        })
    }

    fn empty_registry() -> Arc<Self> {
        let repo = Self::with_registry();
        {
            let mut state = repo.state.lock().expect("memory policy lock");
            state.documents.clear();
            state.registry_valid = false;
        }
        repo
    }

    fn set_now(&self, now: i64) {
        self.state.lock().expect("memory policy lock").now = now;
    }

    fn now(&self) -> i64 {
        self.state.lock().expect("memory policy lock").now
    }

    fn set_documents(&self, documents: Vec<Document>) {
        self.state.lock().expect("memory policy lock").documents = documents;
    }
}

#[async_trait]
impl PolicyRepository for MemoryRepo {
    async fn lock(&self, key: &str) -> Result<Box<dyn PolicySession>, PolicyError> {
        Ok(Box::new(MemorySession {
            state: Arc::clone(&self.state),
            key: key.to_owned(),
        }))
    }
}

#[async_trait]
impl PolicySession for MemorySession {
    async fn snapshot(&mut self) -> Result<Snapshot, PolicyError> {
        let state = self.state.lock().expect("memory policy lock");
        let principal = state.by_key.get(&self.key);
        Ok(Snapshot {
            now: state.now,
            beta_end: state.beta_end,
            documents: state.documents.clone(),
            registry_valid: state.registry_valid,
            next_document_change: None,
            entitlement: state.entitlement,
            events: principal
                .map(|row| row.events.iter().map(|(_, event)| event.clone()).collect())
                .unwrap_or_default(),
        })
    }

    async fn stored_event(&mut self, id: &str) -> Result<Option<Mutation>, PolicyError> {
        let state = self.state.lock().expect("memory policy lock");
        Ok(state.by_key.get(&self.key).and_then(|row| {
            row.events
                .iter()
                .find(|(stored, _)| stored == id)
                .map(|(_, event)| event.clone())
        }))
    }

    async fn append_event(&mut self, id: &str, event: &Mutation) -> Result<(), PolicyError> {
        let mut state = self.state.lock().expect("memory policy lock");
        let principal = state
            .by_key
            .entry(self.key.clone())
            .or_insert(PrincipalMemory {
                events: Vec::new(),
                revisions: Vec::new(),
            });
        if let Some((_, previous)) = principal.events.iter().find(|(stored, _)| stored == id) {
            return if previous == event {
                Ok(())
            } else {
                Err(PolicyError::Conflict)
            };
        }
        principal.events.push((id.to_owned(), event.clone()));
        Ok(())
    }

    async fn latest(&mut self) -> Result<Option<Revision>, PolicyError> {
        let state = self.state.lock().expect("memory policy lock");
        Ok(state
            .by_key
            .get(&self.key)
            .and_then(|row| row.revisions.last().cloned()))
    }

    async fn append_revision(
        &mut self,
        now: i64,
        decision: account_policy::domain::Decision,
    ) -> Result<Revision, PolicyError> {
        let mut state = self.state.lock().expect("memory policy lock");
        let principal = state
            .by_key
            .entry(self.key.clone())
            .or_insert(PrincipalMemory {
                events: Vec::new(),
                revisions: Vec::new(),
            });
        if principal
            .revisions
            .last()
            .is_some_and(|prior| prior.decided_at == now)
        {
            return Err(PolicyError::Unavailable);
        }
        let id = principal.revisions.last().map(|row| row.id).unwrap_or(0) + 1;
        let revision = Revision {
            id,
            policy_version: format!("account-policy-v1-{id}"),
            decided_at: now,
            decision,
            applied: false,
            superseded: false,
        };
        principal.revisions.push(revision.clone());
        Ok(revision)
    }

    async fn attempt(&mut self, id: i64, outcome: &str) -> Result<(), PolicyError> {
        let mut state = self.state.lock().expect("memory policy lock");
        let principal = state
            .by_key
            .entry(self.key.clone())
            .or_insert(PrincipalMemory {
                events: Vec::new(),
                revisions: Vec::new(),
            });
        if let Some(revision) = principal.revisions.iter_mut().find(|row| row.id == id) {
            if outcome == "applied" {
                revision.applied = true;
            } else if outcome == "expired" {
                revision.superseded = true;
            }
        }
        Ok(())
    }
}

#[async_trait]
impl ProvisionPolicyPrincipal for SucceedingProvisioner {
    async fn provision(
        &self,
        _command: ProvisionPolicyPrincipalCommand,
    ) -> Result<ProvisionPolicyPrincipalResult, ProvisionPolicyPrincipalError> {
        Ok(ProvisionPolicyPrincipalResult::Created)
    }
}

fn producer(repo: Arc<MemoryRepo>) -> SynchronizePolicy {
    SynchronizePolicy::new(repo, Arc::new(SucceedingProvisioner))
}

fn never_eligible(state: &PolicyState) {
    assert_ne!(state.state, "eligible");
}

#[test]
fn domain_verified_unverified_bare_exact_outdated_withdrawn_optional_and_empty_registry() {
    let cutoff = INITIAL_BETA_END_UNIX_MICROS;
    let required = required_current();
    let current = required.to_vec();
    let outdated = vec![
        doc(PURPOSE_TERMS, TERMS_V0, DIGEST_A),
        doc(PURPOSE_PRIVACY, PRIVACY_V1, DIGEST_A),
    ];
    assert!(required_evidence_satisfied(&required, &current, true));
    assert!(!required_evidence_satisfied(&required, &outdated, true));
    assert!(!required_evidence_satisfied(&required, &current, false));

    let withdrawn = domain::derive_evidence([
        domain::EvidenceEvent::Accept {
            documents: current.clone(),
            adult_confirmed: true,
        },
        domain::EvidenceEvent::Withdraw {
            purpose: PURPOSE_TERMS.to_owned(),
        },
    ]);
    assert!(!required_evidence_satisfied(
        &required,
        &withdrawn.documents,
        withdrawn.adult_confirmed
    ));

    let optional_denied = domain::derive_evidence([
        domain::EvidenceEvent::Accept {
            documents: current.clone(),
            adult_confirmed: true,
        },
        domain::EvidenceEvent::Choices {
            analytics: false,
            marketing: false,
        },
    ]);
    let optional_granted = domain::derive_evidence([
        domain::EvidenceEvent::Accept {
            documents: current.clone(),
            adult_confirmed: true,
        },
        domain::EvidenceEvent::Choices {
            analytics: true,
            marketing: true,
        },
    ]);
    let denied_ok = required_evidence_satisfied(
        &required,
        &optional_denied.documents,
        optional_denied.adult_confirmed,
    );
    let granted_ok = required_evidence_satisfied(
        &required,
        &optional_granted.documents,
        optional_granted.adult_confirmed,
    );
    let denied = domain::decide(cutoff - 1, Some(cutoff), true, true, denied_ok, None, None);
    let granted = domain::decide(cutoff - 1, Some(cutoff), true, true, granted_ok, None, None);
    assert_eq!(denied.access, granted.access);
    assert_eq!(denied.consent, granted.consent);
    assert!(denied.access_and_consent_eligible());

    let verified = domain::decide(cutoff - 1, Some(cutoff), true, true, true, None, None);
    let unverified = domain::decide(cutoff - 1, Some(cutoff), true, false, true, None, None);
    let bare = domain::decide(cutoff - 1, Some(cutoff), true, false, false, None, None);
    assert_eq!(verified.access, Access::Allowed);
    assert_eq!(verified.consent, Consent::Satisfied);
    assert!(verified.access_and_consent_eligible());
    for decision in [unverified, bare] {
        assert_eq!(decision.consent, Consent::Unsatisfied);
        assert!(!decision.access_and_consent_eligible());
        assert_ne!(
            domain::bounded_access_state(decision.access, decision.consent),
            domain::BoundedAccessState::Eligible
        );
    }

    let empty = domain::decide(cutoff - 1, Some(cutoff), false, true, true, None, None);
    assert_eq!(empty.access, Access::Unavailable);
    assert_eq!(empty.consent, Consent::Unavailable);
    assert!(!empty.access_and_consent_eligible());

    for (now, expected) in [
        (cutoff - 1, Access::Allowed),
        (cutoff, Access::Denied),
        (cutoff + 1, Access::Denied),
    ] {
        assert_eq!(
            domain::decide(now, Some(cutoff), true, true, true, None, None).access,
            expected
        );
    }
}

#[tokio::test]
async fn verified_exact_current_evidence_is_eligible() {
    let repo = MemoryRepo::with_registry();
    let state = producer(repo)
        .execute(
            KEY,
            &principal(true),
            Some((&operation_id(), accept_current())),
        )
        .await
        .expect("verified current accept");
    assert_eq!(state.state, "eligible");
    assert!(state.email_verified);
    assert!(state.adult_confirmed);
    assert_eq!(state.documents.len(), 2);
}

#[tokio::test]
async fn unverified_and_bare_token_never_become_eligible() {
    let repo = MemoryRepo::with_registry();
    let unverified = producer(Arc::clone(&repo))
        .execute(
            KEY,
            &principal(false),
            Some((&operation_id(), accept_current())),
        )
        .await
        .expect("unverified");
    assert_eq!(unverified.state, "consent_required");
    assert!(!unverified.email_verified);
    never_eligible(&unverified);

    let bare = producer(MemoryRepo::with_registry())
        .execute(
            "ap1:bare-token-principal-key-must-still-deny-access00",
            &principal(false),
            None,
        )
        .await
        .expect("bare token");
    assert!(!bare.email_verified);
    never_eligible(&bare);
}

#[tokio::test]
async fn outdated_versions_conflict_and_current_versions_remain_required() {
    let repo = MemoryRepo::with_registry();
    let producer = producer(Arc::clone(&repo));
    let outdated = Mutation::Accept {
        documents: vec![
            ExactDocument {
                purpose: PURPOSE_TERMS.to_owned(),
                version: TERMS_V0.to_owned(),
                digest: DIGEST_A.to_owned(),
            },
            ExactDocument {
                purpose: PURPOSE_PRIVACY.to_owned(),
                version: PRIVACY_V1.to_owned(),
                digest: DIGEST_A.to_owned(),
            },
        ],
        adult_confirmed: true,
    };
    let conflict = producer
        .execute(KEY, &principal(true), Some((&operation_id(), outdated)))
        .await;
    assert!(matches!(conflict, Err(PolicyError::Conflict)));

    producer
        .execute(
            KEY,
            &principal(true),
            Some((&operation_id(), accept_current())),
        )
        .await
        .expect("current accept");
    repo.set_now(repo.now() + 1);
    let mut next = sample_documents();
    next[0].version = "terms-v2".to_owned();
    next[0].digest = DIGEST_B.to_owned();
    repo.set_documents(next);
    let after_change = producer
        .execute(KEY, &principal(true), None)
        .await
        .expect("outdated stored evidence");
    assert_eq!(after_change.state, "consent_required");
}

#[tokio::test]
async fn withdrawn_required_evidence_is_consent_required() {
    let repo = MemoryRepo::with_registry();
    let producer = producer(Arc::clone(&repo));
    producer
        .execute(
            KEY,
            &principal(true),
            Some((&operation_id(), accept_current())),
        )
        .await
        .expect("accept");
    repo.set_now(repo.now() + 1);
    let withdrawn = producer
        .execute(
            KEY,
            &principal(true),
            Some((
                &operation_id(),
                Mutation::Withdraw {
                    purpose: PURPOSE_TERMS.to_owned(),
                },
            )),
        )
        .await
        .expect("withdraw terms");
    assert_eq!(withdrawn.state, "consent_required");
    never_eligible(&withdrawn);
}

#[tokio::test]
async fn optional_choices_never_block_or_grant_access() {
    let repo = MemoryRepo::with_registry();
    let producer = producer(Arc::clone(&repo));
    producer
        .execute(
            KEY,
            &principal(true),
            Some((&operation_id(), accept_current())),
        )
        .await
        .expect("accept");
    repo.set_now(repo.now() + 1);
    let denied = producer
        .execute(
            KEY,
            &principal(true),
            Some((
                &operation_id(),
                Mutation::Choices {
                    analytics: false,
                    marketing: false,
                },
            )),
        )
        .await
        .expect("deny optional");
    assert_eq!(denied.state, "eligible");
    assert!(!denied.analytics);
    assert!(!denied.marketing);
    repo.set_now(repo.now() + 1);
    let granted = producer
        .execute(
            KEY,
            &principal(true),
            Some((
                &operation_id(),
                Mutation::Choices {
                    analytics: true,
                    marketing: true,
                },
            )),
        )
        .await
        .expect("grant optional");
    assert_eq!(granted.state, "eligible");
    assert!(granted.analytics);
    assert!(granted.marketing);
}

#[tokio::test]
async fn empty_registry_fails_closed() {
    let empty = producer(MemoryRepo::empty_registry())
        .execute(KEY, &principal(true), None)
        .await
        .expect("empty registry");
    assert_eq!(empty.state, "policy_unavailable");
    assert!(empty.documents.is_empty());
    never_eligible(&empty);
}

#[derive(Deserialize)]
struct Manifest {
    fixtures: Vec<FixtureEntry>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FixtureEntry {
    path: String,
    expected: String,
    rejection_layer: Option<String>,
    error_or_invariant_id: Option<String>,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum AccessStateFixture {
    Eligible,
    ConsentRequired,
    SubscriptionRequired,
    PolicyUnavailable,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PolicyStateFixture {
    state: AccessStateFixture,
    email_verified: bool,
    documents: Vec<Document>,
    adult_confirmed: bool,
    analytics: bool,
    marketing: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AcceptFixture {
    operation_id: String,
    documents: Vec<ExactDocument>,
    adult_confirmed: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ChoicesFixture {
    operation_id: String,
    analytics: bool,
    marketing: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct WithdrawFixture {
    operation_id: String,
    purpose: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ErrorFixture {
    code: String,
}

fn eligible_projection_is_closed(fixture: &PolicyStateFixture) -> bool {
    if fixture.state != AccessStateFixture::Eligible {
        return true;
    }
    fixture.email_verified
        && fixture.adult_confirmed
        && fixture.documents.len() == 2
        && fixture
            .documents
            .iter()
            .any(|document| document.purpose == PURPOSE_TERMS)
        && fixture
            .documents
            .iter()
            .any(|document| document.purpose == PURPOSE_PRIVACY)
}

fn is_uuid(value: &str) -> bool {
    shared_kernel::AccountBindingId::try_from_canonical_uuid_text(value).is_ok()
}

fn is_digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn schema_accept(value: serde_json::Value) -> Result<AcceptFixture, ()> {
    let body: AcceptFixture = serde_json::from_value(value).map_err(|_| ())?;
    if !is_uuid(&body.operation_id) || !body.adult_confirmed || body.documents.len() != 2 {
        return Err(());
    }
    for document in &body.documents {
        if !matches!(document.purpose.as_str(), "terms" | "privacy")
            || !(1..=128).contains(&document.version.chars().count())
            || !is_digest(&document.digest)
        {
            return Err(());
        }
    }
    Ok(body)
}

fn schema_choices(value: serde_json::Value) -> Result<ChoicesFixture, ()> {
    let body: ChoicesFixture = serde_json::from_value(value).map_err(|_| ())?;
    if is_uuid(&body.operation_id) {
        Ok(body)
    } else {
        Err(())
    }
}

fn schema_withdraw(value: serde_json::Value) -> Result<WithdrawFixture, ()> {
    let body: WithdrawFixture = serde_json::from_value(value).map_err(|_| ())?;
    if is_uuid(&body.operation_id)
        && matches!(
            body.purpose.as_str(),
            "terms" | "privacy" | "adult" | "analytics" | "marketing"
        )
    {
        Ok(body)
    } else {
        Err(())
    }
}

fn schema_error(value: serde_json::Value) -> Result<ErrorFixture, ()> {
    let body: ErrorFixture = serde_json::from_value(value).map_err(|_| ())?;
    if matches!(
        body.code.as_str(),
        "invalid_request"
            | "authentication_required"
            | "operation_conflict"
            | "rate_limit_exceeded"
            | "policy_unavailable"
    ) {
        Ok(body)
    } else {
        Err(())
    }
}

fn accept_has_exact_terms_and_privacy(body: &AcceptFixture) -> bool {
    body.adult_confirmed
        && body.documents.len() == 2
        && body
            .documents
            .iter()
            .any(|document| document.purpose == PURPOSE_TERMS)
        && body
            .documents
            .iter()
            .any(|document| document.purpose == PURPOSE_PRIVACY)
}

#[test]
fn schema_fixtures_reject_unknown_identity_fields_and_empty_eligible_registry() {
    let manifest: Manifest =
        serde_json::from_value(read_fixture("manifest.json")).expect("manifest");
    assert!(!manifest.fixtures.is_empty());
    for entry in manifest.fixtures {
        let value = read_fixture(&entry.path);
        if entry.path.starts_with("states/") {
            let parsed = serde_json::from_value::<PolicyStateFixture>(value);
            match (entry.expected.as_str(), entry.rejection_layer.as_deref()) {
                ("valid", None) => {
                    let fixture = parsed.expect(entry.path.as_str());
                    assert!(eligible_projection_is_closed(&fixture), "{}", entry.path);
                    let _ = (fixture.analytics, fixture.marketing);
                }
                ("invalid", Some("schema")) => {
                    assert!(parsed.is_err(), "schema-negative {}", entry.path);
                    assert!(
                        entry
                            .error_or_invariant_id
                            .as_deref()
                            .is_some_and(|id| id.contains("FR-010")),
                        "{}",
                        entry.path
                    );
                }
                ("invalid", Some("application")) => {
                    let fixture = parsed.expect("application-negative still schema-shaped");
                    assert_eq!(
                        entry.error_or_invariant_id.as_deref(),
                        Some("FR-012.empty-registry-fail-closed")
                    );
                    assert_eq!(fixture.state, AccessStateFixture::Eligible);
                    assert!(fixture.documents.is_empty());
                    assert!(!eligible_projection_is_closed(&fixture));
                }
                other => panic!("unexpected states fixture {:?}: {}", other, entry.path),
            }
        } else if entry.path.starts_with("accept/") {
            let parsed = schema_accept(value);
            match (entry.expected.as_str(), entry.rejection_layer.as_deref()) {
                ("valid", None) => {
                    let body = parsed.expect(entry.path.as_str());
                    assert!(accept_has_exact_terms_and_privacy(&body));
                }
                ("invalid", Some("schema")) => {
                    assert!(parsed.is_err(), "schema-negative {}", entry.path);
                }
                ("invalid", Some("application")) => {
                    let body = parsed.expect("duplicate purpose is schema-shaped");
                    assert!(!accept_has_exact_terms_and_privacy(&body));
                }
                other => panic!("unexpected accept fixture {:?}: {}", other, entry.path),
            }
        } else if entry.path.starts_with("choices/") {
            let parsed = schema_choices(value);
            if entry.expected == "valid" {
                let body = parsed.expect(entry.path.as_str());
                assert!(!body.analytics && !body.marketing);
            } else {
                assert!(parsed.is_err(), "schema-negative {}", entry.path);
            }
        } else if entry.path.starts_with("withdraw/") {
            let parsed = schema_withdraw(value);
            if entry.expected == "valid" {
                let body = parsed.expect(entry.path.as_str());
                assert_eq!(body.purpose, "analytics");
            } else {
                assert!(parsed.is_err(), "schema-negative {}", entry.path);
            }
        } else if entry.path.starts_with("errors/") {
            let parsed = schema_error(value);
            if entry.expected == "valid" {
                let body = parsed.expect(entry.path.as_str());
                assert!(!body.code.is_empty());
            } else {
                assert!(parsed.is_err(), "schema-negative {}", entry.path);
            }
        } else {
            panic!("unclassified fixture {}", entry.path);
        }
    }
}
