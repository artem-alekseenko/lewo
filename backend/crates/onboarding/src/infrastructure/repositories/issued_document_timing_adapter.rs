//! Application-port adapter for issued-document timing lookup (ADR-0007).
//!
//! Reads owner-scoped issued resolution rows. Client fields are never authority
//! for [`shared_kernel::AccountBindingId`]. Allowlist version matches the guided
//! baseline used at document issuance.

use async_trait::async_trait;
use shared_kernel::{AccountBindingId, ProductUserId, ServerInstant};
use sqlx::{PgPool, Row};

use crate::application::IssuedDocumentTimingContext;
use crate::domain::screen_document::ScreenDocumentId;
use crate::interface::issued_document::{
    IssuedDocumentTimingLookup, IssuedDocumentTimingLookupError,
};

/// Reviewed allowlist version written with assigned-delivery timing anchors.
const GUIDED_BASELINE_ALLOWLIST_VERSION: u32 = 1;

/// PostgreSQL lookup of issued document timing context.
pub(crate) struct SqlxIssuedDocumentTimingLookup {
    pool: PgPool,
}

impl SqlxIssuedDocumentTimingLookup {
    #[must_use]
    pub(crate) fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl IssuedDocumentTimingLookup for SqlxIssuedDocumentTimingLookup {
    async fn lookup(
        &self,
        owner: ProductUserId,
        document_id: ScreenDocumentId,
    ) -> Result<Option<IssuedDocumentTimingContext>, IssuedDocumentTimingLookupError> {
        let document_bytes = document_id.as_bytes();
        let row = sqlx::query(
            "SELECT product_user_id::pg_catalog.text AS product_user_id,
                    account_binding_id::pg_catalog.text AS account_binding_id,
                    (EXTRACT(EPOCH FROM expires_at) * 1000000)::bigint AS expires_at_micros
               FROM onboarding.screen_document_resolutions
              WHERE document_id = $1::uuid
                AND resolution_state = 'issued'
              LIMIT 1",
        )
        .bind(uuid_text(&document_bytes))
        .fetch_optional(&self.pool)
        .await
        .map_err(|_| IssuedDocumentTimingLookupError::Unavailable)?;

        let Some(row) = row else {
            return Ok(None);
        };
        let owner_text: String = row
            .try_get("product_user_id")
            .map_err(|_| IssuedDocumentTimingLookupError::Unavailable)?;
        let stored_owner =
            parse_uuid_text(&owner_text).ok_or(IssuedDocumentTimingLookupError::Unavailable)?;
        if &stored_owner != owner.as_bytes() {
            return Ok(None);
        }
        let binding_text: String = row
            .try_get("account_binding_id")
            .map_err(|_| IssuedDocumentTimingLookupError::Unavailable)?;
        let account_binding_id = AccountBindingId::try_from_canonical_uuid_text(&binding_text)
            .map_err(|_| IssuedDocumentTimingLookupError::Unavailable)?;
        let expires_at_micros: i64 = row
            .try_get("expires_at_micros")
            .map_err(|_| IssuedDocumentTimingLookupError::Unavailable)?;
        Ok(Some(IssuedDocumentTimingContext::new(
            account_binding_id,
            ServerInstant::from_unix_micros(expires_at_micros),
            GUIDED_BASELINE_ALLOWLIST_VERSION,
        )))
    }
}

fn uuid_text(bytes: &[u8; 16]) -> String {
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0],
        bytes[1],
        bytes[2],
        bytes[3],
        bytes[4],
        bytes[5],
        bytes[6],
        bytes[7],
        bytes[8],
        bytes[9],
        bytes[10],
        bytes[11],
        bytes[12],
        bytes[13],
        bytes[14],
        bytes[15]
    )
}

fn parse_uuid_text(value: &str) -> Option<[u8; 16]> {
    if value.len() != 36
        || value.as_bytes().get(8) != Some(&b'-')
        || value.as_bytes().get(13) != Some(&b'-')
        || value.as_bytes().get(18) != Some(&b'-')
        || value.as_bytes().get(23) != Some(&b'-')
    {
        return None;
    }
    let compact: String = value
        .chars()
        .filter(|character| *character != '-')
        .collect();
    if compact.len() != 32 {
        return None;
    }
    let mut bytes = [0_u8; 16];
    for (index, chunk) in compact.as_bytes().as_chunks::<2>().0.iter().enumerate() {
        let high = hex_nibble(chunk[0])?;
        let low = hex_nibble(chunk[1])?;
        bytes[index] = (high << 4) | low;
    }
    Some(bytes)
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}
