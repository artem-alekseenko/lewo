//! Process document-origin binding.
//!
//! Callers pass values already read from process environment or from
//! `FirebaseVerifierSettings`. The constructor has no request parameter.
//! HTTP bodies, headers, cookies, and CLI flags cannot supply these values.

use super::PolicyError;
use super::admin::CANONICAL_FIREBASE_ISSUER;

/// Environment key for the document-origin context. Unset means production.
pub const DOCUMENT_ORIGIN_CONTEXT_ENV: &str = "LEWO_DOCUMENT_ORIGIN_CONTEXT";

pub const PRODUCTION_DOCUMENT_ORIGIN_CONTEXT: &str = "lewo-prod";
pub const ISOLATED_DOCUMENT_ORIGIN_CONTEXT: &str = "lewo-test";
pub const ISOLATED_FIREBASE_PROJECT_ID: &str = "lewo-test";
pub const ISOLATED_FIREBASE_ISSUER: &str = "https://securetoken.google.com/lewo-test";

/// Byte-for-byte the 5001 production source check.
pub const PRODUCTION_SOURCE_PATTERN: &str = r"^https://lewo[.]app/legal/[a-zA-Z0-9/_.-]+$";
pub const ISOLATED_SOURCE_PATTERN: &str = r"^https://test[.]lewo[.]app/legal/[a-zA-Z0-9/_.-]+$";

/// Guided composition value that installs the synthetic bearer verifier.
pub const GUIDED_TEST_AUTH_COMPOSITION: &str = "test";

/// Active source pattern and the admin digest issuer for one process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DocumentOriginBinding {
    source_pattern: &'static str,
    admin_issuer: &'static str,
}

impl DocumentOriginBinding {
    #[must_use]
    pub const fn production() -> Self {
        Self {
            source_pattern: PRODUCTION_SOURCE_PATTERN,
            admin_issuer: CANONICAL_FIREBASE_ISSUER,
        }
    }

    #[must_use]
    pub const fn source_pattern(self) -> &'static str {
        self.source_pattern
    }

    #[must_use]
    pub const fn admin_issuer(self) -> &'static str {
        self.admin_issuer
    }
}

/// Environment values already loaded by the process.
///
/// `None` means that variable is absent. A present blank or whitespace-only
/// value stays `Some` and is not an unset variable.
#[derive(Clone, Copy, Debug)]
pub struct DocumentOriginInputs<'a> {
    pub context: Option<&'a str>,
    pub project_id: Option<&'a str>,
    pub issuer: Option<&'a str>,
    pub guided_auth_composition: Option<&'a str>,
}

/// Fail closed unless the process is production or the exact isolated pair.
///
/// Production is unset context or exactly `lewo-prod`. The project id and issuer
/// arguments do not select the production origin or the production admin issuer.
/// An isolated binding requires context `lewo-test`, project id `lewo-test`,
/// issuer `https://securetoken.google.com/lewo-test` (or unset, so the admin
/// process derives that issuer), and `guided_auth_composition` absent. Any
/// present guided-auth value, including blank or whitespace, fails closed.
#[must_use = "a rejected binding must stop process start"]
pub fn document_origin_binding(
    inputs: DocumentOriginInputs<'_>,
) -> Result<DocumentOriginBinding, PolicyError> {
    match inputs.context {
        None | Some(PRODUCTION_DOCUMENT_ORIGIN_CONTEXT) => Ok(DocumentOriginBinding::production()),
        Some(ISOLATED_DOCUMENT_ORIGIN_CONTEXT) => isolated_binding(inputs),
        Some(_) => Err(PolicyError::Unavailable),
    }
}

fn isolated_binding(
    inputs: DocumentOriginInputs<'_>,
) -> Result<DocumentOriginBinding, PolicyError> {
    if inputs.guided_auth_composition.is_some() {
        return Err(PolicyError::Unavailable);
    }
    if inputs.project_id != Some(ISOLATED_FIREBASE_PROJECT_ID) {
        return Err(PolicyError::Unavailable);
    }
    match inputs.issuer {
        None | Some(ISOLATED_FIREBASE_ISSUER) => Ok(DocumentOriginBinding {
            source_pattern: ISOLATED_SOURCE_PATTERN,
            admin_issuer: ISOLATED_FIREBASE_ISSUER,
        }),
        Some(_) => Err(PolicyError::Unavailable),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn production_inputs<'a>(
        context: Option<&'a str>,
        project_id: Option<&'a str>,
    ) -> DocumentOriginInputs<'a> {
        DocumentOriginInputs {
            context,
            project_id,
            issuer: Some("https://securetoken.google.com/lewo-prod"),
            guided_auth_composition: None,
        }
    }

    fn assert_production(binding: DocumentOriginBinding) {
        assert_eq!(binding.source_pattern(), PRODUCTION_SOURCE_PATTERN);
        assert_eq!(binding.admin_issuer(), CANONICAL_FIREBASE_ISSUER);
        assert!(!binding.source_pattern().contains("test"));
    }

    fn assert_rejected(inputs: DocumentOriginInputs<'_>) {
        let error = document_origin_binding(inputs).expect_err("mismatched pair");
        let rendered = format!("{error:?} {error}");
        assert!(matches!(error, PolicyError::Unavailable));
        assert!(!rendered.contains("test.lewo.app"));
        assert!(!rendered.contains(ISOLATED_SOURCE_PATTERN));
        assert!(!rendered.contains("https://"));
    }

    #[test]
    fn production_binding_is_default_for_unset_and_lewo_prod() {
        for context in [None, Some(PRODUCTION_DOCUMENT_ORIGIN_CONTEXT)] {
            for project_id in [Some("lewo-test"), Some("demo-project"), None] {
                let binding = document_origin_binding(production_inputs(context, project_id))
                    .expect("production binding");
                assert_production(binding);
            }
        }
        let hostile_issuer = DocumentOriginInputs {
            context: None,
            project_id: Some(ISOLATED_FIREBASE_PROJECT_ID),
            issuer: Some("https://evil.example/issuer"),
            guided_auth_composition: Some(GUIDED_TEST_AUTH_COMPOSITION),
        };
        assert_production(document_origin_binding(hostile_issuer).expect("production binding"));
    }

    #[test]
    fn isolated_binding_requires_exact_pair() {
        let binding = document_origin_binding(DocumentOriginInputs {
            context: Some(ISOLATED_DOCUMENT_ORIGIN_CONTEXT),
            project_id: Some(ISOLATED_FIREBASE_PROJECT_ID),
            issuer: Some(ISOLATED_FIREBASE_ISSUER),
            guided_auth_composition: None,
        })
        .expect("isolated binding");
        assert_eq!(binding.source_pattern(), ISOLATED_SOURCE_PATTERN);
        assert_eq!(binding.admin_issuer(), ISOLATED_FIREBASE_ISSUER);
        assert!(!binding.source_pattern().contains("https://lewo[.]app"));

        let derived = document_origin_binding(DocumentOriginInputs {
            context: Some(ISOLATED_DOCUMENT_ORIGIN_CONTEXT),
            project_id: Some(ISOLATED_FIREBASE_PROJECT_ID),
            issuer: None,
            guided_auth_composition: None,
        })
        .expect("admin derives the isolated issuer");
        assert_eq!(derived.admin_issuer(), ISOLATED_FIREBASE_ISSUER);
        assert_eq!(derived.source_pattern(), ISOLATED_SOURCE_PATTERN);
    }

    #[test]
    fn isolated_binding_rejects_mismatched_pair() {
        for project_id in [
            Some("lewo-prod"),
            Some("demo-project"),
            Some(""),
            Some("lewo-test.evil"),
            Some("LEWO-TEST"),
            None,
        ] {
            assert_rejected(DocumentOriginInputs {
                context: Some(ISOLATED_DOCUMENT_ORIGIN_CONTEXT),
                project_id,
                issuer: Some(ISOLATED_FIREBASE_ISSUER),
                guided_auth_composition: None,
            });
        }
        for issuer in [
            Some("https://securetoken.google.com/lewo-prod"),
            Some("https://securetoken.google.com/lewo-test/"),
            Some("https://securetoken.google.com/lewo-test "),
            Some("HTTPS://securetoken.google.com/lewo-test"),
            Some(""),
        ] {
            assert_rejected(DocumentOriginInputs {
                context: Some(ISOLATED_DOCUMENT_ORIGIN_CONTEXT),
                project_id: Some(ISOLATED_FIREBASE_PROJECT_ID),
                issuer,
                guided_auth_composition: None,
            });
        }
        for guided_auth in [GUIDED_TEST_AUTH_COMPOSITION, "", " ", "\t", " \t ", " test"] {
            assert_rejected(DocumentOriginInputs {
                context: Some(ISOLATED_DOCUMENT_ORIGIN_CONTEXT),
                project_id: Some(ISOLATED_FIREBASE_PROJECT_ID),
                issuer: Some(ISOLATED_FIREBASE_ISSUER),
                guided_auth_composition: Some(guided_auth),
            });
        }
        for context in ["test", "production", "lewo-prod ", "LEWO-PROD", ""] {
            assert_rejected(DocumentOriginInputs {
                context: Some(context),
                project_id: Some(ISOLATED_FIREBASE_PROJECT_ID),
                issuer: Some(ISOLATED_FIREBASE_ISSUER),
                guided_auth_composition: None,
            });
        }
    }
}
