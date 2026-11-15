//! One-shot admin; admin connection never enters HTTP settings or output.
use account_policy::application::{
    PolicyError,
    admin::{operator_is_bounded, parse},
    document_origin::{
        DOCUMENT_ORIGIN_CONTEXT_ENV, DocumentOriginBinding, DocumentOriginInputs,
        document_origin_binding,
    },
};
use account_policy::interface::administer_with_binding;
use sqlx::{
    ConnectOptions,
    postgres::{PgConnectOptions, PgPoolOptions},
};

#[tokio::main]
async fn main() {
    match run().await {
        Ok(result) => println!("{result}"),
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    }
}
async fn run() -> Result<serde_json::Value, PolicyError> {
    let command = parse(&std::env::args().skip(1).collect::<Vec<_>>())?;
    let binding = document_origin_from_env()?;
    let url = required_env("LEWO_DATABASE_ACCOUNT_POLICY_ADMIN_URL")?;
    let operator = required_env("LEWO_ACCOUNT_POLICY_OPERATOR_ID")?;
    if !operator_is_bounded(&operator) {
        return Err(PolicyError::InvalidRequest);
    }
    let path = required_env("LEWO_KEY_OPERATION_DIGEST_HMAC_PATH")?;
    let secret = api_runtime::config::load_hmac_secret_bytes(std::path::Path::new(&path))
        .map_err(|_| PolicyError::Unavailable)?;
    let options = url
        .parse::<PgConnectOptions>()
        .map_err(|_| PolicyError::Unavailable)?
        .disable_statement_logging();
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .acquire_timeout(std::time::Duration::from_secs(5))
        .connect_with(options)
        .await
        .map_err(|_| PolicyError::Unavailable)?;
    let result = administer_with_binding(&pool, secret, &operator, binding, command).await;
    pool.close().await;
    result
}

fn required_env(name: &'static str) -> Result<String, PolicyError> {
    std::env::var(name).map_err(|_| PolicyError::Unavailable)
}

/// Production admin keeps the canonical issuer when the context is unset.
/// Isolated admin derives its issuer from the exact pair, never from argv.
fn document_origin_from_env() -> Result<DocumentOriginBinding, PolicyError> {
    let context = std::env::var(DOCUMENT_ORIGIN_CONTEXT_ENV).ok();
    let project_id = std::env::var("LEWO_FIREBASE_PROJECT_ID").ok();
    let issuer = std::env::var("LEWO_FIREBASE_ISSUER_URL").ok();
    let guided = std::env::var("LEWO_GUIDED_AUTH_COMPOSITION").ok();
    document_origin_binding(DocumentOriginInputs {
        context: context.as_deref(),
        project_id: project_id.as_deref(),
        issuer: issuer.as_deref(),
        guided_auth_composition: guided.as_deref(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_admin_env_is_unavailable_without_echoing_names_or_secrets() {
        let error = required_env("LEWO_ACCOUNT_POLICY_ADMIN_TEST_MISSING_VAR").unwrap_err();
        let text = format!("{error:?} {error}");
        assert!(matches!(error, PolicyError::Unavailable));
        assert!(!text.contains("LEWO_ACCOUNT_POLICY_ADMIN_TEST_MISSING_VAR"));
        assert!(!text.contains("private-uid"));
        assert!(!text.contains("postgres://"));
        assert!(!text.contains("secret-token"));
    }

    #[test]
    fn admin_binding_is_not_taken_from_argv() {
        let source = include_str!("account_policy_admin.rs");
        let production = source
            .split("#[cfg(test)]")
            .next()
            .expect("production source");
        assert!(production.contains("document_origin_binding"));
        assert!(!production.contains("--issuer"));
        let subject = "synthetic-subject";
        let error = parse(&[
            "status".into(),
            "--firebase-uid".into(),
            subject.into(),
            "--issuer".into(),
            "https://securetoken.google.com/lewo-test".into(),
        ])
        .expect_err("issuer flag");
        let rendered = format!("{error:?} {error}");
        assert!(matches!(error, PolicyError::InvalidRequest));
        assert!(!rendered.contains(subject));
        assert!(!rendered.contains("securetoken"));
        let status =
            parse(&["status".into(), "--firebase-uid".into(), subject.into()]).expect("status");
        let debug = format!("{status:?}");
        assert!(debug.contains("REDACTED"));
        assert!(!debug.contains(subject));
    }
}
