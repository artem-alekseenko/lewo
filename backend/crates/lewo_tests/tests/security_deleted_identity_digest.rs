//! Phase 10 deleted-identity digest and 180-day non-rebinding acceptance.

use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use api_runtime::config::database::SchemaScopedPoolSet;
use api_runtime::config::settings::RuntimeSettings;
use identity_access::application::ports::{
    ExternalIdentity, TombstoneLookupResult, TombstoneRepository, TombstoneRepositoryError,
    TombstoneWriteResult,
};
use identity_access::phase10_test_support::{
    ActiveDeletedIdentityKey, DELETED_IDENTITY_DIGEST_BYTES,
    DELETED_IDENTITY_DIGEST_ENCODING_VERSION, DeletedIdentityDigest, DeletedIdentityDigestError,
    DeletedIdentityKeyRing, DigestKeyMaterial, DigestKeyPurpose, RetainedDeletedIdentityKey,
    SqlxTombstoneRepository, StoredDeletedIdentityDigest,
};
use shared_kernel::ServerInstant;
use sqlx::PgPool;
use test_support::{
    ControllableClock, IsolatedDatabase, PostgresTestEnv, runtime_settings_fixture,
};
use url::Url;

const NOW_MICROS: i64 = 1_800_000_000_000_000;
const DAY_MICROS: i64 = 86_400_000_000;
const HORIZON_MICROS: i64 = 180 * DAY_MICROS;
const HORIZON: Duration = Duration::from_secs(180 * 24 * 60 * 60);

fn identity(issuer: &str, subject: &str) -> ExternalIdentity {
    ExternalIdentity::synthetic_for_tests(issuer.to_owned(), subject.to_owned())
        .expect("bounded synthetic identity")
}

fn material(
    purpose: DigestKeyPurpose,
    seed: u8,
) -> Result<DigestKeyMaterial, DeletedIdentityDigestError> {
    let mut bytes = vec![seed; 32];
    bytes[0] = 0x7e;
    DigestKeyMaterial::new(purpose, DELETED_IDENTITY_DIGEST_ENCODING_VERSION, bytes)
}

fn active(_configuration_label: &str, seed: u8) -> ActiveDeletedIdentityKey {
    ActiveDeletedIdentityKey::new(
        material(DigestKeyPurpose::deleted_identity(), seed).expect("material"),
    )
    .expect("active key")
}

fn retained(_configuration_label: &str, seed: u8, verify_until: i64) -> RetainedDeletedIdentityKey {
    RetainedDeletedIdentityKey::new(
        material(DigestKeyPurpose::deleted_identity(), seed).expect("material"),
        ServerInstant::from_unix_micros(verify_until),
    )
    .expect("retained key")
}

fn service(
    active_key: ActiveDeletedIdentityKey,
    retained_keys: Vec<RetainedDeletedIdentityKey>,
    clock: Arc<ControllableClock>,
) -> DeletedIdentityDigest {
    DeletedIdentityDigest::new(
        DeletedIdentityKeyRing::new(active_key, retained_keys).expect("key ring"),
        clock,
    )
}

#[test]
fn identity_deleted_digest_is_deterministic_separated_and_length_prefixed() -> Result<()> {
    let clock = Arc::new(ControllableClock::new(NOW_MICROS));
    let active_key = active("deleted-active-v1", 0x11);
    let active_key_id = active_key.key_id().as_str().to_owned();
    let digest = service(active_key, Vec::new(), clock);
    let binding = identity("issuer", "subject");
    let first = digest.create(&binding)?;
    let second = digest.create(&binding)?;
    assert_eq!(first.digest_bytes().len(), DELETED_IDENTITY_DIGEST_BYTES);
    assert_eq!(first, second);
    assert_eq!(first.key_id().as_str(), active_key_id);

    assert_ne!(
        first,
        digest.create(&identity("different-issuer", "subject"))?
    );
    assert_ne!(
        first,
        digest.create(&identity("issuer", "different-subject"))?
    );
    assert_ne!(
        digest.create(&identity("ab", "c"))?,
        digest.create(&identity("a", "bc"))?,
        "u32 big-endian length prefixes remove concatenation ambiguity"
    );
    Ok(())
}

#[test]
fn identity_wrong_bytes_cannot_reuse_an_existing_deleted_identity_key_id() -> Result<()> {
    let original = material(DigestKeyPurpose::deleted_identity(), 0x19)?;
    let persisted_key_id = original.key_id().clone();
    let mut wrong_secret = vec![0x29; 32];
    wrong_secret[0] = 0x7e;

    assert_eq!(
        DigestKeyMaterial::from_expected_key_id(
            persisted_key_id,
            DigestKeyPurpose::deleted_identity(),
            DELETED_IDENTITY_DIGEST_ENCODING_VERSION,
            wrong_secret,
        ),
        Err(DeletedIdentityDigestError::InvalidConfiguration),
        "wrong bytes under an existing key ID can never produce NotBlocked"
    );
    Ok(())
}

#[test]
fn identity_deleted_digest_rotation_rejects_expired_unknown_wrong_id_and_wrong_purpose()
-> Result<()> {
    let clock = Arc::new(ControllableClock::new(NOW_MICROS));
    let old_active = active("deleted-key-a", 0x21);
    let old_key_id = old_active.key_id().as_str().to_owned();
    let old_service = service(old_active, Vec::new(), clock.clone());
    let binding = identity("rotation-issuer", "rotation-subject");
    let old_artifact = old_service.create(&binding)?;

    let new_active = active("deleted-key-b", 0x22);
    let new_key_id = new_active.key_id().as_str().to_owned();
    let rotated = service(
        new_active,
        vec![retained("deleted-key-a", 0x21, NOW_MICROS + HORIZON_MICROS)],
        clock.clone(),
    );
    rotated.verify(&old_artifact, &binding)?;
    let candidates = rotated.lookup_candidates(&binding)?;
    assert_eq!(candidates.len(), 2);
    assert!(
        candidates
            .iter()
            .any(|item| item.key_id().as_str() == old_key_id)
    );
    assert!(
        candidates
            .iter()
            .any(|item| item.key_id().as_str() == new_key_id)
    );
    assert_eq!(
        rotated.create(&binding)?.key_id().as_str(),
        new_key_id,
        "retained key can verify but never creates a new digest"
    );

    let unknown = StoredDeletedIdentityDigest::from_persisted(
        old_artifact.digest_bytes(),
        "deleted-key-unknown".to_owned(),
    )?;
    assert_eq!(
        rotated.verify(&unknown, &binding),
        Err(DeletedIdentityDigestError::UnknownKeyId)
    );

    let wrong_id =
        StoredDeletedIdentityDigest::from_persisted(old_artifact.digest_bytes(), new_key_id)?;
    assert_eq!(
        rotated.verify(&wrong_id, &binding),
        Err(DeletedIdentityDigestError::BindingMismatch)
    );

    clock.set_unix_micros(NOW_MICROS + HORIZON_MICROS);
    assert_eq!(
        rotated.verify(&old_artifact, &binding),
        Err(DeletedIdentityDigestError::ExpiredRetainedKey)
    );

    let synthetic_other_purpose = DigestKeyPurpose::new("synthetic-other-purpose".to_owned())?;
    assert_eq!(
        ActiveDeletedIdentityKey::new(material(synthetic_other_purpose, 0x33)?),
        Err(DeletedIdentityDigestError::WrongPurpose)
    );
    Ok(())
}

#[test]
fn identity_deleted_digest_binding_malformed_and_debug_paths_are_redacted() -> Result<()> {
    let clock = Arc::new(ControllableClock::new(NOW_MICROS));
    let secret_marker = vec![0x5a; 32];
    let key_material = DigestKeyMaterial::new(
        DigestKeyPurpose::deleted_identity(),
        DELETED_IDENTITY_DIGEST_ENCODING_VERSION,
        secret_marker,
    )?;
    let active = ActiveDeletedIdentityKey::new(key_material.clone())?;
    let digest = service(active, Vec::new(), clock);
    let raw_subject = "synthetic-highly-sensitive-subject";
    let binding = identity("redaction-issuer", raw_subject);
    let artifact = digest.create(&binding)?;
    assert_eq!(
        digest.verify(&artifact, &identity("other-issuer", raw_subject)),
        Err(DeletedIdentityDigestError::BindingMismatch)
    );
    assert_eq!(
        digest.verify(&artifact, &identity("redaction-issuer", "other-subject")),
        Err(DeletedIdentityDigestError::BindingMismatch)
    );
    assert_eq!(
        StoredDeletedIdentityDigest::from_persisted(&[0_u8; 31], "deleted-redaction-key".into()),
        Err(DeletedIdentityDigestError::MalformedDigest)
    );

    let rendered = format!(
        "{key_material:?} {digest:?} {artifact:?} {:?}",
        DeletedIdentityDigestError::BindingMismatch
    );
    assert!(!rendered.contains(raw_subject));
    assert!(!rendered.contains("5a5a5a5a"));
    assert!(!rendered.contains(&"Z".repeat(16)));
    Ok(())
}

struct TombstoneDatabase {
    _environment: PostgresTestEnv,
    database: IsolatedDatabase,
    admin: PgPool,
    identity: PgPool,
}

impl TombstoneDatabase {
    async fn start() -> Result<Self> {
        let environment = PostgresTestEnv::start().await?;
        let database = environment
            .create_isolated_database("identity_tombstone")
            .await?;
        run_reviewed_migrations(&MigrationConnection::new(database.database_url())).await?;
        let admin = database.connect_pool().await?;
        let role_sql = format!(
            "CREATE ROLE identity_digest_phase10 LOGIN PASSWORD 'synthetic_digest_password'
                IN ROLE lewo_identity_access;
             GRANT CONNECT ON DATABASE \"{}\" TO identity_digest_phase10",
            database.name()
        );
        sqlx::raw_sql(sqlx::AssertSqlSafe(role_sql))
            .execute(&admin)
            .await?;
        let mut identity_url = Url::parse(&database.database_url())?;
        let _ = identity_url.set_username("identity_digest_phase10");
        let _ = identity_url.set_password(Some("synthetic_digest_password"));
        let mut source = runtime_settings_fixture();
        source.insert(
            "LEWO_DATABASE_IDENTITY_ACCESS_URL",
            identity_url.to_string(),
        );
        let settings = RuntimeSettings::load(&source)?;
        let pools = SchemaScopedPoolSet::from_settings(&settings)?;
        let identity = pools.identity_access.pool().clone();
        sqlx::query("SELECT 1").execute(&identity).await?;
        Ok(Self {
            _environment: environment,
            database,
            admin,
            identity,
        })
    }

    async fn row_count(&self) -> Result<i64> {
        Ok(sqlx::query_scalar(
            "SELECT COUNT(*)::bigint
               FROM identity_access.deleted_identity_tombstones",
        )
        .fetch_one(&self.admin)
        .await?)
    }

    async fn stored_blocked_until_micros(&self) -> Result<i64> {
        Ok(sqlx::query_scalar(
            "SELECT (EXTRACT(EPOCH FROM MAX(blocked_until)) * 1000000)::bigint
               FROM identity_access.deleted_identity_tombstones",
        )
        .fetch_one(&self.admin)
        .await?)
    }

    async fn stored_timestamps_micros(&self) -> Result<(i64, i64)> {
        Ok(sqlx::query_as(
            "SELECT (EXTRACT(EPOCH FROM created_at) * 1000000)::bigint,
                    (EXTRACT(EPOCH FROM blocked_until) * 1000000)::bigint
               FROM identity_access.deleted_identity_tombstones",
        )
        .fetch_one(&self.admin)
        .await?)
    }

    async fn stored_rows(&self) -> Result<Vec<(Vec<u8>, String, i64, i64)>> {
        Ok(sqlx::query_as(
            "SELECT identity_digest,
                    digest_key_id,
                    (EXTRACT(EPOCH FROM blocked_until) * 1000000)::bigint,
                    (EXTRACT(EPOCH FROM created_at) * 1000000)::bigint
               FROM identity_access.deleted_identity_tombstones
              ORDER BY identity_digest",
        )
        .fetch_all(&self.admin)
        .await?)
    }

    async fn cleanup(self) -> Result<()> {
        self.identity.close().await;
        self.admin.close().await;
        self.database.cleanup().await
    }
}

#[tokio::test]
async fn identity_deleted_tombstone_rotation_covers_the_complete_180_day_boundary() -> Result<()> {
    let database = TombstoneDatabase::start().await?;
    let clock = Arc::new(ControllableClock::new(NOW_MICROS));
    let binding = identity("tombstone-issuer", "synthetic-tombstone-subject");
    let old_digest = service(active("deleted-key-old", 0x41), Vec::new(), clock.clone());
    let old_repository =
        SqlxTombstoneRepository::new(database.identity.clone(), old_digest, HORIZON)?;
    let blocked_until = ServerInstant::from_unix_micros(NOW_MICROS + HORIZON_MICROS);
    assert_eq!(
        old_repository
            .create(&binding)
            .await
            .context("create old-key tombstone")?,
        TombstoneWriteResult::Created { blocked_until }
    );
    assert_eq!(
        old_repository
            .create(&binding)
            .await
            .context("repeat old-key tombstone")?,
        TombstoneWriteResult::AlreadyProtected { blocked_until }
    );

    let rotated_digest = service(
        active("deleted-key-new", 0x42),
        vec![retained(
            "deleted-key-old",
            0x41,
            NOW_MICROS + HORIZON_MICROS,
        )],
        clock.clone(),
    );
    let rotated_repository =
        SqlxTombstoneRepository::new(database.identity.clone(), rotated_digest, HORIZON)?;
    rotated_repository.validate_active_key_coverage().await?;
    assert_eq!(
        rotated_repository
            .lookup(&binding)
            .await
            .context("rotated lookup at creation time")?,
        TombstoneLookupResult::BlockedUntil(blocked_until)
    );

    clock.set_unix_micros(NOW_MICROS + HORIZON_MICROS - 1);
    assert_eq!(
        rotated_repository
            .lookup(&binding)
            .await
            .context("rotated lookup immediately before boundary")?,
        TombstoneLookupResult::BlockedUntil(blocked_until),
        "verification remains possible immediately before the full horizon"
    );

    let missing_key_digest = service(active("deleted-key-new", 0x42), Vec::new(), clock.clone());
    let missing_key_repository =
        SqlxTombstoneRepository::new(database.identity.clone(), missing_key_digest, HORIZON)?;
    assert_eq!(
        missing_key_repository.validate_active_key_coverage().await,
        Err(TombstoneRepositoryError::VerificationCoverageGap),
        "readiness must fail closed when a retained key is missing"
    );
    assert_eq!(
        missing_key_repository.lookup(&binding).await,
        Err(TombstoneRepositoryError::VerificationCoverageGap),
        "request lookup remains fail closed after readiness rejects key coverage"
    );

    clock.set_unix_micros(NOW_MICROS + HORIZON_MICROS);
    assert_eq!(
        rotated_repository
            .lookup(&binding)
            .await
            .context("rotated lookup at boundary")?,
        TombstoneLookupResult::NotBlocked,
        "CL-001 boundary is active strictly before blocked_until and expired at it"
    );
    clock.set_unix_micros(NOW_MICROS + HORIZON_MICROS + 1);
    assert_eq!(
        rotated_repository
            .lookup(&binding)
            .await
            .context("rotated lookup after boundary")?,
        TombstoneLookupResult::NotBlocked
    );

    let stored_row: String = sqlx::query_scalar(
        "SELECT pg_catalog.row_to_json(t)::pg_catalog.text
           FROM identity_access.deleted_identity_tombstones AS t",
    )
    .fetch_one(&database.admin)
    .await?;
    assert!(!stored_row.contains("synthetic-tombstone-subject"));
    let columns: Vec<String> = sqlx::query_scalar(
        "SELECT column_name
           FROM information_schema.columns
          WHERE table_schema = 'identity_access'
            AND table_name = 'deleted_identity_tombstones'
          ORDER BY ordinal_position",
    )
    .fetch_all(&database.admin)
    .await?;
    assert_eq!(
        columns,
        [
            "identity_digest",
            "digest_key_id",
            "blocked_until",
            "created_at"
        ]
    );
    database.cleanup().await
}

#[tokio::test]
async fn identity_tombstone_inserted_after_readiness_with_unknown_key_fails_closed() -> Result<()> {
    let database = TombstoneDatabase::start().await?;
    let clock = Arc::new(ControllableClock::new(NOW_MICROS));
    let repository_a = SqlxTombstoneRepository::new(
        database.identity.clone(),
        service(
            active("post-readiness-known-k2", 0x82),
            Vec::new(),
            clock.clone(),
        ),
        HORIZON,
    )?;
    assert_eq!(database.row_count().await?, 0);
    repository_a.validate_active_key_coverage().await?;

    let unknown_active = active("post-readiness-unknown-k1", 0x81);
    let unknown_key_id = unknown_active.key_id().as_str().to_owned();
    let repository_b = SqlxTombstoneRepository::new(
        database.identity.clone(),
        service(unknown_active, Vec::new(), clock),
        HORIZON,
    )?;
    let binding = identity(
        "post-readiness-unknown-issuer",
        "post-readiness-sensitive-subject",
    );
    assert!(matches!(
        repository_b.create(&binding).await?,
        TombstoneWriteResult::Created { .. }
    ));

    let raw_digest: Vec<u8> = sqlx::query_scalar(
        "SELECT identity_digest
           FROM identity_access.deleted_identity_tombstones",
    )
    .fetch_one(&database.admin)
    .await?;
    let result = repository_a.lookup(&binding).await;
    assert_eq!(
        result,
        Err(TombstoneRepositoryError::VerificationCoverageGap),
        "a tombstone inserted after readiness with an unknown key must fail closed"
    );
    assert_ne!(
        result,
        Ok(TombstoneLookupResult::NotBlocked),
        "absence of a required retained key must never become identity not deleted"
    );
    let rendered = format!("{result:?}");
    let mut raw_key_material = vec![0x81; 32];
    raw_key_material[0] = 0x7e;
    for forbidden in [
        binding.subject().as_str().to_owned(),
        unknown_key_id,
        format!("{raw_digest:?}"),
        format!("{raw_key_material:?}"),
    ] {
        assert!(
            !rendered.contains(&forbidden),
            "coverage errors must not expose identity, digest, key ID, or key material"
        );
    }
    database.cleanup().await
}

#[tokio::test]
async fn identity_tombstone_inserted_after_readiness_with_retained_key_is_found() -> Result<()> {
    let database = TombstoneDatabase::start().await?;
    let clock = Arc::new(ControllableClock::new(NOW_MICROS));
    let blocked_until = ServerInstant::from_unix_micros(NOW_MICROS + HORIZON_MICROS);
    let repository_a = SqlxTombstoneRepository::new(
        database.identity.clone(),
        service(
            active("post-readiness-active-k2", 0x92),
            vec![retained(
                "post-readiness-retained-k1",
                0x91,
                blocked_until.as_unix_micros(),
            )],
            clock.clone(),
        ),
        HORIZON,
    )?;
    repository_a.validate_active_key_coverage().await?;

    let repository_b = SqlxTombstoneRepository::new(
        database.identity.clone(),
        service(
            active("post-readiness-retained-k1", 0x91),
            Vec::new(),
            clock,
        ),
        HORIZON,
    )?;
    let binding = identity("post-readiness-retained-issuer", "retained-subject");
    assert_eq!(
        repository_b.create(&binding).await?,
        TombstoneWriteResult::Created { blocked_until }
    );
    let before = database.stored_rows().await?;
    assert_eq!(
        repository_a.lookup(&binding).await?,
        TombstoneLookupResult::BlockedUntil(blocked_until)
    );
    assert_eq!(
        repository_a.lookup(&binding).await?,
        TombstoneLookupResult::BlockedUntil(blocked_until)
    );
    assert_eq!(
        database.stored_rows().await?,
        before,
        "repeated lookup must not change persisted tombstone data"
    );
    database.cleanup().await
}

#[tokio::test]
async fn identity_tombstone_unknown_key_guard_is_bounded_read_only_and_ignores_expired_rows()
-> Result<()> {
    let database = TombstoneDatabase::start().await?;
    let clock = Arc::new(ControllableClock::new(NOW_MICROS));
    let repository_a = SqlxTombstoneRepository::new(
        database.identity.clone(),
        service(
            active("bounded-guard-known-key", 0xa0),
            Vec::new(),
            clock.clone(),
        ),
        HORIZON,
    )?;
    repository_a.validate_active_key_coverage().await?;

    for seed in 1_u8..=40 {
        let writer = SqlxTombstoneRepository::new(
            database.identity.clone(),
            service(
                active("bounded-guard-unknown-key", seed),
                Vec::new(),
                clock.clone(),
            ),
            HORIZON,
        )?;
        let binding = identity(
            "bounded-guard-issuer",
            &format!("bounded-guard-subject-{seed}"),
        );
        assert!(matches!(
            writer.create(&binding).await?,
            TombstoneWriteResult::Created { .. }
        ));
    }
    assert_eq!(database.row_count().await?, 40);
    let before = database.stored_rows().await?;
    let unrelated = identity("bounded-guard-issuer", "unrelated-subject");
    assert_eq!(
        repository_a.lookup(&unrelated).await,
        Err(TombstoneRepositoryError::VerificationCoverageGap),
        "the unknown-key guard must remain fail closed regardless of matching row count"
    );
    assert_eq!(
        database.stored_rows().await?,
        before,
        "the bounded coverage guard must be read-only"
    );

    clock.set_unix_micros(NOW_MICROS + HORIZON_MICROS);
    for _ in 0..2 {
        assert_eq!(
            repository_a.lookup(&unrelated).await?,
            TombstoneLookupResult::NotBlocked,
            "expired unknown-key tombstones do not require verification coverage"
        );
    }
    assert_eq!(
        database.stored_rows().await?,
        before,
        "repeated lookup must not mutate expired persisted rows"
    );
    database.cleanup().await
}

#[tokio::test]
async fn identity_deleted_tombstone_retry_after_time_advances_is_already_protected() -> Result<()> {
    let database = TombstoneDatabase::start().await?;
    let clock = Arc::new(ControllableClock::new(NOW_MICROS));
    let binding = identity("retry-issuer", "retry-subject");
    let repository = SqlxTombstoneRepository::new(
        database.identity.clone(),
        service(active("retry-key", 0x51), Vec::new(), clock.clone()),
        HORIZON,
    )?;
    let authoritative_boundary = ServerInstant::from_unix_micros(NOW_MICROS + HORIZON_MICROS);
    assert_eq!(
        repository.create(&binding).await?,
        TombstoneWriteResult::Created {
            blocked_until: authoritative_boundary,
        }
    );

    clock.set_unix_micros(NOW_MICROS + 1_000_000);
    let retry = repository.create(&binding).await?;
    assert_eq!(
        retry,
        TombstoneWriteResult::AlreadyProtected {
            blocked_until: authoritative_boundary,
        },
        "an ordinary retry after server time advances must never return Conflict"
    );
    assert_eq!(database.row_count().await?, 1);
    assert_eq!(
        database.stored_blocked_until_micros().await?,
        authoritative_boundary.as_unix_micros(),
        "an ordinary retry neither shortens nor extends the existing horizon"
    );
    database.cleanup().await
}

#[tokio::test]
async fn identity_deleted_tombstone_retry_after_rotation_reuses_the_existing_boundary() -> Result<()>
{
    let database = TombstoneDatabase::start().await?;
    let clock = Arc::new(ControllableClock::new(NOW_MICROS));
    let binding = identity("rotation-retry-issuer", "rotation-retry-subject");
    let old_repository = SqlxTombstoneRepository::new(
        database.identity.clone(),
        service(
            active("rotation-retry-old", 0x61),
            Vec::new(),
            clock.clone(),
        ),
        HORIZON,
    )?;
    let authoritative_boundary = ServerInstant::from_unix_micros(NOW_MICROS + HORIZON_MICROS);
    assert_eq!(
        old_repository.create(&binding).await?,
        TombstoneWriteResult::Created {
            blocked_until: authoritative_boundary,
        }
    );

    clock.set_unix_micros(NOW_MICROS + 1_000_000);
    let rotated_repository = SqlxTombstoneRepository::new(
        database.identity.clone(),
        service(
            active("rotation-retry-new", 0x62),
            vec![retained(
                "rotation-retry-old",
                0x61,
                NOW_MICROS + HORIZON_MICROS,
            )],
            clock,
        ),
        HORIZON,
    )?;
    assert_eq!(
        rotated_repository.create(&binding).await?,
        TombstoneWriteResult::AlreadyProtected {
            blocked_until: authoritative_boundary,
        },
        "rotation alone must not create a duplicate active-key row"
    );
    assert_eq!(database.row_count().await?, 1);
    rotated_repository.validate_active_key_coverage().await?;
    assert_eq!(
        rotated_repository.lookup(&binding).await?,
        TombstoneLookupResult::BlockedUntil(authoritative_boundary)
    );
    database.cleanup().await
}

#[tokio::test]
async fn identity_expired_persisted_tombstone_is_atomically_rearmed() -> Result<()> {
    let database = TombstoneDatabase::start().await?;
    let clock = Arc::new(ControllableClock::new(NOW_MICROS));
    let binding = identity("rearm-issuer", "rearm-subject");
    let repository = SqlxTombstoneRepository::new(
        database.identity.clone(),
        service(active("rearm-key", 0x71), Vec::new(), clock.clone()),
        HORIZON,
    )?;
    let old_boundary = NOW_MICROS + HORIZON_MICROS;
    assert_eq!(
        repository.create(&binding).await?,
        TombstoneWriteResult::Created {
            blocked_until: ServerInstant::from_unix_micros(old_boundary),
        }
    );
    let initial_timestamps = database.stored_timestamps_micros().await?;
    assert_eq!(initial_timestamps, (NOW_MICROS, old_boundary));

    clock.set_unix_micros(old_boundary);
    let rearmed_boundary = ServerInstant::from_unix_micros(old_boundary + HORIZON_MICROS);
    assert_eq!(
        repository.create(&binding).await?,
        TombstoneWriteResult::Created {
            blocked_until: rearmed_boundary,
        },
        "a physically retained expired row must not cause an eternal Conflict"
    );
    assert_eq!(database.row_count().await?, 1);
    assert_eq!(
        database.stored_timestamps_micros().await?,
        (initial_timestamps.0, rearmed_boundary.as_unix_micros()),
        "re-arm changes only blocked_until"
    );
    repository.validate_active_key_coverage().await?;
    assert_eq!(
        repository.lookup(&binding).await?,
        TombstoneLookupResult::BlockedUntil(rearmed_boundary)
    );

    for forbidden_update in [
        "UPDATE identity_access.deleted_identity_tombstones
            SET created_at = created_at + INTERVAL '1 microsecond'",
        "UPDATE identity_access.deleted_identity_tombstones
            SET identity_digest = decode(repeat('72', 32), 'hex')",
        "UPDATE identity_access.deleted_identity_tombstones
            SET digest_key_id = 'synthetic-forbidden-replacement'",
        "DELETE FROM identity_access.deleted_identity_tombstones",
    ] {
        assert!(
            sqlx::query(forbidden_update)
                .execute(&database.identity)
                .await
                .is_err(),
            "runtime identity role must retain the narrow tombstone privilege matrix"
        );
    }
    assert_eq!(
        database.stored_timestamps_micros().await?,
        (initial_timestamps.0, rearmed_boundary.as_unix_micros()),
        "forbidden runtime mutations must leave the re-armed row unchanged"
    );
    database.cleanup().await
}

#[tokio::test]
async fn identity_concurrent_expired_tombstone_rearm_has_one_authoritative_window() -> Result<()> {
    let database = TombstoneDatabase::start().await?;
    let clock = Arc::new(ControllableClock::new(NOW_MICROS));
    let binding = identity("concurrent-rearm-issuer", "concurrent-rearm-subject");
    let repository = SqlxTombstoneRepository::new(
        database.identity.clone(),
        service(
            active("concurrent-rearm-key", 0x73),
            Vec::new(),
            clock.clone(),
        ),
        HORIZON,
    )?;
    repository.create(&binding).await?;

    let expiry_boundary = NOW_MICROS + HORIZON_MICROS;
    let new_boundary = ServerInstant::from_unix_micros(expiry_boundary + HORIZON_MICROS);
    clock.set_unix_micros(expiry_boundary);
    let barrier = Arc::new(tokio::sync::Barrier::new(2));

    let first_repository = repository.clone();
    let first_binding = binding.clone();
    let first_barrier = barrier.clone();
    let first = tokio::spawn(async move {
        first_barrier.wait().await;
        first_repository.create(&first_binding).await
    });
    let second_repository = repository.clone();
    let second_binding = binding.clone();
    let second = tokio::spawn(async move {
        barrier.wait().await;
        second_repository.create(&second_binding).await
    });

    let (first, second) = tokio::time::timeout(Duration::from_secs(10), async {
        tokio::try_join!(first, second)
    })
    .await
    .context("concurrent re-arm attempts must not deadlock")??;
    let outcomes = [first?, second?];
    assert_eq!(
        outcomes
            .iter()
            .filter(|result| {
                **result
                    == TombstoneWriteResult::Created {
                        blocked_until: new_boundary,
                    }
            })
            .count(),
        1
    );
    assert_eq!(
        outcomes
            .iter()
            .filter(|result| {
                **result
                    == TombstoneWriteResult::AlreadyProtected {
                        blocked_until: new_boundary,
                    }
            })
            .count(),
        1,
        "the advisory lock makes one re-arm Created and the waiter AlreadyProtected"
    );
    assert_eq!(database.row_count().await?, 1);
    assert!(
        database.stored_blocked_until_micros().await? >= new_boundary.as_unix_micros(),
        "concurrent re-arm must not lose any part of the full new 180-day horizon"
    );
    repository.validate_active_key_coverage().await?;
    let lookup = repository.lookup(&binding).await?;
    assert_ne!(
        lookup,
        TombstoneLookupResult::NotBlocked,
        "no concurrent re-arm outcome may produce NotBlocked"
    );
    assert_eq!(lookup, TombstoneLookupResult::BlockedUntil(new_boundary));
    database.cleanup().await
}

#[tokio::test]
async fn identity_impossible_stored_digest_key_binding_fails_closed() -> Result<()> {
    let database = TombstoneDatabase::start().await?;
    let clock = Arc::new(ControllableClock::new(NOW_MICROS));
    let binding = identity("corrupt-binding-issuer", "corrupt-binding-subject");
    let old_repository = SqlxTombstoneRepository::new(
        database.identity.clone(),
        service(active("corrupt-old", 0x31), Vec::new(), clock.clone()),
        HORIZON,
    )?;
    old_repository.create(&binding).await?;

    let new_active = active("corrupt-new", 0x32);
    let new_key_id = new_active.key_id().as_str().to_owned();
    sqlx::query(
        "UPDATE identity_access.deleted_identity_tombstones
            SET digest_key_id = $1",
    )
    .bind(new_key_id)
    .execute(&database.admin)
    .await?;

    let rotated_repository = SqlxTombstoneRepository::new(
        database.identity.clone(),
        service(
            new_active,
            vec![retained("corrupt-old", 0x31, NOW_MICROS + HORIZON_MICROS)],
            clock,
        ),
        HORIZON,
    )?;
    rotated_repository.validate_active_key_coverage().await?;
    assert_eq!(
        rotated_repository.lookup(&binding).await,
        Err(TombstoneRepositoryError::CorruptStoredState),
        "an impossible persisted key/digest binding must fail closed"
    );
    database.cleanup().await
}
