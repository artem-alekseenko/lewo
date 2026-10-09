//! One-shot admin; admin connection never enters HTTP settings or output.
use account_policy::application::{
    PolicyError,
    admin::{operator_is_bounded, parse},
};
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
    let result = account_policy::interface::administer(&pool, secret, &operator, command).await;
    pool.close().await;
    result
}

fn required_env(name: &'static str) -> Result<String, PolicyError> {
    std::env::var(name).map_err(|_| PolicyError::Unavailable)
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
}
