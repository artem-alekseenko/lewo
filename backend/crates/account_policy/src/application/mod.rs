//! Application orchestration and repository ports; no SQL or HTTP framework.
pub mod admin;
pub mod document_origin;
pub mod rights;
use crate::domain::{self, Access, Consent, Decision, Entitlement, ExactEvidence};
use async_trait::async_trait;
use identity_access::application::ports::{
    AdultEligibilityDecision, PolicyLifecycle, ProductAccessDecision, ProvisionPolicyPrincipal,
    ProvisionPolicyPrincipalCommand, RequiredConsentDecision, VerifiedExternalPrincipal,
};
use serde::{Deserialize, Serialize};
use shared_kernel::ServerInstant;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, thiserror::Error)]
pub enum PolicyError {
    #[error("policy unavailable")]
    Unavailable,
    #[error("invalid policy request")]
    InvalidRequest,
    #[error("policy operation conflict")]
    Conflict,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ExactDocument {
    pub purpose: String,
    pub version: String,
    pub digest: String,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Document {
    pub purpose: String,
    pub version: String,
    pub digest: String,
    pub locale: String,
    pub source: String,
    pub required: bool,
}
impl Document {
    pub fn exact(&self) -> ExactDocument {
        ExactDocument {
            purpose: self.purpose.clone(),
            version: self.version.clone(),
            digest: self.digest.clone(),
        }
    }
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Mutation {
    Accept {
        documents: Vec<ExactDocument>,
        adult_confirmed: bool,
    },
    Choices {
        analytics: bool,
        marketing: bool,
    },
    Withdraw {
        purpose: String,
    },
}
pub struct Snapshot {
    pub now: i64,
    pub beta_end: Option<i64>,
    pub documents: Vec<Document>,
    pub registry_valid: bool,
    pub next_document_change: Option<i64>,
    pub entitlement: Option<Entitlement>,
    pub events: Vec<Mutation>,
}
#[derive(Clone)]
pub struct Revision {
    pub id: i64,
    pub policy_version: String,
    pub decided_at: i64,
    pub decision: Decision,
    pub applied: bool,
    pub superseded: bool,
}
#[async_trait]
pub trait PolicySession: Send {
    async fn snapshot(&mut self) -> Result<Snapshot, PolicyError>;
    async fn stored_event(&mut self, id: &str) -> Result<Option<Mutation>, PolicyError>;
    async fn append_event(&mut self, id: &str, event: &Mutation) -> Result<(), PolicyError>;
    async fn latest(&mut self) -> Result<Option<Revision>, PolicyError>;
    async fn append_revision(
        &mut self,
        now: i64,
        decision: Decision,
    ) -> Result<Revision, PolicyError>;
    async fn attempt(&mut self, id: i64, outcome: &str) -> Result<(), PolicyError>;
}
#[async_trait]
pub trait PolicyRepository: Send + Sync {
    async fn lock(&self, key: &str) -> Result<Box<dyn PolicySession>, PolicyError>;
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PolicyState {
    pub state: &'static str,
    pub email_verified: bool,
    pub documents: Vec<Document>,
    pub adult_confirmed: bool,
    pub analytics: bool,
    pub marketing: bool,
}
impl PolicyState {
    pub fn unavailable() -> Self {
        Self {
            state: "policy_unavailable",
            email_verified: false,
            documents: vec![],
            adult_confirmed: false,
            analytics: false,
            marketing: false,
        }
    }
}

fn exact_evidence(purpose: &str, version: &str, digest: &str) -> ExactEvidence {
    ExactEvidence {
        purpose: purpose.to_owned(),
        version: version.to_owned(),
        digest: digest.to_owned(),
    }
}

fn evidence(events: &[Mutation]) -> domain::CurrentEvidence {
    domain::derive_evidence(events.iter().map(|event| {
        match event {
            Mutation::Accept {
                documents,
                adult_confirmed,
            } => domain::EvidenceEvent::Accept {
                documents: documents
                    .iter()
                    .map(|document| {
                        exact_evidence(&document.purpose, &document.version, &document.digest)
                    })
                    .collect(),
                adult_confirmed: *adult_confirmed,
            },
            Mutation::Choices {
                analytics,
                marketing,
            } => domain::EvidenceEvent::Choices {
                analytics: *analytics,
                marketing: *marketing,
            },
            Mutation::Withdraw { purpose } => domain::EvidenceEvent::Withdraw {
                purpose: purpose.clone(),
            },
        }
    }))
}

fn required_documents(snapshot: &Snapshot) -> Vec<ExactEvidence> {
    snapshot
        .documents
        .iter()
        .map(|document| exact_evidence(&document.purpose, &document.version, &document.digest))
        .collect()
}

/// Purposes the document registry must hold, each current, approved and for all.
pub const REQUIRED_DOCUMENT_PURPOSES: [&str; 2] = ["terms", "privacy"];

/// One current registry document, reduced to what decides validity.
pub struct RegistryEntry<'a> {
    pub purpose: &'a str,
    pub approved: bool,
    pub applicability: &'a str,
}

/// Validity of the current document registry, by the rule the evaluation uses:
/// exactly one current document per required purpose, each approved and for all.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocumentRegistryStatus {
    valid: bool,
    missing_approved: Vec<&'static str>,
}

impl DocumentRegistryStatus {
    /// `entries` are the current documents, at most one per purpose.
    #[must_use]
    pub fn from_current(entries: &[RegistryEntry<'_>]) -> Self {
        let missing_approved: Vec<&'static str> = REQUIRED_DOCUMENT_PURPOSES
            .into_iter()
            .filter(|purpose| {
                !entries.iter().any(|entry| {
                    entry.purpose == *purpose && entry.approved && entry.applicability == "all"
                })
            })
            .collect();
        let valid =
            missing_approved.is_empty() && entries.len() == REQUIRED_DOCUMENT_PURPOSES.len();
        Self {
            valid,
            missing_approved,
        }
    }

    #[must_use]
    pub const fn is_valid(&self) -> bool {
        self.valid
    }

    /// Required purposes without a current approved document for all.
    #[must_use]
    pub fn missing_approved(&self) -> &[&'static str] {
        &self.missing_approved
    }
}

/// Whether the evaluation asks for legal documents, fixed when the policy is built.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DocumentMode {
    /// The document registry and the accepted evidence decide consent.
    #[default]
    Required,
    /// Closed preview (FR-006): a verified email and allowed access suffice. No
    /// document or adult representation is required, none is returned, and no
    /// acceptance is recorded.
    NotRequired,
}

fn evaluate(
    snapshot: &Snapshot,
    events: &[Mutation],
    email_verified: bool,
    mode: DocumentMode,
) -> (domain::CurrentEvidence, Decision) {
    let ev = evidence(events);
    let (registry_valid, satisfied) = match mode {
        DocumentMode::Required => (
            snapshot.registry_valid,
            domain::required_evidence_satisfied(
                &required_documents(snapshot),
                &ev.documents,
                ev.adult_confirmed,
            ),
        ),
        DocumentMode::NotRequired => (true, true),
    };
    let decision = domain::decide(
        snapshot.now,
        snapshot.beta_end,
        registry_valid,
        email_verified,
        satisfied,
        snapshot.entitlement,
        snapshot.next_document_change,
    );
    (ev, decision)
}

fn pending_obsolete(
    snapshot: &Snapshot,
    pending: &Revision,
    incoming: Option<&Mutation>,
    email_verified: bool,
    mode: DocumentMode,
) -> bool {
    let mut events = snapshot.events.clone();
    if let Some(event) = incoming {
        events.push(event.clone());
    }
    let (_, decision) = evaluate(snapshot, &events, email_verified, mode);
    decision.access != pending.decision.access || decision.consent != pending.decision.consent
}

/// Closed durable-retry class for one synchronization. Never an identifier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PolicyRetryClass {
    None,
    ExactReplay,
    Applied,
    ProvisionRetry,
    Expired,
}

impl PolicyRetryClass {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::ExactReplay => "exact_replay",
            Self::Applied => "applied",
            Self::ProvisionRetry => "provision_retry",
            Self::Expired => "expired",
        }
    }
}

pub(crate) struct PolicySyncObservation {
    pub result: Result<PolicyState, PolicyError>,
    pub retry: PolicyRetryClass,
}

impl PolicySyncObservation {
    pub(crate) const fn new(
        result: Result<PolicyState, PolicyError>,
        retry: PolicyRetryClass,
    ) -> Self {
        Self { result, retry }
    }
}

pub struct SynchronizePolicy {
    repository: Arc<dyn PolicyRepository>,
    provisioner: Arc<dyn ProvisionPolicyPrincipal>,
    mode: DocumentMode,
}
impl SynchronizePolicy {
    /// Policy that requires documents ([`DocumentMode::Required`]).
    pub fn new(
        repository: Arc<dyn PolicyRepository>,
        provisioner: Arc<dyn ProvisionPolicyPrincipal>,
    ) -> Self {
        Self::with_document_mode(repository, provisioner, DocumentMode::Required)
    }

    /// Policy whose document requirement is `mode`, fixed for its lifetime.
    pub fn with_document_mode(
        repository: Arc<dyn PolicyRepository>,
        provisioner: Arc<dyn ProvisionPolicyPrincipal>,
        mode: DocumentMode,
    ) -> Self {
        Self {
            repository,
            provisioner,
            mode,
        }
    }

    #[must_use]
    pub const fn document_mode(&self) -> DocumentMode {
        self.mode
    }
    pub async fn execute(
        &self,
        key: &str,
        principal: &VerifiedExternalPrincipal,
        mutation: Option<(&str, Mutation)>,
    ) -> Result<PolicyState, PolicyError> {
        self.execute_observed(key, principal, mutation).await.result
    }

    /// Same decision path as [`Self::execute`], plus the closed retry class.
    ///
    /// The class is bookkeeping only. It does not carry the principal, operation
    /// id, evidence, or provider error text.
    pub(crate) async fn execute_observed(
        &self,
        key: &str,
        principal: &VerifiedExternalPrincipal,
        mutation: Option<(&str, Mutation)>,
    ) -> PolicySyncObservation {
        macro_rules! sync_try {
            ($expr:expr, $retry:expr) => {
                match $expr {
                    Ok(value) => value,
                    Err(error) => return PolicySyncObservation::new(Err(error), $retry),
                }
            };
        }

        let mut retry = PolicyRetryClass::None;
        let mut session = sync_try!(self.repository.lock(key).await, retry);
        let before = sync_try!(session.snapshot().await, retry);
        let email = principal.trusted_claims().email_verified();
        let mut incoming = None;
        if let Some((id, event)) = mutation {
            if shared_kernel::AccountBindingId::try_from_canonical_uuid_text(id).is_err() {
                return PolicySyncObservation::new(Err(PolicyError::InvalidRequest), retry);
            }
            if let Mutation::Withdraw { purpose } = &event
                && !["terms", "privacy", "adult", "analytics", "marketing"]
                    .contains(&purpose.as_str())
            {
                return PolicySyncObservation::new(Err(PolicyError::InvalidRequest), retry);
            }
            match sync_try!(session.stored_event(id).await, retry) {
                Some(previous) if previous == event => {
                    retry = PolicyRetryClass::ExactReplay;
                }
                Some(_) => {
                    return PolicySyncObservation::new(Err(PolicyError::Conflict), retry);
                }
                None => {
                    if self.mode == DocumentMode::NotRequired
                        && matches!(event, Mutation::Accept { .. })
                    {
                        return PolicySyncObservation::new(Err(PolicyError::Conflict), retry);
                    }
                    if let Mutation::Accept {
                        documents,
                        adult_confirmed,
                    } = &event
                        && (!before.registry_valid
                            || !*adult_confirmed
                            || documents.len() != 2
                            || before.documents.iter().any(|d| {
                                documents.iter().filter(|v| **v == d.exact()).count() != 1
                            }))
                    {
                        return PolicySyncObservation::new(Err(PolicyError::Conflict), retry);
                    }
                    incoming = Some((id, event));
                }
            }
        }
        // Replay only a still-valid stored command. Re-evaluate the fresh snapshot
        // and existing evidence even when there is no new mutation, so a registry
        // or required-document change cannot resurrect an Allowed+Satisfied grant.
        if let Some(pending) =
            sync_try!(session.latest().await, retry).filter(|r| !r.applied && !r.superseded)
        {
            let current = sync_try!(session.snapshot().await, retry);
            if pending.decision.valid_until <= current.now
                || pending_obsolete(
                    &current,
                    &pending,
                    incoming.as_ref().map(|(_, event)| event),
                    email,
                    self.mode,
                )
            {
                sync_try!(session.attempt(pending.id, "expired").await, retry);
                retry = PolicyRetryClass::Expired;
            } else if let Err(error) = self.apply(&mut *session, principal, &pending).await {
                return PolicySyncObservation::new(Err(error), PolicyRetryClass::ProvisionRetry);
            } else {
                retry = PolicyRetryClass::Applied;
            }
        }
        if let Some((id, event)) = incoming {
            sync_try!(session.append_event(id, &event).await, retry);
        }
        let snapshot = sync_try!(session.snapshot().await, retry);
        let (ev, decision) = evaluate(&snapshot, &snapshot.events, email, self.mode);
        let prior = sync_try!(session.latest().await, retry);
        let revision = if let Some(prior) = prior.filter(|p| {
            p.applied
                && p.decision.access == decision.access
                && p.decision.consent == decision.consent
                && p.decision.valid_until > snapshot.now
                && p.decision.valid_until <= decision.valid_until
        }) {
            prior
        } else {
            if sync_try!(session.latest().await, retry)
                .is_some_and(|p| p.decided_at >= snapshot.now)
            {
                return PolicySyncObservation::new(Err(PolicyError::Unavailable), retry);
            }
            sync_try!(session.append_revision(snapshot.now, decision).await, retry)
        };
        if !revision.applied {
            if let Err(error) = self.apply(&mut *session, principal, &revision).await {
                return PolicySyncObservation::new(Err(error), PolicyRetryClass::ProvisionRetry);
            }
            retry = PolicyRetryClass::Applied;
        }
        let state = domain::bounded_access_state(decision.access, decision.consent).as_str();
        PolicySyncObservation::new(
            Ok(PolicyState {
                state,
                email_verified: email,
                documents: match self.mode {
                    DocumentMode::Required => snapshot.documents,
                    DocumentMode::NotRequired => Vec::new(),
                },
                adult_confirmed: ev.adult_confirmed,
                analytics: ev.analytics,
                marketing: ev.marketing,
            }),
            retry,
        )
    }
    async fn apply(
        &self,
        session: &mut dyn PolicySession,
        principal: &VerifiedExternalPrincipal,
        r: &Revision,
    ) -> Result<(), PolicyError> {
        let command = ProvisionPolicyPrincipalCommand {
            external_identity: principal.external_identity().clone(),
            source_version: "account-policy-v1".into(),
            lifecycle: PolicyLifecycle::Active,
            product_access: match r.decision.access {
                Access::Allowed => ProductAccessDecision::Allowed,
                Access::Denied => ProductAccessDecision::Denied,
                Access::Unavailable => ProductAccessDecision::Unavailable,
            },
            required_consent: match r.decision.consent {
                Consent::Satisfied => RequiredConsentDecision::Satisfied,
                Consent::Unsatisfied => RequiredConsentDecision::Unsatisfied,
                Consent::Unavailable => RequiredConsentDecision::Unavailable,
            },
            adult_eligibility: AdultEligibilityDecision::Unknown,
            adult_evidence: None,
            policy_version: r.policy_version.clone(),
            decided_at: ServerInstant::from_unix_micros(r.decided_at),
            valid_until: ServerInstant::from_unix_micros(r.decision.valid_until),
        };
        match self.provisioner.provision(command).await {
            Ok(_) => session.attempt(r.id, "applied").await,
            Err(_) => {
                session.attempt(r.id, "retry").await?;
                Err(PolicyError::Unavailable)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{
        INITIAL_BETA_END_UNIX_MICROS, PURPOSE_ANALYTICS, PURPOSE_PRIVACY, PURPOSE_TERMS,
    };
    use identity_access::application::ports::{
        ExternalIdentity, ProvisionPolicyPrincipalError, ProvisionPolicyPrincipalResult,
        VerifiedExternalPrincipal,
    };
    use std::collections::{HashMap, VecDeque};
    use std::sync::{Arc, Mutex};

    const KEY: &str = "ap1:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    const TERMS_V1: &str = "terms-v1";
    const PRIVACY_V1: &str = "privacy-v1";
    const DIGEST_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const DIGEST_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    struct PrincipalMemory {
        events: Vec<(String, Mutation)>,
        revisions: Vec<Revision>,
        attempts: Vec<(i64, String)>,
    }

    struct MemoryState {
        now: i64,
        beta_end: Option<i64>,
        documents: Vec<Document>,
        registry_valid: bool,
        next_document_change: Option<i64>,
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

    struct ScriptedProvisioner {
        outcomes:
            Mutex<VecDeque<Result<ProvisionPolicyPrincipalResult, ProvisionPolicyPrincipalError>>>,
        commands: Mutex<Vec<ProvisionPolicyPrincipalCommand>>,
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
            "subject-001".to_owned(),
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

    impl MemoryRepo {
        fn with_registry() -> Arc<Self> {
            Arc::new(Self {
                state: Arc::new(Mutex::new(MemoryState {
                    now: INITIAL_BETA_END_UNIX_MICROS - 1_000_000_000,
                    beta_end: Some(INITIAL_BETA_END_UNIX_MICROS),
                    documents: sample_documents(),
                    registry_valid: true,
                    next_document_change: None,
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

        fn publish_registry(&self) {
            let mut state = self.state.lock().expect("memory policy lock");
            state.documents = sample_documents();
            state.registry_valid = true;
        }

        fn set_documents(&self, documents: Vec<Document>) {
            self.state.lock().expect("memory policy lock").documents = documents;
        }

        fn attempts(&self, key: &str) -> Vec<(i64, String)> {
            self.state
                .lock()
                .expect("memory policy lock")
                .by_key
                .get(key)
                .map(|row| row.attempts.clone())
                .unwrap_or_default()
        }

        fn revisions(&self, key: &str) -> Vec<Revision> {
            self.state
                .lock()
                .expect("memory policy lock")
                .by_key
                .get(key)
                .map(|row| row.revisions.clone())
                .unwrap_or_default()
        }
    }

    impl PrincipalMemory {
        fn missing() -> Self {
            Self {
                events: Vec::new(),
                revisions: Vec::new(),
                attempts: Vec::new(),
            }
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
                next_document_change: state.next_document_change,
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
                .or_insert_with(PrincipalMemory::missing);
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
            decision: Decision,
        ) -> Result<Revision, PolicyError> {
            let mut state = self.state.lock().expect("memory policy lock");
            let principal = state
                .by_key
                .entry(self.key.clone())
                .or_insert_with(PrincipalMemory::missing);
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
                .or_insert_with(PrincipalMemory::missing);
            principal.attempts.push((id, outcome.to_owned()));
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

    impl ScriptedProvisioner {
        fn new(
            outcomes: Vec<Result<ProvisionPolicyPrincipalResult, ProvisionPolicyPrincipalError>>,
        ) -> Arc<Self> {
            Arc::new(Self {
                outcomes: Mutex::new(VecDeque::from(outcomes)),
                commands: Mutex::new(Vec::new()),
            })
        }

        fn commands(&self) -> Vec<ProvisionPolicyPrincipalCommand> {
            self.commands.lock().expect("provision log").clone()
        }
    }

    #[async_trait]
    impl ProvisionPolicyPrincipal for ScriptedProvisioner {
        async fn provision(
            &self,
            command: ProvisionPolicyPrincipalCommand,
        ) -> Result<ProvisionPolicyPrincipalResult, ProvisionPolicyPrincipalError> {
            self.commands.lock().expect("provision log").push(command);
            self.outcomes
                .lock()
                .expect("provision script")
                .pop_front()
                .unwrap_or(Ok(ProvisionPolicyPrincipalResult::Created))
        }
    }

    fn sync(repo: Arc<MemoryRepo>, provisioner: Arc<ScriptedProvisioner>) -> SynchronizePolicy {
        SynchronizePolicy::new(repo, provisioner)
    }

    #[tokio::test]
    async fn persists_revision_before_port_and_reports_eligible_only_after_apply() {
        let repo = MemoryRepo::with_registry();
        let provisioner =
            ScriptedProvisioner::new(vec![Ok(ProvisionPolicyPrincipalResult::Created)]);
        let producer = sync(Arc::clone(&repo), Arc::clone(&provisioner));
        let state = producer
            .execute(
                KEY,
                &principal(true),
                Some((&operation_id(), accept_current())),
            )
            .await
            .expect("apply");
        assert_eq!(state.state, "eligible");
        assert!(state.email_verified);
        assert!(state.adult_confirmed);
        let revisions = repo.revisions(KEY);
        assert_eq!(revisions.len(), 1);
        assert!(revisions[0].applied);
        assert_eq!(revisions[0].policy_version, "account-policy-v1-1");
        let commands = provisioner.commands();
        assert_eq!(commands.len(), 1);
        assert_eq!(commands[0].policy_version, revisions[0].policy_version);
        assert_eq!(
            commands[0].decided_at,
            ServerInstant::from_unix_micros(revisions[0].decided_at)
        );
        assert_eq!(
            commands[0].valid_until,
            ServerInstant::from_unix_micros(revisions[0].decision.valid_until)
        );
        assert_eq!(commands[0].source_version, "account-policy-v1");
        assert_eq!(commands[0].lifecycle, PolicyLifecycle::Active);
        assert_eq!(
            commands[0].adult_eligibility,
            AdultEligibilityDecision::Unknown
        );
        assert!(commands[0].adult_evidence.is_none());
        assert_eq!(
            repo.attempts(KEY),
            vec![(revisions[0].id, "applied".to_owned())]
        );
    }

    #[tokio::test]
    async fn port_failure_never_reports_eligible_and_exact_retries_stored_command() {
        let repo = MemoryRepo::with_registry();
        let provisioner = ScriptedProvisioner::new(vec![
            Err(ProvisionPolicyPrincipalError::RepositoryUnavailable),
            Ok(ProvisionPolicyPrincipalResult::Unchanged),
        ]);
        let producer = sync(Arc::clone(&repo), Arc::clone(&provisioner));
        let first = producer
            .execute(
                KEY,
                &principal(true),
                Some((&operation_id(), accept_current())),
            )
            .await;
        assert!(matches!(first, Err(PolicyError::Unavailable)));
        assert_eq!(repo.revisions(KEY).len(), 1);
        assert!(!repo.revisions(KEY)[0].applied);
        assert_eq!(repo.attempts(KEY), vec![(1, "retry".to_owned())]);

        repo.set_now(repo.now() + 1);
        let second = producer
            .execute(KEY, &principal(true), None)
            .await
            .expect("exact retry");
        assert_eq!(second.state, "eligible");
        let commands = provisioner.commands();
        assert_eq!(commands.len(), 2);
        assert_eq!(commands[0], commands[1]);
        assert_eq!(repo.revisions(KEY).len(), 1);
        assert!(repo.revisions(KEY)[0].applied);
        assert_eq!(
            repo.attempts(KEY),
            vec![(1, "retry".to_owned()), (1, "applied".to_owned())]
        );
    }

    #[tokio::test]
    async fn expired_pending_revision_is_recorded_then_superseded_by_a_newer_one() {
        let repo = MemoryRepo::with_registry();
        let provisioner = ScriptedProvisioner::new(vec![
            Err(ProvisionPolicyPrincipalError::RepositoryUnavailable),
            Ok(ProvisionPolicyPrincipalResult::Created),
        ]);
        let producer = sync(Arc::clone(&repo), Arc::clone(&provisioner));
        let _ = producer
            .execute(
                KEY,
                &principal(true),
                Some((&operation_id(), accept_current())),
            )
            .await;
        let pending = repo.revisions(KEY)[0].clone();
        repo.set_now(pending.decision.valid_until);
        let recovered = producer
            .execute(KEY, &principal(true), None)
            .await
            .expect("supersede expired");
        assert_eq!(recovered.state, "eligible");
        let revisions = repo.revisions(KEY);
        assert_eq!(revisions.len(), 2);
        assert!(!revisions[0].applied);
        assert!(revisions[1].applied);
        assert_ne!(revisions[0].policy_version, revisions[1].policy_version);
        assert!(revisions[1].decided_at > revisions[0].decided_at);
        assert_eq!(
            repo.attempts(KEY),
            vec![
                (pending.id, "retry".to_owned()),
                (pending.id, "expired".to_owned()),
                (revisions[1].id, "applied".to_owned())
            ]
        );
        let commands = provisioner.commands();
        assert_eq!(commands.len(), 2);
        assert_ne!(commands[0].policy_version, commands[1].policy_version);
    }

    #[tokio::test]
    async fn operation_id_reuse_is_idempotent_or_conflict() {
        let repo = MemoryRepo::with_registry();
        let provisioner = ScriptedProvisioner::new(Vec::new());
        let producer = sync(Arc::clone(&repo), Arc::clone(&provisioner));
        let id = operation_id();
        producer
            .execute(KEY, &principal(true), Some((&id, accept_current())))
            .await
            .expect("first accept");
        repo.set_now(repo.now() + 1);
        let replay = producer
            .execute(KEY, &principal(true), Some((&id, accept_current())))
            .await
            .expect("identical retry");
        assert_eq!(replay.state, "eligible");
        repo.set_now(repo.now() + 1);
        let conflict = producer
            .execute(
                KEY,
                &principal(true),
                Some((
                    &id,
                    Mutation::Withdraw {
                        purpose: PURPOSE_TERMS.to_owned(),
                    },
                )),
            )
            .await;
        assert!(matches!(conflict, Err(PolicyError::Conflict)));
    }

    #[tokio::test]
    async fn unverified_email_and_empty_registry_never_report_eligible() {
        let repo = MemoryRepo::with_registry();
        let provisioner = ScriptedProvisioner::new(Vec::new());
        let unverified = sync(Arc::clone(&repo), Arc::clone(&provisioner))
            .execute(
                KEY,
                &principal(false),
                Some((&operation_id(), accept_current())),
            )
            .await
            .expect("unverified");
        assert_eq!(unverified.state, "consent_required");
        assert!(!unverified.email_verified);

        let empty = MemoryRepo::empty_registry();
        let missing = sync(empty, ScriptedProvisioner::new(Vec::new()))
            .execute(KEY, &principal(true), None)
            .await
            .expect("empty registry");
        assert_eq!(missing.state, "policy_unavailable");
        assert!(missing.documents.is_empty());
    }

    fn without_documents(
        repo: Arc<MemoryRepo>,
        provisioner: Arc<ScriptedProvisioner>,
    ) -> SynchronizePolicy {
        SynchronizePolicy::with_document_mode(repo, provisioner, DocumentMode::NotRequired)
    }

    #[tokio::test]
    async fn document_free_mode_gives_eligible_with_empty_registry_and_no_document() {
        let repo = MemoryRepo::empty_registry();
        let provisioner = ScriptedProvisioner::new(Vec::new());
        let producer = without_documents(Arc::clone(&repo), Arc::clone(&provisioner));
        assert_eq!(producer.document_mode(), DocumentMode::NotRequired);
        let state = producer
            .execute(KEY, &principal(true), None)
            .await
            .expect("document-free sync");
        assert_eq!(state.state, "eligible");
        assert!(state.email_verified);
        assert!(state.documents.is_empty());
        assert!(!state.adult_confirmed);
        let commands = provisioner.commands();
        assert_eq!(commands.len(), 1);
        assert!(is_eligible_command(&commands[0]));

        repo.set_now(repo.now() + 1);
        let accept = producer
            .execute(
                KEY,
                &principal(true),
                Some((&operation_id(), accept_current())),
            )
            .await;
        assert!(matches!(accept, Err(PolicyError::Conflict)));
        let snapshot = repo
            .lock(KEY)
            .await
            .expect("session")
            .snapshot()
            .await
            .expect("snapshot");
        assert!(snapshot.events.is_empty(), "no acceptance is recorded");
    }

    #[tokio::test]
    async fn document_free_mode_still_requires_verified_email_and_allowed_access() {
        let repo = MemoryRepo::empty_registry();
        let unverified = without_documents(Arc::clone(&repo), ScriptedProvisioner::new(Vec::new()))
            .execute(KEY, &principal(false), None)
            .await
            .expect("unverified");
        assert_eq!(unverified.state, "consent_required");
        assert!(unverified.documents.is_empty());

        let ended = MemoryRepo::empty_registry();
        ended.set_now(INITIAL_BETA_END_UNIX_MICROS + 1);
        let provisioner = ScriptedProvisioner::new(Vec::new());
        let denied = without_documents(ended, Arc::clone(&provisioner))
            .execute(KEY, &principal(true), None)
            .await
            .expect("denied access");
        assert_eq!(denied.state, "subscription_required");
        assert_eq!(
            provisioner.commands()[0].product_access,
            ProductAccessDecision::Denied
        );
    }

    #[tokio::test]
    async fn required_mode_over_document_free_revisions_asks_for_consent_again() {
        let repo = MemoryRepo::empty_registry();
        let provisioner = ScriptedProvisioner::new(Vec::new());
        let preview = without_documents(Arc::clone(&repo), Arc::clone(&provisioner))
            .execute(KEY, &principal(true), None)
            .await
            .expect("preview");
        assert_eq!(preview.state, "eligible");
        assert!(repo.revisions(KEY)[0].applied);

        repo.publish_registry();
        repo.set_now(repo.now() + 1);
        let required = sync(Arc::clone(&repo), Arc::clone(&provisioner));
        assert_eq!(required.document_mode(), DocumentMode::Required);
        let opened = required
            .execute(KEY, &principal(true), None)
            .await
            .expect("documents decide again");
        assert_eq!(opened.state, "consent_required");
        assert_eq!(opened.documents.len(), 2);
        let revisions = repo.revisions(KEY);
        assert_eq!(revisions.len(), 2);
        assert!(revisions[1].applied);
        assert_eq!(revisions[1].decision.consent, Consent::Unsatisfied);
        let commands = provisioner.commands();
        assert_eq!(commands.len(), 2);
        assert!(!is_eligible_command(&commands[1]));
    }

    #[tokio::test]
    async fn stale_accept_conflicts_and_optional_choices_do_not_gate_access() {
        let repo = MemoryRepo::with_registry();
        let provisioner = ScriptedProvisioner::new(Vec::new());
        let producer = sync(Arc::clone(&repo), Arc::clone(&provisioner));
        let stale = Mutation::Accept {
            documents: vec![
                ExactDocument {
                    purpose: PURPOSE_TERMS.to_owned(),
                    version: TERMS_V1.to_owned(),
                    digest: DIGEST_B.to_owned(),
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
            .execute(KEY, &principal(true), Some((&operation_id(), stale)))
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
        let with_choices = producer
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
            .expect("optional");
        assert_eq!(with_choices.state, "eligible");
        assert!(with_choices.analytics);
        assert!(with_choices.marketing);
    }

    #[tokio::test]
    async fn nonadvancing_clock_fails_closed_and_withdrawal_after_replay_is_not_eligible() {
        let repo = MemoryRepo::with_registry();
        let provisioner = ScriptedProvisioner::new(vec![
            Err(ProvisionPolicyPrincipalError::RepositoryUnavailable),
            Ok(ProvisionPolicyPrincipalResult::Created),
            Ok(ProvisionPolicyPrincipalResult::Updated),
        ]);
        let producer = sync(Arc::clone(&repo), Arc::clone(&provisioner));
        let _ = producer
            .execute(
                KEY,
                &principal(true),
                Some((&operation_id(), accept_current())),
            )
            .await;
        let withdraw = producer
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
            .await;
        assert!(matches!(withdraw, Err(PolicyError::Unavailable)));

        repo.set_now(repo.now() + 1);
        let after = producer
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
            .expect("withdraw after clock");
        assert_ne!(after.state, "eligible");
        assert_eq!(after.state, "consent_required");
    }

    #[tokio::test]
    async fn invalid_operation_id_and_unknown_withdraw_purpose_are_rejected() {
        let repo = MemoryRepo::with_registry();
        let producer = sync(repo, ScriptedProvisioner::new(Vec::new()));
        let bad_id = producer
            .execute(
                KEY,
                &principal(true),
                Some(("not-a-uuid", accept_current())),
            )
            .await;
        assert!(matches!(bad_id, Err(PolicyError::InvalidRequest)));
        let bad_purpose = producer
            .execute(
                KEY,
                &principal(true),
                Some((
                    &operation_id(),
                    Mutation::Withdraw {
                        purpose: PURPOSE_ANALYTICS.to_owned() + "-unknown",
                    },
                )),
            )
            .await;
        assert!(matches!(bad_purpose, Err(PolicyError::InvalidRequest)));
    }

    fn is_eligible_command(command: &ProvisionPolicyPrincipalCommand) -> bool {
        command.product_access == ProductAccessDecision::Allowed
            && command.required_consent == RequiredConsentDecision::Satisfied
    }

    #[tokio::test]
    async fn required_withdrawal_never_provisions_stale_eligible_pending_command() {
        let repo = MemoryRepo::with_registry();
        let provisioner = ScriptedProvisioner::new(vec![
            Err(ProvisionPolicyPrincipalError::RepositoryUnavailable),
            Ok(ProvisionPolicyPrincipalResult::Updated),
        ]);
        let producer = sync(Arc::clone(&repo), Arc::clone(&provisioner));
        let first = producer
            .execute(
                KEY,
                &principal(true),
                Some((&operation_id(), accept_current())),
            )
            .await;
        assert!(matches!(first, Err(PolicyError::Unavailable)));
        assert_eq!(provisioner.commands().len(), 1);
        assert!(is_eligible_command(&provisioner.commands()[0]));
        assert!(!repo.revisions(KEY)[0].applied);

        let blocked = producer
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
            .await;
        assert!(matches!(blocked, Err(PolicyError::Unavailable)));
        assert_eq!(provisioner.commands().len(), 1);
        assert!(repo.revisions(KEY)[0].superseded);
        assert!(!repo.revisions(KEY)[0].applied);

        repo.set_now(repo.now() + 1);
        let recovered = producer
            .execute(KEY, &principal(true), None)
            .await
            .expect("fail closed");
        assert_eq!(recovered.state, "consent_required");
        let commands = provisioner.commands();
        assert_eq!(commands.len(), 2);
        assert!(!commands.iter().skip(1).any(is_eligible_command));
        assert_eq!(commands[1].product_access, ProductAccessDecision::Allowed);
        assert_eq!(
            commands[1].required_consent,
            RequiredConsentDecision::Unsatisfied
        );
        let revisions = repo.revisions(KEY);
        assert_eq!(revisions.len(), 2);
        assert!(!revisions[0].applied);
        assert!(revisions[0].superseded);
        assert!(revisions[1].applied);
        assert!(!is_eligible_command(&commands[1]));
    }

    #[tokio::test]
    async fn exact_accept_retry_after_required_document_version_change_is_idempotent() {
        let repo = MemoryRepo::with_registry();
        let provisioner = ScriptedProvisioner::new(Vec::new());
        let producer = sync(Arc::clone(&repo), Arc::clone(&provisioner));
        let id = operation_id();
        producer
            .execute(KEY, &principal(true), Some((&id, accept_current())))
            .await
            .expect("first accept");
        repo.set_now(repo.now() + 1);
        repo.set_documents(vec![
            Document {
                purpose: PURPOSE_TERMS.to_owned(),
                version: "terms-v2".to_owned(),
                digest: DIGEST_B.to_owned(),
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
        ]);
        let replay = producer
            .execute(KEY, &principal(true), Some((&id, accept_current())))
            .await
            .expect("exact retry after registry change");
        assert_eq!(replay.state, "consent_required");
        let conflict = producer
            .execute(
                KEY,
                &principal(true),
                Some((
                    &id,
                    Mutation::Withdraw {
                        purpose: PURPOSE_TERMS.to_owned(),
                    },
                )),
            )
            .await;
        assert!(matches!(conflict, Err(PolicyError::Conflict)));
    }

    #[tokio::test]
    async fn failed_eligible_provision_is_not_replayed_after_required_document_change() {
        let repo = MemoryRepo::with_registry();
        let provisioner = ScriptedProvisioner::new(vec![
            Err(ProvisionPolicyPrincipalError::RepositoryUnavailable),
            Ok(ProvisionPolicyPrincipalResult::Updated),
        ]);
        let producer = sync(Arc::clone(&repo), Arc::clone(&provisioner));
        let id = operation_id();
        let first = producer
            .execute(KEY, &principal(true), Some((&id, accept_current())))
            .await;
        assert!(matches!(first, Err(PolicyError::Unavailable)));
        assert_eq!(provisioner.commands().len(), 1);
        assert!(is_eligible_command(&provisioner.commands()[0]));
        assert!(!repo.revisions(KEY)[0].applied);

        repo.set_now(repo.now() + 1);
        repo.set_documents(vec![
            Document {
                purpose: PURPOSE_TERMS.to_owned(),
                version: "terms-v2".to_owned(),
                digest: DIGEST_B.to_owned(),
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
        ]);
        let recovered = producer
            .execute(KEY, &principal(true), Some((&id, accept_current())))
            .await
            .expect("fail closed after registry change");
        assert_eq!(recovered.state, "consent_required");
        let commands = provisioner.commands();
        assert_eq!(commands.len(), 2);
        assert!(!commands.iter().skip(1).any(is_eligible_command));
        assert_eq!(commands[1].product_access, ProductAccessDecision::Allowed);
        assert_eq!(
            commands[1].required_consent,
            RequiredConsentDecision::Unsatisfied
        );
        let revisions = repo.revisions(KEY);
        assert_eq!(revisions.len(), 2);
        assert!(!revisions[0].applied);
        assert!(revisions[0].superseded);
        assert!(revisions[1].applied);
        assert!(!is_eligible_command(&commands[1]));
    }

    #[tokio::test]
    async fn observed_retry_class_is_closed_and_omits_principal_material() {
        let repo = MemoryRepo::with_registry();
        let provisioner = ScriptedProvisioner::new(vec![
            Err(ProvisionPolicyPrincipalError::RepositoryUnavailable),
            Ok(ProvisionPolicyPrincipalResult::Created),
        ]);
        let producer = sync(Arc::clone(&repo), Arc::clone(&provisioner));
        let id = operation_id();
        let failed = producer
            .execute_observed(KEY, &principal(true), Some((&id, accept_current())))
            .await;
        assert!(matches!(failed.result, Err(PolicyError::Unavailable)));
        assert_eq!(failed.retry, PolicyRetryClass::ProvisionRetry);
        let rendered = format!("{:?}", failed.retry);
        assert!(!rendered.contains(KEY));
        assert!(!rendered.contains("subject-001"));
        assert!(!rendered.contains(DIGEST_A));

        repo.set_now(repo.now() + 1);
        let applied = producer.execute_observed(KEY, &principal(true), None).await;
        assert_eq!(applied.result.expect("retry apply").state, "eligible");
        assert_eq!(applied.retry, PolicyRetryClass::Applied);

        let replay = producer
            .execute_observed(KEY, &principal(true), Some((&id, accept_current())))
            .await;
        assert_eq!(replay.result.expect("exact replay").state, "eligible");
        assert_eq!(replay.retry, PolicyRetryClass::ExactReplay);

        let invalid = producer
            .execute_observed(
                KEY,
                &principal(true),
                Some(("not-a-uuid", accept_current())),
            )
            .await;
        assert!(matches!(invalid.result, Err(PolicyError::InvalidRequest)));
        assert_eq!(invalid.retry, PolicyRetryClass::None);
        for class in [
            PolicyRetryClass::None,
            PolicyRetryClass::ExactReplay,
            PolicyRetryClass::Applied,
            PolicyRetryClass::ProvisionRetry,
            PolicyRetryClass::Expired,
        ] {
            assert!(
                class
                    .as_str()
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c == '_')
            );
        }
    }
}
