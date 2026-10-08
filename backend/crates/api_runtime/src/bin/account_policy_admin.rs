//! One-shot admin; admin connection never enters HTTP settings or output.
use account_policy::application::{PolicyError, admin::parse};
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
    let url = std::env::var("LEWO_DATABASE_ACCOUNT_POLICY_ADMIN_URL")
        .map_err(|_| PolicyError::Unavailable)?;
    let operator =
        std::env::var("LEWO_ACCOUNT_POLICY_OPERATOR_ID").map_err(|_| PolicyError::Unavailable)?;
    let path = std::env::var("LEWO_KEY_OPERATION_DIGEST_HMAC_PATH")
        .map_err(|_| PolicyError::Unavailable)?;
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
