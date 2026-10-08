use super::digest::PrincipalDigest;
use crate::application::{
    PolicyError,
    admin::{AdminCommand, bounded_text},
};
use sqlx::{Acquire, PgPool, Row};
const ISSUER: &str = "https://securetoken.google.com/lewo-prod";
fn unavailable(_: sqlx::Error) -> PolicyError {
    PolicyError::Unavailable
}
async fn instant(pool: &PgPool, value: &str) -> Result<i64, PolicyError> {
    // PostgreSQL validates calendar/offset; lexical contract requires RFC3339, not SQL date aliases.
    let valid:bool=sqlx::query_scalar("SELECT $1 ~ '^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}([.][0-9]{1,6})?(Z|[+-][0-9]{2}:[0-9]{2})$'")
        .bind(value).fetch_one(pool).await.map_err(unavailable)?;
    if !valid {
        return Err(PolicyError::InvalidRequest);
    }
    sqlx::query_scalar("SELECT (extract(epoch FROM $1::timestamptz)*1000000)::bigint")
        .bind(value)
        .fetch_one(pool)
        .await
        .map_err(|_| PolicyError::InvalidRequest)
}
pub(crate) async fn execute(
    pool: &PgPool,
    secret: Vec<u8>,
    operator: &str,
    command: AdminCommand,
) -> Result<serde_json::Value, PolicyError> {
    if !bounded_text(operator, 128) {
        return Err(PolicyError::InvalidRequest);
    }
    let safe:bool=sqlx::query_scalar("SELECT NOT r.rolsuper AND NOT r.rolcreaterole AND NOT r.rolcreatedb AND pg_has_role(current_user,'lewo_account_policy_admin','member') AND NOT pg_has_role(current_user,'lewo_account_policy_runtime','member') FROM pg_roles r WHERE r.rolname=current_user")
        .fetch_one(pool).await.map_err(unavailable)?;
    if !safe {
        return Err(PolicyError::Unavailable);
    }
    let digest = PrincipalDigest::new(secret)?;
    match command {
        AdminCommand::BetaStatus => {
            let end: Option<i64> = sqlx::query_scalar(
                "SELECT ends_at FROM account_policy.beta_revisions ORDER BY revision DESC LIMIT 1",
            )
            .fetch_optional(pool)
            .await
            .map_err(unavailable)?;
            Ok(serde_json::json!({"endsAtUnixMicros":end}))
        }
        AdminCommand::BetaEnd { end, reason } => {
            let end = instant(pool, &end).await?;
            sqlx::query("INSERT INTO account_policy.beta_revisions(ends_at,operator_id,reason) VALUES($1,$2,$3)")
                .bind(end).bind(operator).bind(reason).execute(pool).await.map_err(unavailable)?;
            Ok(serde_json::json!({"status":"recorded"}))
        }
        AdminCommand::Status { uid } => {
            let key = digest.key(ISSUER, &uid)?;
            let row=sqlx::query("SELECT status,starts_at,ends_at, (status='granted' AND starts_at <= (extract(epoch FROM clock_timestamp())*1000000)::bigint AND (ends_at IS NULL OR ends_at > (extract(epoch FROM clock_timestamp())*1000000)::bigint)) AS active FROM account_policy.entitlement_revisions WHERE principal_key=$1 ORDER BY revision DESC LIMIT 1")
                .bind(key).fetch_optional(pool).await.map_err(unavailable)?;
            match row {
                None => Ok(serde_json::json!({"status":"absent","active":false})),
                Some(r) => Ok(
                    serde_json::json!({"status":r.try_get::<String,_>("status").map_err(unavailable)?,"startsAtUnixMicros":r.try_get::<i64,_>("starts_at").map_err(unavailable)?,"endsAtUnixMicros":r.try_get::<Option<i64>,_>("ends_at").map_err(unavailable)?,"active":r.try_get::<bool,_>("active").map_err(unavailable)?}),
                ),
            }
        }
        command => {
            let (uid, start, end, reason, status) = match command {
                AdminCommand::Grant {
                    uid,
                    start,
                    end,
                    reason,
                } => {
                    let start = instant(pool, &start).await?;
                    let end = match end {
                        Some(e) => Some(instant(pool, &e).await?),
                        None => None,
                    };
                    if end.is_some_and(|e| e <= start) {
                        return Err(PolicyError::InvalidRequest);
                    }
                    (uid, start, end, reason, "granted")
                }
                AdminCommand::Revoke { uid, reason } => (uid, 0, None, reason, "revoked"),
                _ => return Err(PolicyError::InvalidRequest),
            };
            let key = digest.key(ISSUER, &uid)?;
            let mut connection = pool.acquire().await.map_err(unavailable)?;
            let mut tx = connection.begin().await.map_err(unavailable)?;
            sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,4004))")
                .bind(&key)
                .execute(&mut *tx)
                .await
                .map_err(unavailable)?;
            sqlx::query("INSERT INTO account_policy.entitlement_revisions(principal_key,status,starts_at,ends_at,operator_id,reason) VALUES($1,$2,$3,$4,$5,$6)")
                .bind(key).bind(status).bind(start).bind(end).bind(operator).bind(reason).execute(&mut *tx).await.map_err(unavailable)?;
            tx.commit().await.map_err(unavailable)?;
            Ok(serde_json::json!({"status":status}))
        }
    }
}
