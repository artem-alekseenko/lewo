//! Use cases `list_entries` and `get_entry`: read the owner's units (FR-007, FR-009).
//!
//! The list is ordered newest first by server creation time and then unit id. A cursor
//! names the last returned unit, so units saved between two requests neither repeat nor
//! hide older ones (AC-US3-001). Every read is scoped to the owner; a cursor only names
//! a position and grants no access.

use shared_kernel::{ProductUserId, ServerInstant};

use super::ports::{EntryPosition, EntryRecord, PortUnavailable, UnitStore};
use crate::domain::learning_unit::LearningUnitId;

/// At most 50 entries per page (FR-007).
pub const MAX_PAGE_SIZE: u32 = 50;

/// End of year 9999, the last creation time a cursor may name.
const MAX_CURSOR_MICROS: i64 = 253_402_300_799_999_999;

/// Why a read is rejected; each maps to one contract error code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadEntriesError {
    /// `invalid_cursor`: not a cursor issued by `list_entries`.
    InvalidCursor,
    /// `not_found`: no such unit of this owner (FR-009).
    NotFound,
    /// `temporarily_unavailable`.
    Unavailable,
}

impl ReadEntriesError {
    /// Contract error code.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::InvalidCursor => "invalid_cursor",
            Self::NotFound => "not_found",
            Self::Unavailable => "temporarily_unavailable",
        }
    }
}

impl std::fmt::Display for ReadEntriesError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.code())
    }
}

impl std::error::Error for ReadEntriesError {}

impl From<PortUnavailable> for ReadEntriesError {
    fn from(_: PortUnavailable) -> Self {
        Self::Unavailable
    }
}

/// One page of the owner's list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryPage {
    /// Newest first.
    pub entries: Vec<EntryRecord>,
    /// Opaque cursor of the next page; `None` on the last page.
    pub next_cursor: Option<String>,
}

/// Lists the owner's units after `cursor`, or from the newest one. `limit` is kept
/// within 1 and [`MAX_PAGE_SIZE`].
pub async fn list_entries(
    store: &dyn UnitStore,
    owner: ProductUserId,
    cursor: Option<&str>,
    limit: u32,
) -> Result<EntryPage, ReadEntriesError> {
    let after = cursor.map(decode_cursor).transpose()?;
    let limit = limit.clamp(1, MAX_PAGE_SIZE);
    let mut session = store.begin(owner).await?;
    // One more than the page tells whether another page follows.
    let mut entries = session.units_after(after, limit + 1).await?;
    let has_more = entries.len() > limit as usize;
    entries.truncate(limit as usize);
    let next_cursor = entries.last().filter(|_| has_more).map(encode_cursor);
    Ok(EntryPage {
        entries,
        next_cursor,
    })
}

/// The owner's unit `id`. Another owner's unit is `NotFound`, as is an unknown one.
pub async fn get_entry(
    store: &dyn UnitStore,
    owner: ProductUserId,
    id: LearningUnitId,
) -> Result<EntryRecord, ReadEntriesError> {
    let mut session = store.begin(owner).await?;
    session.unit(id).await?.ok_or(ReadEntriesError::NotFound)
}

/// Hex of the creation time (8 bytes, big endian) and the unit id (16 bytes).
fn encode_cursor(entry: &EntryRecord) -> String {
    let created_at = entry.created_at.as_unix_micros().to_be_bytes();
    hex::encode([created_at.as_slice(), entry.unit_id.as_bytes()].concat())
}

fn decode_cursor(cursor: &str) -> Result<EntryPosition, ReadEntriesError> {
    let mut bytes = [0; 24];
    hex::decode_to_slice(cursor, &mut bytes).map_err(|_| ReadEntriesError::InvalidCursor)?;
    let (mut created_at, mut unit_id) = ([0; 8], [0; 16]);
    created_at.copy_from_slice(&bytes[..8]);
    unit_id.copy_from_slice(&bytes[8..]);
    let created_at = i64::from_be_bytes(created_at);
    if !(0..=MAX_CURSOR_MICROS).contains(&created_at) {
        return Err(ReadEntriesError::InvalidCursor);
    }
    Ok(EntryPosition {
        created_at: ServerInstant::from_unix_micros(created_at),
        unit_id: LearningUnitId::from_bytes(unit_id),
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::application::save_entry::tests::{FakeStore, tag, version};
    use crate::domain::learning_unit::{ConceptId, LanguageSetId};

    const OWNER: ProductUserId = ProductUserId::from_bytes([7; 16]);

    /// Adds units `ids`; two neighbouring ids share one creation time.
    fn add(store: &FakeStore, ids: std::ops::Range<u8>) {
        let mut state = store.0.lock().expect("lock");
        state.units.extend(ids.map(|id| EntryRecord {
            unit_id: LearningUnitId::from_bytes([id; 16]),
            concept_id: ConceptId::from_bytes([id; 16]),
            language_set_id: LanguageSetId::from_bytes([9; 16]),
            language_set_version: version(1),
            typed_language: tag("en"),
            selections: BTreeMap::new(),
            created_at: ServerInstant::from_unix_micros(i64::from(id / 2)),
        }));
    }

    #[tokio::test]
    async fn pages_return_each_entry_once_newest_first_despite_new_entries() {
        let store = FakeStore::default();
        add(&store, 0..120);
        let (mut seen, mut sizes, mut cursor) = (Vec::new(), Vec::new(), None::<String>);
        loop {
            let page = list_entries(&store, OWNER, cursor.as_deref(), 1_000)
                .await
                .expect("page");
            sizes.push(page.entries.len());
            seen.extend(page.entries.iter().map(|e| e.unit_id.as_bytes()[0]));
            if sizes.len() == 1 {
                add(&store, 120..130);
            }
            cursor = page.next_cursor;
            if cursor.is_none() {
                break;
            }
        }
        assert_eq!(sizes, [50, 50, 20]);
        assert_eq!(seen, (0..120).rev().collect::<Vec<u8>>());
    }

    #[tokio::test]
    async fn an_exactly_full_last_page_has_no_cursor() {
        let store = FakeStore::default();
        add(&store, 0..2);
        let page = list_entries(&store, OWNER, None, 2).await.expect("page");
        assert_eq!((page.entries.len(), page.next_cursor), (2, None));
    }

    #[tokio::test]
    async fn malformed_cursors_are_invalid() {
        let store = FakeStore::default();
        let out_of_range = "f".repeat(48);
        for cursor in ["", "zz", "00ff", out_of_range.as_str()] {
            assert_eq!(
                list_entries(&store, OWNER, Some(cursor), 50).await,
                Err(ReadEntriesError::InvalidCursor)
            );
        }
    }

    #[tokio::test]
    async fn get_returns_the_unit_or_not_found() {
        let store = FakeStore::default();
        add(&store, 0..1);
        let id = LearningUnitId::from_bytes([0; 16]);
        let entry = get_entry(&store, OWNER, id).await.expect("entry");
        assert_eq!(entry.unit_id, id);
        assert_eq!(
            get_entry(&store, OWNER, LearningUnitId::from_bytes([1; 16])).await,
            Err(ReadEntriesError::NotFound)
        );
    }
}
