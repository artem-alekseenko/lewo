//! Owner-scoped language-profile read use case (FR-LS-002, ADR-0001, ADR-0007).
//!
//! The authenticated [`ProductUserId`] is accepted only as internal lookup authority.
//! Neither the repository result nor the public application result contains it. SQLx
//! rows remain in infrastructure. The immutable accepted selection is reconstructed
//! against its accepted catalogue snapshot, while display metadata and role-specific
//! support annotations come from the current catalogue without rewriting history.

use std::sync::Arc;

use async_trait::async_trait;
use shared_kernel::{AccountBindingId, ProductUserId, ServerInstant};
use thiserror::Error;

use super::ports::catalogue_repository::{CatalogueRepository, CatalogueRepositoryError};
use crate::domain::catalogue::{
    CatalogueVersion, LanguageOptionId, LanguageOptionRevision, TextDirection, ValidatedCatalogue,
};
use crate::domain::language_set::{LanguageSet, LanguageSetRole, LanguageSetVersion};

/// Opaque identity of one immutable accepted `LanguageSet`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LanguageSetId([u8; 16]);

impl LanguageSetId {
    /// Restore the identifier bytes supplied by a trusted persistence adapter.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    /// Return UUID bytes for a later wire adapter.
    #[must_use]
    pub const fn as_bytes(self) -> [u8; 16] {
        self.0
    }
}

/// Immutable set fields loaded by the application-owned read port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredImmutableLanguageSet {
    language_set_id: LanguageSetId,
    version: LanguageSetVersion,
    accepted_catalogue_version: CatalogueVersion,
    native_option_id: LanguageOptionId,
    learning_option_id: LanguageOptionId,
    target_option_ids: Vec<LanguageOptionId>,
}

impl StoredImmutableLanguageSet {
    #[must_use]
    pub fn new(
        language_set_id: LanguageSetId,
        version: LanguageSetVersion,
        accepted_catalogue_version: CatalogueVersion,
        native_option_id: LanguageOptionId,
        learning_option_id: LanguageOptionId,
        target_option_ids: Vec<LanguageOptionId>,
    ) -> Self {
        Self {
            language_set_id,
            version,
            accepted_catalogue_version,
            native_option_id,
            learning_option_id,
            target_option_ids,
        }
    }

    #[must_use]
    pub const fn language_set_id(&self) -> LanguageSetId {
        self.language_set_id
    }

    #[must_use]
    pub const fn version(&self) -> LanguageSetVersion {
        self.version
    }

    #[must_use]
    pub const fn accepted_catalogue_version(&self) -> CatalogueVersion {
        self.accepted_catalogue_version
    }

    #[must_use]
    pub const fn native_option_id(&self) -> LanguageOptionId {
        self.native_option_id
    }

    #[must_use]
    pub const fn learning_option_id(&self) -> LanguageOptionId {
        self.learning_option_id
    }

    #[must_use]
    pub fn target_option_ids(&self) -> &[LanguageOptionId] {
        &self.target_option_ids
    }
}

/// Complete active profile state loaded without a persistence-framework type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredActiveLanguageProfile {
    account_binding_id: AccountBindingId,
    language_set: StoredImmutableLanguageSet,
    updated_at: ServerInstant,
}

impl StoredActiveLanguageProfile {
    #[must_use]
    pub const fn new(
        account_binding_id: AccountBindingId,
        language_set: StoredImmutableLanguageSet,
        updated_at: ServerInstant,
    ) -> Self {
        Self {
            account_binding_id,
            language_set,
            updated_at,
        }
    }

    #[must_use]
    pub const fn account_binding_id(&self) -> AccountBindingId {
        self.account_binding_id
    }

    #[must_use]
    pub const fn language_set(&self) -> &StoredImmutableLanguageSet {
        &self.language_set
    }

    #[must_use]
    pub const fn updated_at(&self) -> ServerInstant {
        self.updated_at
    }
}

/// Bounded profile-read persistence failures with no owner or binding context.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum LanguageProfileReadRepositoryError {
    #[error("language profile repository is unavailable")]
    Unavailable,
    #[error("stored language profile is invalid")]
    CorruptStoredState,
}

/// Owner-scoped persistence boundary for the active immutable profile.
///
/// Implementations use `ProductUserId` only for the lookup and must not return it.
/// `Ok(None)` represents either no profile head or a version-zero head without an
/// accepted `LanguageSet`.
#[async_trait]
pub trait LanguageProfileReadRepository: Send + Sync {
    async fn load_active_language_profile(
        &self,
        product_user_id: ProductUserId,
    ) -> Result<Option<StoredActiveLanguageProfile>, LanguageProfileReadRepositoryError>;
}

/// Current role-specific support for a stored selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CurrentSupportStatus {
    Supported,
    UnsupportedForNewSelection,
}

/// Public application projection for one stored selected option.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectedLanguageOption {
    option_id: LanguageOptionId,
    bcp47_tag: String,
    script_subtag: Option<String>,
    region_subtag: Option<String>,
    direction: TextDirection,
    support_status: CurrentSupportStatus,
    localized_name_key: String,
    autonym_nfc: String,
}

impl SelectedLanguageOption {
    #[must_use]
    pub const fn option_id(&self) -> LanguageOptionId {
        self.option_id
    }

    #[must_use]
    pub fn bcp47_tag(&self) -> &str {
        &self.bcp47_tag
    }

    #[must_use]
    pub fn script_subtag(&self) -> Option<&str> {
        self.script_subtag.as_deref()
    }

    #[must_use]
    pub fn region_subtag(&self) -> Option<&str> {
        self.region_subtag.as_deref()
    }

    #[must_use]
    pub const fn direction(&self) -> TextDirection {
        self.direction
    }

    #[must_use]
    pub const fn support_status(&self) -> CurrentSupportStatus {
        self.support_status
    }

    #[must_use]
    pub fn localized_name_key(&self) -> &str {
        &self.localized_name_key
    }

    #[must_use]
    pub fn autonym_nfc(&self) -> &str {
        &self.autonym_nfc
    }
}

/// Public application result for an active profile.
///
/// It intentionally has no `ProductUserId`; authorization remains the caller's concern.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveLanguageProfile {
    account_binding_id: AccountBindingId,
    language_set_id: LanguageSetId,
    version: LanguageSetVersion,
    accepted_catalogue_version: CatalogueVersion,
    native_language: SelectedLanguageOption,
    learning_language: SelectedLanguageOption,
    target_languages: Vec<SelectedLanguageOption>,
    updated_at: ServerInstant,
}

impl ActiveLanguageProfile {
    #[must_use]
    pub const fn account_binding_id(&self) -> AccountBindingId {
        self.account_binding_id
    }

    #[must_use]
    pub const fn language_set_id(&self) -> LanguageSetId {
        self.language_set_id
    }

    #[must_use]
    pub const fn version(&self) -> LanguageSetVersion {
        self.version
    }

    #[must_use]
    pub const fn accepted_catalogue_version(&self) -> CatalogueVersion {
        self.accepted_catalogue_version
    }

    #[must_use]
    pub const fn native_language(&self) -> &SelectedLanguageOption {
        &self.native_language
    }

    #[must_use]
    pub const fn learning_language(&self) -> &SelectedLanguageOption {
        &self.learning_language
    }

    #[must_use]
    pub fn target_languages(&self) -> &[SelectedLanguageOption] {
        &self.target_languages
    }

    #[must_use]
    pub const fn updated_at(&self) -> ServerInstant {
        self.updated_at
    }
}

/// Fail-closed, bounded outcomes for the profile read use case.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ReadLanguageProfileError {
    #[error("language profile was not found")]
    ResourceNotFound,
    #[error("language profile read is unavailable")]
    Unavailable,
    #[error("language catalogue is unavailable")]
    CatalogueUnavailable,
    #[error("stored language profile is invalid")]
    CorruptStoredState,
}

/// Reads the authenticated owner's active immutable profile and annotates its selections.
#[derive(Clone)]
pub struct ReadLanguageProfile {
    profiles: Arc<dyn LanguageProfileReadRepository>,
    catalogues: Arc<dyn CatalogueRepository>,
}

impl ReadLanguageProfile {
    #[must_use]
    pub fn new(
        profiles: Arc<dyn LanguageProfileReadRepository>,
        catalogues: Arc<dyn CatalogueRepository>,
    ) -> Self {
        Self {
            profiles,
            catalogues,
        }
    }

    /// Read from authenticated owner context. The owner ID is never copied to the result.
    pub async fn read(
        &self,
        product_user_id: ProductUserId,
    ) -> Result<ActiveLanguageProfile, ReadLanguageProfileError> {
        let stored = self
            .profiles
            .load_active_language_profile(product_user_id)
            .await
            .map_err(map_profile_repository_error)?
            .ok_or(ReadLanguageProfileError::ResourceNotFound)?;

        let current_catalogue = self
            .catalogues
            .load_active_published_catalogue()
            .await
            .map_err(map_catalogue_error)?
            .ok_or(ReadLanguageProfileError::CatalogueUnavailable)?;
        let stored_set = stored.language_set();
        let accepted_catalogue =
            if current_catalogue.catalogue_version() == stored_set.accepted_catalogue_version() {
                current_catalogue.clone()
            } else {
                self.catalogues
                    .load_published_version(stored_set.accepted_catalogue_version())
                    .await
                    .map_err(map_catalogue_error)?
                    .ok_or(ReadLanguageProfileError::CorruptStoredState)?
            };

        project_stored_language_set(
            stored.account_binding_id(),
            stored_set,
            stored.updated_at(),
            &accepted_catalogue,
            &current_catalogue,
        )
    }
}

/// Reconstruct the public profile projection used by read and mutation results.
pub(super) fn project_stored_language_set(
    account_binding_id: AccountBindingId,
    stored_set: &StoredImmutableLanguageSet,
    updated_at: ServerInstant,
    accepted_catalogue: &ValidatedCatalogue,
    current_catalogue: &ValidatedCatalogue,
) -> Result<ActiveLanguageProfile, ReadLanguageProfileError> {
    let immutable = LanguageSet::try_accept(
        stored_set.version(),
        accepted_catalogue,
        stored_set.native_option_id(),
        stored_set.learning_option_id(),
        stored_set.target_option_ids().iter().copied(),
    )
    .map_err(|_| ReadLanguageProfileError::CorruptStoredState)?;

    let native_language = annotate_selection(
        immutable.native_option_id(),
        LanguageSetRole::Native,
        accepted_catalogue,
        current_catalogue,
    )?;
    let learning_language = annotate_selection(
        immutable.learning_option_id(),
        LanguageSetRole::Learning,
        accepted_catalogue,
        current_catalogue,
    )?;
    let target_languages = immutable
        .target_option_ids()
        .iter()
        .copied()
        .map(|option_id| {
            annotate_selection(
                option_id,
                LanguageSetRole::Target,
                accepted_catalogue,
                current_catalogue,
            )
        })
        .collect::<Result<Vec<_>, _>>()?;

    Ok(ActiveLanguageProfile {
        account_binding_id,
        language_set_id: stored_set.language_set_id(),
        version: immutable.version(),
        accepted_catalogue_version: immutable.catalogue_version(),
        native_language,
        learning_language,
        target_languages,
        updated_at,
    })
}

fn annotate_selection(
    option_id: LanguageOptionId,
    role: LanguageSetRole,
    accepted_catalogue: &ValidatedCatalogue,
    current_catalogue: &ValidatedCatalogue,
) -> Result<SelectedLanguageOption, ReadLanguageProfileError> {
    let accepted = find_option(accepted_catalogue, option_id)
        .ok_or(ReadLanguageProfileError::CorruptStoredState)?;
    let current = find_option(current_catalogue, option_id);
    if current.is_some_and(|option| option.identity() != accepted.identity()) {
        return Err(ReadLanguageProfileError::CorruptStoredState);
    }

    let metadata = current.unwrap_or(accepted);
    let support_status = if current.is_some_and(|option| supports_role(option, role)) {
        CurrentSupportStatus::Supported
    } else {
        CurrentSupportStatus::UnsupportedForNewSelection
    };

    Ok(SelectedLanguageOption {
        option_id,
        bcp47_tag: metadata.bcp47_tag().as_str().to_owned(),
        script_subtag: metadata
            .script_subtag()
            .map(|value| value.as_str().to_owned()),
        region_subtag: metadata
            .region_subtag()
            .map(|value| value.as_str().to_owned()),
        direction: metadata.direction(),
        support_status,
        localized_name_key: metadata.localized_name_key().to_owned(),
        autonym_nfc: metadata.autonym_nfc().to_owned(),
    })
}

pub(super) fn find_option(
    catalogue: &ValidatedCatalogue,
    option_id: LanguageOptionId,
) -> Option<&LanguageOptionRevision> {
    catalogue
        .options()
        .iter()
        .find(|option| option.language_option_id() == option_id)
}

fn supports_role(option: &LanguageOptionRevision, role: LanguageSetRole) -> bool {
    match role {
        LanguageSetRole::Native => option.role_support().native(),
        LanguageSetRole::Learning => option.role_support().learning(),
        LanguageSetRole::Target => option.role_support().target(),
    }
}

pub(super) fn map_profile_repository_error(
    error: LanguageProfileReadRepositoryError,
) -> ReadLanguageProfileError {
    match error {
        LanguageProfileReadRepositoryError::Unavailable => ReadLanguageProfileError::Unavailable,
        LanguageProfileReadRepositoryError::CorruptStoredState => {
            ReadLanguageProfileError::CorruptStoredState
        }
    }
}

pub(super) fn map_catalogue_error(error: CatalogueRepositoryError) -> ReadLanguageProfileError {
    match error {
        CatalogueRepositoryError::Unavailable => ReadLanguageProfileError::CatalogueUnavailable,
        CatalogueRepositoryError::VersionConflict
        | CatalogueRepositoryError::DigestConflict
        | CatalogueRepositoryError::StableIdentityConflict
        | CatalogueRepositoryError::PublicationConflict
        | CatalogueRepositoryError::CorruptStoredCatalogue => {
            ReadLanguageProfileError::CorruptStoredState
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::ports::catalogue_repository::CataloguePublicationResult;
    use super::super::read_language_set_version::{
        LanguageSetVersionRepository, ReadLanguageSetVersion,
    };
    use super::*;
    use crate::domain::catalogue::{CatalogueInput, LanguageOptionInput, RoleSupport};

    #[derive(Clone)]
    struct FakeProfiles {
        result: Result<Option<StoredActiveLanguageProfile>, LanguageProfileReadRepositoryError>,
    }

    #[async_trait]
    impl LanguageProfileReadRepository for FakeProfiles {
        async fn load_active_language_profile(
            &self,
            _product_user_id: ProductUserId,
        ) -> Result<Option<StoredActiveLanguageProfile>, LanguageProfileReadRepositoryError>
        {
            self.result.clone()
        }
    }

    #[async_trait]
    impl LanguageSetVersionRepository for FakeProfiles {
        async fn load_language_set(
            &self,
            _product_user_id: ProductUserId,
            language_set_id: LanguageSetId,
        ) -> Result<Option<StoredImmutableLanguageSet>, LanguageProfileReadRepositoryError>
        {
            Ok(self
                .result
                .clone()?
                .map(|profile| profile.language_set().clone())
                .filter(|set| set.language_set_id() == language_set_id))
        }
    }

    #[derive(Clone)]
    struct FakeCatalogues {
        current: Result<Option<ValidatedCatalogue>, CatalogueRepositoryError>,
        accepted: Result<Option<ValidatedCatalogue>, CatalogueRepositoryError>,
    }

    #[async_trait]
    impl CatalogueRepository for FakeCatalogues {
        async fn load_active_published_catalogue(
            &self,
        ) -> Result<Option<ValidatedCatalogue>, CatalogueRepositoryError> {
            self.current.clone()
        }

        async fn load_published_version(
            &self,
            _catalogue_version: CatalogueVersion,
        ) -> Result<Option<ValidatedCatalogue>, CatalogueRepositoryError> {
            self.accepted.clone()
        }

        async fn load_current_option_support(
            &self,
            language_option_id: LanguageOptionId,
        ) -> Result<Option<RoleSupport>, CatalogueRepositoryError> {
            Ok(self.current.as_ref().ok().and_then(|catalogue| {
                catalogue.as_ref().and_then(|catalogue| {
                    find_option(catalogue, language_option_id).map(|option| option.role_support())
                })
            }))
        }

        async fn publish(
            &self,
            _catalogue: &ValidatedCatalogue,
        ) -> Result<CataloguePublicationResult, CatalogueRepositoryError> {
            Err(CatalogueRepositoryError::Unavailable)
        }
    }

    const NATIVE_ID: &str = "10000000-0000-4000-8000-000000000001";
    const LEARNING_ID: &str = "20000000-0000-4000-8000-000000000002";
    const TARGET_ID: &str = "30000000-0000-4000-8000-000000000003";

    fn option(
        id: &str,
        tag: &str,
        native_supported: bool,
        learning_supported: bool,
        target_supported: bool,
        name_version: u64,
    ) -> LanguageOptionInput {
        LanguageOptionInput {
            language_option_id: id.to_owned(),
            language_subtag: tag.to_owned(),
            script_subtag: None,
            region_subtag: None,
            bcp47_tag: tag.to_owned(),
            direction: "ltr".to_owned(),
            native_supported,
            learning_supported,
            target_supported,
            requires_script_selection: false,
            localized_name_key: format!("language.{tag}.name.v{name_version}"),
            autonym_nfc: tag.to_uppercase(),
        }
    }

    fn catalogue(version: u64, native_supported: bool, include_native: bool) -> ValidatedCatalogue {
        let mut options = vec![
            option(LEARNING_ID, "es", false, true, false, version),
            option(TARGET_ID, "de", false, false, true, version),
        ];
        if include_native {
            options.push(option(
                NATIVE_ID,
                "en",
                native_supported,
                false,
                false,
                version,
            ));
        }
        let input = CatalogueInput {
            schema_version: 1,
            catalogue_version: version,
            content_digest: String::new(),
            options,
        }
        .with_recomputed_digest()
        .expect("valid catalogue digest");
        ValidatedCatalogue::try_from_input(input).expect("valid catalogue")
    }

    fn uuid_bytes(seed: u8) -> [u8; 16] {
        let mut bytes = [seed; 16];
        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        bytes
    }

    fn stored_profile() -> StoredActiveLanguageProfile {
        StoredActiveLanguageProfile::new(
            AccountBindingId::try_from_persisted_uuid_bytes(uuid_bytes(0xaa))
                .expect("valid binding"),
            StoredImmutableLanguageSet::new(
                LanguageSetId::from_bytes(uuid_bytes(0xbb)),
                LanguageSetVersion::FIRST,
                CatalogueVersion::new(1).expect("positive version"),
                LanguageOptionId::parse(NATIVE_ID).expect("native id"),
                LanguageOptionId::parse(LEARNING_ID).expect("learning id"),
                vec![LanguageOptionId::parse(TARGET_ID).expect("target id")],
            ),
            ServerInstant::from_unix_micros(123_456),
        )
    }

    fn service(
        profile: Option<StoredActiveLanguageProfile>,
        current: Option<ValidatedCatalogue>,
        accepted: Option<ValidatedCatalogue>,
    ) -> ReadLanguageProfile {
        ReadLanguageProfile::new(
            Arc::new(FakeProfiles {
                result: Ok(profile),
            }),
            Arc::new(FakeCatalogues {
                current: Ok(current),
                accepted: Ok(accepted),
            }),
        )
    }

    #[test]
    fn read_returns_public_binding_and_current_role_support_without_owner() {
        let binding = stored_profile().account_binding_id();
        let result = block_on(
            service(
                Some(stored_profile()),
                Some(catalogue(2, false, true)),
                Some(catalogue(1, true, true)),
            )
            .read(ProductUserId::from_bytes(uuid_bytes(0x11))),
        )
        .expect("profile read");

        assert_eq!(result.account_binding_id(), binding);
        assert_eq!(result.version(), LanguageSetVersion::FIRST);
        assert_eq!(result.accepted_catalogue_version().get(), 1);
        assert_eq!(
            result.native_language().support_status(),
            CurrentSupportStatus::UnsupportedForNewSelection
        );
        assert_eq!(
            result.learning_language().support_status(),
            CurrentSupportStatus::Supported
        );
        assert_eq!(
            result.target_languages()[0].support_status(),
            CurrentSupportStatus::Supported
        );
        assert_eq!(
            result.native_language().localized_name_key(),
            "language.en.name.v2",
            "current metadata is projected without changing accepted version"
        );
        assert!(!format!("{result:?}").contains("11111111"));
    }

    #[test]
    fn removed_current_option_remains_readable_and_is_unsupported() {
        let result = block_on(
            service(
                Some(stored_profile()),
                Some(catalogue(2, false, false)),
                Some(catalogue(1, true, true)),
            )
            .read(ProductUserId::from_bytes(uuid_bytes(0x11))),
        )
        .expect("legacy selection remains readable");

        assert_eq!(result.native_language().bcp47_tag(), "en");
        assert_eq!(
            result.native_language().support_status(),
            CurrentSupportStatus::UnsupportedForNewSelection
        );
        assert_eq!(
            result.native_language().localized_name_key(),
            "language.en.name.v1"
        );
    }

    #[test]
    fn absent_active_profile_returns_non_enumerating_not_found() {
        let error = block_on(
            service(None, Some(catalogue(2, true, true)), None)
                .read(ProductUserId::from_bytes(uuid_bytes(0x11))),
        )
        .expect_err("missing profile");
        assert_eq!(error, ReadLanguageProfileError::ResourceNotFound);
    }

    #[test]
    fn accepted_set_is_read_by_id_with_tags_of_its_accepted_catalogue() {
        let owner = ProductUserId::from_bytes(uuid_bytes(0x11));
        let read = ReadLanguageSetVersion::new(
            Arc::new(FakeProfiles {
                result: Ok(Some(stored_profile())),
            }),
            Arc::new(FakeCatalogues {
                // The option left the current catalogue; the accepted one keeps it.
                current: Ok(Some(catalogue(2, false, false))),
                accepted: Ok(Some(catalogue(1, true, true))),
            }),
        );

        let id = LanguageSetId::from_bytes(uuid_bytes(0xbb));
        let set = block_on(read.read(owner, id)).expect("accepted set");
        assert_eq!(set.language_set_id, id);
        assert_eq!(set.version, LanguageSetVersion::FIRST);
        assert_eq!(set.bcp47_tags, ["en", "es", "de"]);

        let unknown = LanguageSetId::from_bytes(uuid_bytes(0xcc));
        assert_eq!(
            block_on(read.read(owner, unknown)),
            Err(ReadLanguageProfileError::ResourceNotFound)
        );
    }

    #[test]
    fn missing_current_catalogue_fails_closed() {
        let error = block_on(
            service(Some(stored_profile()), None, Some(catalogue(1, true, true)))
                .read(ProductUserId::from_bytes(uuid_bytes(0x11))),
        )
        .expect_err("catalogue is required");
        assert_eq!(error, ReadLanguageProfileError::CatalogueUnavailable);
    }

    fn block_on<F: std::future::Future>(future: F) -> F::Output {
        use std::task::{Context, Poll, Waker};

        let waker = Waker::noop();
        let mut context = Context::from_waker(waker);
        let mut future = std::pin::pin!(future);
        loop {
            match future.as_mut().poll(&mut context) {
                Poll::Ready(output) => return output,
                Poll::Pending => std::thread::yield_now(),
            }
        }
    }
}
