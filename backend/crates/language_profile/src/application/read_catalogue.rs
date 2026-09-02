//! Active published catalogue read use case (FR-LS-009..012, ADR-0001).
//!
//! The use case returns the one active published catalogue snapshot as domain types.
//! SQLx rows, pools, and adapter types stay in infrastructure. Role support, script
//! qualification, direction/script/region identity, and current support flags are those
//! of the active snapshot so later mutation and screen composition can validate new
//! selections without rewriting published history.

use std::sync::Arc;

use thiserror::Error;

use super::ports::catalogue_repository::{CatalogueRepository, CatalogueRepositoryError};
use crate::domain::catalogue::ValidatedCatalogue;

/// Fail-closed, bounded outcomes for the catalogue read use case.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ReadCatalogueError {
    #[error("language catalogue is unavailable")]
    Unavailable,
    #[error("stored language catalogue is invalid")]
    CorruptStoredCatalogue,
}

/// Reads the one active published catalogue snapshot through the catalogue port.
#[derive(Clone)]
pub struct ReadCatalogue {
    catalogues: Arc<dyn CatalogueRepository>,
}

impl ReadCatalogue {
    #[must_use]
    pub fn new(catalogues: Arc<dyn CatalogueRepository>) -> Self {
        Self { catalogues }
    }

    /// Return the complete active published snapshot, or fail closed.
    ///
    /// `Ok` is the digest-verified domain snapshot. Missing, unavailable, or malformed
    /// stored state never yields an empty placeholder catalogue.
    pub async fn read(&self) -> Result<ValidatedCatalogue, ReadCatalogueError> {
        self.catalogues
            .load_active_published_catalogue()
            .await
            .map_err(map_catalogue_error)?
            .ok_or(ReadCatalogueError::Unavailable)
    }
}

fn map_catalogue_error(error: CatalogueRepositoryError) -> ReadCatalogueError {
    match error {
        CatalogueRepositoryError::Unavailable => ReadCatalogueError::Unavailable,
        CatalogueRepositoryError::VersionConflict
        | CatalogueRepositoryError::DigestConflict
        | CatalogueRepositoryError::StableIdentityConflict
        | CatalogueRepositoryError::PublicationConflict
        | CatalogueRepositoryError::CorruptStoredCatalogue => {
            ReadCatalogueError::CorruptStoredCatalogue
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::ports::catalogue_repository::CataloguePublicationResult;
    use super::*;
    use crate::domain::catalogue::{
        CatalogueInput, CatalogueVersion, LanguageOptionId, LanguageOptionInput,
        LanguageOptionRevision, RoleSupport, TextDirection,
    };
    use async_trait::async_trait;

    #[derive(Clone)]
    struct FakeCatalogues {
        active: Result<Option<ValidatedCatalogue>, CatalogueRepositoryError>,
    }

    #[async_trait]
    impl CatalogueRepository for FakeCatalogues {
        async fn load_active_published_catalogue(
            &self,
        ) -> Result<Option<ValidatedCatalogue>, CatalogueRepositoryError> {
            self.active.clone()
        }

        async fn load_published_version(
            &self,
            _catalogue_version: CatalogueVersion,
        ) -> Result<Option<ValidatedCatalogue>, CatalogueRepositoryError> {
            Err(CatalogueRepositoryError::Unavailable)
        }

        async fn load_current_option_support(
            &self,
            _language_option_id: LanguageOptionId,
        ) -> Result<Option<RoleSupport>, CatalogueRepositoryError> {
            Err(CatalogueRepositoryError::Unavailable)
        }

        async fn publish(
            &self,
            _catalogue: &ValidatedCatalogue,
        ) -> Result<CataloguePublicationResult, CatalogueRepositoryError> {
            Err(CatalogueRepositoryError::Unavailable)
        }
    }

    const EN_ID: &str = "10000000-0000-4000-8000-000000000001";
    const ES_ID: &str = "20000000-0000-4000-8000-000000000002";
    const DE_ID: &str = "30000000-0000-4000-8000-000000000003";
    const AR_ID: &str = "40000000-0000-4000-8000-000000000004";
    const AR_EG_ID: &str = "50000000-0000-4000-8000-000000000005";
    const ZH_BASE_ID: &str = "60000000-0000-4000-8000-000000000006";
    const ZH_HANS_ID: &str = "70000000-0000-4000-8000-000000000007";
    const ZH_HANT_ID: &str = "80000000-0000-4000-8000-000000000008";
    const LEGACY_ID: &str = "90000000-0000-4000-8000-000000000009";

    fn option(
        id: &str,
        tag: &str,
        native_supported: bool,
        learning_supported: bool,
        target_supported: bool,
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
            localized_name_key: format!("language.{tag}.name"),
            autonym_nfc: tag.to_owned(),
        }
    }

    fn published_catalogue() -> ValidatedCatalogue {
        let mut arabic = option(AR_ID, "ar", true, false, true);
        arabic.direction = "rtl".to_owned();
        let mut egyptian = option(AR_EG_ID, "ar", true, false, false);
        egyptian.region_subtag = Some("EG".to_owned());
        egyptian.bcp47_tag = "ar-EG".to_owned();
        egyptian.direction = "rtl".to_owned();
        egyptian.localized_name_key = "language.ar-EG.name".to_owned();
        egyptian.autonym_nfc = "ar-EG".to_owned();
        let mut zh_base = option(ZH_BASE_ID, "zh", false, false, false);
        zh_base.requires_script_selection = true;
        let mut zh_hans = option(ZH_HANS_ID, "zh", true, true, true);
        zh_hans.script_subtag = Some("Hans".to_owned());
        zh_hans.bcp47_tag = "zh-Hans".to_owned();
        zh_hans.localized_name_key = "language.zh-Hans.name".to_owned();
        zh_hans.autonym_nfc = "zh-Hans".to_owned();
        let mut zh_hant = option(ZH_HANT_ID, "zh", true, true, true);
        zh_hant.script_subtag = Some("Hant".to_owned());
        zh_hant.bcp47_tag = "zh-Hant".to_owned();
        zh_hant.localized_name_key = "language.zh-Hant.name".to_owned();
        zh_hant.autonym_nfc = "zh-Hant".to_owned();

        let input = CatalogueInput {
            schema_version: 1,
            catalogue_version: 3,
            content_digest: String::new(),
            options: vec![
                option(EN_ID, "en", true, false, false),
                option(ES_ID, "es", false, true, false),
                option(DE_ID, "de", false, false, true),
                arabic,
                egyptian,
                zh_base,
                zh_hans,
                zh_hant,
                option(LEGACY_ID, "la", false, false, false),
            ],
        }
        .with_recomputed_digest()
        .expect("valid catalogue digest");
        ValidatedCatalogue::try_from_input(input).expect("valid catalogue")
    }

    fn service(
        active: Result<Option<ValidatedCatalogue>, CatalogueRepositoryError>,
    ) -> ReadCatalogue {
        ReadCatalogue::new(Arc::new(FakeCatalogues { active }))
    }

    fn option_by_id<'a>(catalogue: &'a ValidatedCatalogue, id: &str) -> &'a LanguageOptionRevision {
        let option_id = LanguageOptionId::parse(id).expect("option id");
        catalogue
            .options()
            .iter()
            .find(|option| option.language_option_id() == option_id)
            .expect("option present in snapshot")
    }

    #[test]
    fn read_returns_active_published_snapshot_with_role_support() {
        let snapshot =
            block_on(service(Ok(Some(published_catalogue()))).read()).expect("active catalogue");

        assert_eq!(snapshot.catalogue_version().get(), 3);
        assert!(option_by_id(&snapshot, EN_ID).role_support().native());
        assert!(option_by_id(&snapshot, ES_ID).role_support().learning());
        assert!(option_by_id(&snapshot, DE_ID).role_support().target());
        assert!(
            std::any::type_name_of_val(&snapshot).contains("ValidatedCatalogue"),
            "public result is the domain snapshot, not a persistence row"
        );
        assert!(!std::any::type_name_of_val(&snapshot).contains("sqlx"));
    }

    #[test]
    fn script_required_language_keeps_base_and_qualified_options_distinct() {
        let snapshot =
            block_on(service(Ok(Some(published_catalogue()))).read()).expect("active catalogue");

        let base = option_by_id(&snapshot, ZH_BASE_ID);
        let hans = option_by_id(&snapshot, ZH_HANS_ID);
        let hant = option_by_id(&snapshot, ZH_HANT_ID);

        assert!(base.requires_script_selection());
        assert!(base.script_subtag().is_none());
        assert!(!hans.requires_script_selection());
        assert_eq!(
            hans.script_subtag().map(|value| value.as_str()),
            Some("Hans")
        );
        assert_eq!(
            hant.script_subtag().map(|value| value.as_str()),
            Some("Hant")
        );
        assert_ne!(hans.bcp47_tag().as_str(), hant.bcp47_tag().as_str());
        assert_ne!(
            hans.language_option_id(),
            hant.language_option_id(),
            "script-qualified choices remain distinct options"
        );
    }

    #[test]
    fn rtl_and_regional_variants_remain_distinct() {
        let snapshot =
            block_on(service(Ok(Some(published_catalogue()))).read()).expect("active catalogue");

        let arabic = option_by_id(&snapshot, AR_ID);
        let egyptian = option_by_id(&snapshot, AR_EG_ID);

        assert_eq!(arabic.direction(), TextDirection::Rtl);
        assert_eq!(egyptian.direction(), TextDirection::Rtl);
        assert_eq!(arabic.bcp47_tag().as_str(), "ar");
        assert_eq!(egyptian.bcp47_tag().as_str(), "ar-EG");
        assert_eq!(
            egyptian.region_subtag().map(|value| value.as_str()),
            Some("EG")
        );
        assert_ne!(arabic.language_option_id(), egyptian.language_option_id());
        assert_ne!(arabic.identity(), egyptian.identity());
    }

    #[test]
    fn unsupported_option_remains_in_snapshot_with_current_support() {
        let snapshot =
            block_on(service(Ok(Some(published_catalogue()))).read()).expect("active catalogue");

        let legacy = option_by_id(&snapshot, LEGACY_ID);
        assert!(!legacy.role_support().any());
        assert_eq!(legacy.bcp47_tag().as_str(), "la");
    }

    #[test]
    fn missing_active_catalogue_fails_closed() {
        let error = block_on(service(Ok(None)).read()).expect_err("missing catalogue");
        assert_eq!(error, ReadCatalogueError::Unavailable);
    }

    #[test]
    fn unavailable_repository_fails_closed() {
        let error = block_on(service(Err(CatalogueRepositoryError::Unavailable)).read())
            .expect_err("repository unavailable");
        assert_eq!(error, ReadCatalogueError::Unavailable);
    }

    #[test]
    fn corrupt_stored_catalogue_fails_closed() {
        let error = block_on(service(Err(CatalogueRepositoryError::CorruptStoredCatalogue)).read())
            .expect_err("corrupt catalogue");
        assert_eq!(error, ReadCatalogueError::CorruptStoredCatalogue);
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
