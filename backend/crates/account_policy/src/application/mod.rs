//! Application orchestration and repository ports; no SQL or HTTP framework.
pub mod admin;
pub mod rights;
use crate::domain::{self, Access, Consent, Decision, Entitlement};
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
    pub decided_at: i64,
    pub decision: Decision,
    pub applied: bool,
}
#[async_trait]
pub trait PolicySession: Send {
    async fn snapshot(&mut self) -> Result<Snapshot, PolicyError>;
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

#[derive(Default)]
struct Evidence {
    documents: Vec<ExactDocument>,
    adult: bool,
    analytics: bool,
    marketing: bool,
}
fn evidence(events: &[Mutation]) -> Evidence {
    let mut result = Evidence::default();
    for event in events {
        match event {
            Mutation::Accept {
                documents,
                adult_confirmed,
            } => {
                result.documents = documents.clone();
                result.adult = *adult_confirmed;
            }
            Mutation::Choices {
                analytics,
                marketing,
            } => {
                result.analytics = *analytics;
                result.marketing = *marketing;
            }
            Mutation::Withdraw { purpose } => match purpose.as_str() {
                "adult" => result.adult = false,
                "analytics" => result.analytics = false,
                "marketing" => result.marketing = false,
                _ => result.documents.retain(|doc| &doc.purpose != purpose),
            },
        }
    }
    result
}

pub struct SynchronizePolicy {
    repository: Arc<dyn PolicyRepository>,
    provisioner: Arc<dyn ProvisionPolicyPrincipal>,
}
impl SynchronizePolicy {
    pub fn new(
        repository: Arc<dyn PolicyRepository>,
        provisioner: Arc<dyn ProvisionPolicyPrincipal>,
    ) -> Self {
        Self {
            repository,
            provisioner,
        }
    }
    pub async fn execute(
        &self,
        key: &str,
        principal: &VerifiedExternalPrincipal,
        mutation: Option<(&str, Mutation)>,
    ) -> Result<PolicyState, PolicyError> {
        let mut session = self.repository.lock(key).await?;
        let before = session.snapshot().await?;
        if let Some((id, event)) = mutation {
            shared_kernel::AccountBindingId::try_from_canonical_uuid_text(id)
                .map_err(|_| PolicyError::InvalidRequest)?;
            match &event {
                Mutation::Accept {
                    documents,
                    adult_confirmed,
                } => {
                    if !before.registry_valid
                        || !*adult_confirmed
                        || documents.len() != 2
                        || before
                            .documents
                            .iter()
                            .any(|d| documents.iter().filter(|v| **v == d.exact()).count() != 1)
                    {
                        return Err(PolicyError::Conflict);
                    }
                }
                Mutation::Withdraw { purpose }
                    if !["terms", "privacy", "adult", "analytics", "marketing"]
                        .contains(&purpose.as_str()) =>
                {
                    return Err(PolicyError::InvalidRequest);
                }
                _ => {}
            }
            session.append_event(id, &event).await?;
        }
        // Replay the entire previous command after a crash, never rebuild its timestamps.
        if let Some(pending) = session.latest().await?.filter(|r| !r.applied) {
            let now = session.snapshot().await?.now;
            if pending.decision.valid_until <= now {
                session.attempt(pending.id, "expired").await?;
            } else {
                self.apply(&mut *session, principal, &pending).await?;
            }
        }
        let snapshot = session.snapshot().await?;
        let ev = evidence(&snapshot.events);
        let satisfied = ev.adult
            && snapshot.documents.len() == 2
            && snapshot
                .documents
                .iter()
                .all(|d| ev.documents.contains(&d.exact()));
        let email = principal.trusted_claims().email_verified();
        let decision = domain::decide(
            snapshot.now,
            snapshot.beta_end,
            snapshot.registry_valid,
            email,
            satisfied,
            snapshot.entitlement,
            snapshot.next_document_change,
        );
        let prior = session.latest().await?;
        let revision = if let Some(prior) = prior.filter(|p| {
            p.applied
                && p.decision.access == decision.access
                && p.decision.consent == decision.consent
                && p.decision.valid_until > snapshot.now
                && p.decision.valid_until <= decision.valid_until
        }) {
            prior
        } else {
            if session
                .latest()
                .await?
                .is_some_and(|p| p.decided_at >= snapshot.now)
            {
                return Err(PolicyError::Unavailable);
            }
            session.append_revision(snapshot.now, decision).await?
        };
        if !revision.applied {
            self.apply(&mut *session, principal, &revision).await?;
        }
        let state = match (decision.access, decision.consent) {
            (Access::Unavailable, _) | (_, Consent::Unavailable) => "policy_unavailable",
            (Access::Denied, _) => "subscription_required",
            (_, Consent::Unsatisfied) => "consent_required",
            (Access::Allowed, Consent::Satisfied) => "eligible",
        };
        Ok(PolicyState {
            state,
            email_verified: email,
            documents: snapshot.documents,
            adult_confirmed: ev.adult,
            analytics: ev.analytics,
            marketing: ev.marketing,
        })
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
            policy_version: format!("account-policy-v1-{}", r.id),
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
